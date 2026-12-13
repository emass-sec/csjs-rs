// SPDX-License-Identifier: GPL-3.0-or-later
//! The WebSocket listener as a datagram [`Transport`], with the engine listener's rules (`net_websocket.c`):
//! - only `GET /ws` upgrades; `GET /healthz` answers 200, other requests 404 ([`csrs_ws::handshake::answer`]);
//! - one binary message is one datagram; a text message, a message under 4 bytes or over `NET_MAX_FRAGMENT`
//!   closes the connection (`:162-171`);
//! - at most 64 peers (`:11`); a peer silent for 60 s is closed (`:160`, `:183`);
//! - per peer at most 128 queued datagrams or 512 KiB out, and the same in for all peers together; beyond that an
//!   outgoing datagram closes the peer and an incoming one is dropped (`:173-181`, `:288-296`);
//! - the peer's address is its TCP address, or `X-Forwarded-For` when the TCP peer is loopback (a local reverse
//!   proxy, `:135-151`); IPv4 only, as the listener disables IPv6;
//! - a closed connection is reported, and the server drops its client at once (`SV_DisconnectWebSocketClient`).
//!
//! Everything is non-blocking and polled from the host loop ([`WsTransport::poll`]), as the engine polls its
//! listener once per frame (`NET_WebSocketPoll`).

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};

use csrs_engine::net::{Peer, Transport};
use csrs_ws::frame;
use csrs_ws::handshake::{self, Answer};
use csrs_ws::parse::{Event, Parser, Side};
use csrs_ws::NET_MAX_FRAGMENT;

pub const MAX_PEERS: usize = 64;
pub const MAX_PACKETS: usize = 128;
pub const MAX_QUEUED_BYTES: usize = 512 * 1024;
pub const IDLE_TIMEOUT: f64 = 60.0;

enum Phase {
    /// Reading the request head.
    Head(Vec<u8>),
    Open(Parser),
    /// Flush what is queued, then close.
    Closing,
}

struct Conn {
    stream: TcpStream,
    peer: Peer,
    phase: Phase,
    out: VecDeque<u8>,
    out_packets: usize,
    last_rx: f64,
    upgraded: bool,
}

/// Counters for logs and tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub accepted: u64,
    pub upgraded: u64,
    pub http: u64,
    pub refused: u64,
    pub datagrams_in: u64,
    pub datagrams_out: u64,
    pub dropped_in: u64,
    pub closed: u64,
}

pub struct WsTransport {
    listener: TcpListener,
    conns: Vec<Conn>,
    next_id: u64,
    inbox: VecDeque<(Peer, Vec<u8>)>,
    inbox_bytes: usize,
    closed: Vec<Peer>,
    now: f64,
    pub stats: Stats,
}

impl WsTransport {
    pub fn bind(addr: SocketAddr) -> std::io::Result<WsTransport> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(WsTransport { listener, conns: Vec::new(), next_id: 1, inbox: VecDeque::new(), inbox_bytes: 0, closed: Vec::new(), now: 0.0, stats: Stats::default() })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Peers whose connection closed since the last call.
    pub fn take_closed(&mut self) -> Vec<Peer> {
        std::mem::take(&mut self.closed)
    }

    /// Accepts, reads and writes whatever is ready, at host time `now`.
    pub fn poll(&mut self, now: f64) {
        self.now = now;
        loop {
            match self.listener.accept() {
                Ok((stream, addr)) => self.accept(stream, addr),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        let mut i = 0;
        while i < self.conns.len() {
            let alive = self.service(i);
            if alive {
                i += 1;
            } else {
                let c = self.conns.swap_remove(i);
                self.stats.closed += 1;
                if c.upgraded {
                    // `WS_RemovePeer`: the peer's queued input goes too, then the server is told.
                    let before = self.inbox.len();
                    self.inbox.retain(|(p, _)| *p != c.peer);
                    if before != self.inbox.len() {
                        self.inbox_bytes = self.inbox.iter().map(|(_, d)| d.len()).sum();
                    }
                    self.closed.push(c.peer);
                }
            }
        }
    }

    fn accept(&mut self, stream: TcpStream, addr: SocketAddr) {
        self.stats.accepted += 1;
        let SocketAddr::V4(v4) = addr else {
            self.stats.refused += 1;
            return;
        };
        if self.conns.iter().filter(|c| c.upgraded).count() >= MAX_PEERS || stream.set_nonblocking(true).is_err() {
            self.stats.refused += 1;
            return;
        }
        let _ = stream.set_nodelay(true);
        let peer = Peer { id: self.next_id, addr: v4.ip().octets(), port: v4.port() };
        self.next_id += 1;
        self.conns.push(Conn { stream, peer, phase: Phase::Head(Vec::new()), out: VecDeque::new(), out_packets: 0, last_rx: self.now, upgraded: false });
    }

    /// One connection's reads and writes; `false` when it is finished.
    fn service(&mut self, i: usize) -> bool {
        let now = self.now;
        let mut buf = [0u8; 16384];
        let mut events = Vec::new();
        let mut eof = false;
        {
            let c = &mut self.conns[i];
            loop {
                match c.stream.read(&mut buf) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => {
                        c.last_rx = now;
                        match &mut c.phase {
                            Phase::Head(h) => {
                                h.extend_from_slice(&buf[..n]);
                                if h.len() > handshake::MAX_REQUEST {
                                    return false;
                                }
                            }
                            Phase::Open(p) => p.push(&buf[..n], &mut events),
                            Phase::Closing => {}
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => return false,
                }
            }
        }
        // The request head.
        if let Phase::Head(h) = &self.conns[i].phase {
            if let Some(end) = h.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = h[..end + 4].to_vec();
                let rest = h[end + 4..].to_vec();
                match handshake::answer(&head) {
                    Answer::Upgrade { response, forwarded_for } => {
                        let c = &mut self.conns[i];
                        // A forwarded address is believed only from a loopback peer (the local reverse proxy).
                        if c.peer.addr == [127, 0, 0, 1] {
                            if let Some(f) = forwarded_for {
                                match f.trim().parse::<Ipv4Addr>() {
                                    Ok(ip) => c.peer.addr = ip.octets(),
                                    Err(_) => return false,
                                }
                            }
                        }
                        c.out.extend(response);
                        c.upgraded = true;
                        let mut p = Parser::new(Side::Client);
                        // The parser expects the head first; give it the head, then whatever followed.
                        p.push(&head, &mut Vec::new());
                        p.push(&rest, &mut events);
                        c.phase = Phase::Open(p);
                        self.stats.upgraded += 1;
                    }
                    Answer::Http { response } => {
                        let c = &mut self.conns[i];
                        c.out.extend(response);
                        c.phase = Phase::Closing;
                        self.stats.http += 1;
                    }
                    Answer::Refuse => {
                        self.stats.refused += 1;
                        return false;
                    }
                }
            }
        }
        for ev in events {
            if !self.event(i, ev) {
                let c = &mut self.conns[i];
                c.out.extend(frame::close(1002, None));
                c.phase = Phase::Closing;
                break;
            }
        }
        if !self.flush(i) {
            return false;
        }
        let c = &self.conns[i];
        if eof {
            return false;
        }
        match c.phase {
            Phase::Closing => !c.out.is_empty(),
            _ => now - c.last_rx < IDLE_TIMEOUT,
        }
    }

    /// One parsed event; `false` closes the connection.
    fn event(&mut self, i: usize, ev: Event) -> bool {
        match ev {
            Event::Binary(d) => {
                if d.len() < 4 || d.len() > NET_MAX_FRAGMENT {
                    return false;
                }
                if self.inbox.len() < MAX_PACKETS && d.len() <= MAX_QUEUED_BYTES - self.inbox_bytes {
                    self.inbox_bytes += d.len();
                    self.inbox.push_back((self.conns[i].peer, d));
                    self.stats.datagrams_in += 1;
                } else {
                    self.stats.dropped_in += 1;
                }
                true
            }
            Event::Control { opcode: frame::OP_PING, payload } => {
                self.conns[i].out.extend(frame::encode(frame::OP_PONG, &payload, None));
                true
            }
            Event::Control { opcode: frame::OP_PONG, .. } => true,
            // Close (answered by closing), text, raw bytes after an error, or a protocol error.
            _ => false,
        }
    }

    fn flush(&mut self, i: usize) -> bool {
        let c = &mut self.conns[i];
        while !c.out.is_empty() {
            let (a, _) = c.out.as_slices();
            match c.stream.write(a) {
                Ok(0) => return false,
                Ok(n) => {
                    c.out.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return false,
            }
        }
        if c.out.is_empty() {
            c.out_packets = 0;
        }
        true
    }
}

impl Transport for WsTransport {
    fn recv(&mut self) -> Option<(Peer, Vec<u8>)> {
        let (p, d) = self.inbox.pop_front()?;
        self.inbox_bytes -= d.len();
        Some((p, d))
    }

    fn send(&mut self, to: Peer, data: Vec<u8>) {
        if data.is_empty() || data.len() > NET_MAX_FRAGMENT {
            return;
        }
        let Some(i) = self.conns.iter().position(|c| c.peer == to && c.upgraded) else { return };
        let c = &mut self.conns[i];
        if matches!(c.phase, Phase::Closing) {
            return;
        }
        if c.out_packets >= MAX_PACKETS || c.out.len() + data.len() > MAX_QUEUED_BYTES {
            c.phase = Phase::Closing;
            return;
        }
        c.out.extend(frame::encode(frame::OP_BINARY, &data, None));
        c.out_packets += 1;
        self.stats.datagrams_out += 1;
        let _ = self.flush(i);
    }
}
