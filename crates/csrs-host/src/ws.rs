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
//! Bounds the engine listener does not have (S4-R A1, review M7; departures D2-D5 in `docs/s4r-remediation.md`):
//! - a message above `NET_MAX_FRAGMENT` is refused by the frame parser as soon as its length is read, so neither a
//!   frame nor a fragmented message is buffered beyond it (the parser's own default is 16 MiB);
//! - everything queued out for one connection, pong replies included, stays under 512 KiB; past it the
//!   connection is closed;
//! - at most 64 connections may be in the request phase, and each must finish the upgrade within 10 s of its
//!   accept, whatever it sends meanwhile;
//! - a closing connection is released after 5 s even if its peer never reads the rest.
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
/// Connections accepted and not yet upgraded (A1).
pub const MAX_PENDING: usize = 64;
/// From accept to a finished upgrade (A1).
pub const HANDSHAKE_TIMEOUT: f64 = 10.0;
/// From the decision to close to the release of the connection, flushed or not (A1).
pub const CLOSE_TIMEOUT: f64 = 5.0;

enum Phase {
    /// Reading the request head.
    Head(Vec<u8>),
    Open(Parser),
    /// Flush what is queued, then close; since this host time.
    Closing(f64),
}

struct Conn {
    stream: TcpStream,
    peer: Peer,
    phase: Phase,
    out: VecDeque<u8>,
    out_packets: usize,
    last_rx: f64,
    accepted_at: f64,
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
    /// Experimental (S4-R R8, D39), off by default: hold every write until `release_deferred`, which the host calls when
    /// the next frame begins, as C's WebSocket listener only writes at the next frame's packet read (`NET_WebSocketSend`
    /// queues; `NET_GetPacket` runs lws, `net_ws.c:1497-1500`). It adds about one frame of latency.
    /// shortcut: a measurement switch (CSRS_EXPERIMENT_DEFER_SEND), remove once R8 is decided.
    pub defer_send: bool,
    releasing: bool,
}

impl WsTransport {
    pub fn bind(addr: SocketAddr) -> std::io::Result<WsTransport> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(WsTransport { listener, conns: Vec::new(), next_id: 1, inbox: VecDeque::new(), inbox_bytes: 0, closed: Vec::new(), now: 0.0, stats: Stats::default(), defer_send: false, releasing: false })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Writes what `defer_send` held back (nothing to do without it).
    pub fn release_deferred(&mut self) {
        if !self.defer_send {
            return;
        }
        self.releasing = true;
        for i in 0..self.conns.len() {
            // A failed write is found and closed by the next poll.
            let _ = self.flush(i);
        }
        self.releasing = false;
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
        let pending = self.conns.iter().filter(|c| matches!(c.phase, Phase::Head(_))).count();
        if self.conns.iter().filter(|c| c.upgraded).count() >= MAX_PEERS || pending >= MAX_PENDING || stream.set_nonblocking(true).is_err() {
            self.stats.refused += 1;
            return;
        }
        let _ = stream.set_nodelay(true);
        let peer = Peer { id: self.next_id, addr: v4.ip().octets(), port: v4.port() };
        self.next_id += 1;
        self.conns.push(Conn { stream, peer, phase: Phase::Head(Vec::new()), out: VecDeque::new(), out_packets: 0, last_rx: self.now, accepted_at: self.now, upgraded: false });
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
                            Phase::Closing(_) => {}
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
                        let mut p = Parser::with_max_message(Side::Client, NET_MAX_FRAGMENT as u64);
                        // The parser expects the head first; give it the head, then whatever followed.
                        p.push(&head, &mut Vec::new());
                        p.push(&rest, &mut events);
                        c.phase = Phase::Open(p);
                        self.stats.upgraded += 1;
                    }
                    Answer::Http { response } => {
                        let c = &mut self.conns[i];
                        c.out.extend(response);
                        c.phase = Phase::Closing(now);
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
                c.phase = Phase::Closing(now);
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
            Phase::Closing(since) => !c.out.is_empty() && now - since < CLOSE_TIMEOUT,
            Phase::Head(_) => now - c.accepted_at < HANDSHAKE_TIMEOUT,
            Phase::Open(_) => now - c.last_rx < IDLE_TIMEOUT,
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
                // A peer that pings and never reads would queue pongs without end: the same byte limit as datagrams.
                let pong = frame::encode(frame::OP_PONG, &payload, None);
                let c = &mut self.conns[i];
                if c.out.len() + pong.len() > MAX_QUEUED_BYTES {
                    return false;
                }
                c.out.extend(pong);
                true
            }
            Event::Control { opcode: frame::OP_PONG, .. } => true,
            // Close (answered by closing), text, raw bytes after an error, or a protocol error.
            _ => false,
        }
    }

    fn flush(&mut self, i: usize) -> bool {
        if self.defer_send && !self.releasing {
            return true;
        }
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
        if matches!(c.phase, Phase::Closing(_)) {
            return;
        }
        if c.out_packets >= MAX_PACKETS || c.out.len() + data.len() > MAX_QUEUED_BYTES {
            c.phase = Phase::Closing(self.now);
            return;
        }
        c.out.extend(frame::encode(frame::OP_BINARY, &data, None));
        c.out_packets += 1;
        self.stats.datagrams_out += 1;
        let _ = self.flush(i);
    }
}

/// S4-R A1 (review M7): what one peer can make the listener hold. Real loopback sockets; host time is set by hand.
#[cfg(test)]
mod tests {
    use super::*;
    use csrs_ws::handshake::client_request;

    fn listener() -> (WsTransport, SocketAddr) {
        let t = WsTransport::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let a = t.local_addr().unwrap();
        (t, a)
    }

    /// A connection that has finished the upgrade (the server's answer is left unread).
    fn upgraded(t: &mut WsTransport, a: SocketAddr, now: f64) -> TcpStream {
        let mut s = TcpStream::connect(a).unwrap();
        s.write_all(&client_request("x", "/ws", [3; 16]).0).unwrap();
        for _ in 0..100 {
            t.poll(now);
            if t.conns.iter().any(|c| c.upgraded && c.peer.port == s.local_addr().unwrap().port()) {
                s.set_nonblocking(true).unwrap();
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("no upgrade");
    }

    fn settle(t: &mut WsTransport, now: f64) {
        for _ in 0..20 {
            t.poll(now);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn deferred_send_writes_only_when_released() {
        let (mut t, a) = listener();
        t.defer_send = true;
        let mut s = upgraded(&mut t, a, 0.0);
        let peer = t.conns[0].peer;
        let mut got = Vec::new();
        let read = |s: &mut TcpStream, got: &mut Vec<u8>| {
            let mut b = [0u8; 4096];
            while let Ok(n) = s.read(&mut b) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&b[..n]);
            }
        };
        t.release_deferred();
        std::thread::sleep(std::time::Duration::from_millis(20));
        read(&mut s, &mut got);
        let head = got.len();
        assert!(head > 0, "the upgrade answer, released");
        t.send(peer, vec![7; 10]);
        settle(&mut t, 0.0);
        read(&mut s, &mut got);
        assert_eq!(got.len(), head, "held while deferred");
        t.release_deferred();
        std::thread::sleep(std::time::Duration::from_millis(20));
        read(&mut s, &mut got);
        assert_eq!(&got[head..], &frame::encode(frame::OP_BINARY, &[7; 10], None)[..]);
    }

    #[test]
    fn pings_that_are_never_read_close_the_connection_at_the_queue_limit() {
        let (mut t, a) = listener();
        let mut s = upgraded(&mut t, a, 0.0);
        let ping = frame::encode(frame::OP_PING, &[0x55; 125], Some([1, 2, 3, 4]));
        let burst: Vec<u8> = ping.iter().copied().cycle().take(ping.len() * 512).collect();
        let mut sent = 0usize;
        while sent < (64 << 20) && t.conns.iter().any(|c| c.upgraded && matches!(c.phase, Phase::Open(_))) {
            match s.write(&burst) {
                Ok(n) => sent += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
            t.poll(0.0);
            for c in &t.conns {
                assert!(c.out.len() <= MAX_QUEUED_BYTES + 16, "{} bytes queued", c.out.len());
            }
        }
        assert!(t.conns.iter().all(|c| !matches!(c.phase, Phase::Open(_))), "closed after {sent} bytes of pings");
        // Closing, and released at the deadline even though the peer reads nothing.
        settle(&mut t, CLOSE_TIMEOUT + 0.1);
        assert!(t.conns.is_empty());
        assert_eq!(t.take_closed().len(), 1);
    }

    #[test]
    fn a_closing_connection_whose_peer_never_reads_is_released_after_the_deadline() {
        let (mut t, a) = listener();
        let _s = upgraded(&mut t, a, 0.0);
        // Fill the kernel's buffers so the rest stays queued, then decide to close.
        let c = &mut t.conns[0];
        let block = vec![0u8; 65536];
        while c.stream.write(&block).is_ok() {}
        c.out.extend(std::iter::repeat_n(0u8, MAX_QUEUED_BYTES - 1024));
        c.phase = Phase::Closing(1.0);
        settle(&mut t, 1.0 + CLOSE_TIMEOUT - 0.5);
        assert_eq!(t.conns.len(), 1, "held until the deadline");
        settle(&mut t, 1.0 + CLOSE_TIMEOUT + 0.1);
        assert!(t.conns.is_empty(), "released at the deadline");
    }

    #[test]
    fn unfinished_upgrades_are_limited_in_number_and_time() {
        let (mut t, a) = listener();
        let mut socks: Vec<TcpStream> = (0..MAX_PENDING + 6).map(|_| TcpStream::connect(a).unwrap()).collect();
        settle(&mut t, 0.0);
        assert_eq!(t.conns.len(), MAX_PENDING);
        assert_eq!(t.stats.refused, 6);
        // One byte at a time keeps a connection active, but not past the handshake deadline.
        for k in 0..10 {
            for s in &mut socks {
                let _ = s.write(b"G");
            }
            settle(&mut t, k as f64);
        }
        assert_eq!(t.conns.len(), MAX_PENDING, "still within the deadline");
        settle(&mut t, HANDSHAKE_TIMEOUT + 0.1);
        assert!(t.conns.is_empty(), "every unfinished upgrade released");
        assert!(t.take_closed().is_empty(), "never peers of the server");
    }

    #[test]
    fn a_frame_above_the_datagram_limit_is_refused_when_its_length_is_read() {
        let (mut t, a) = listener();
        let mut s = upgraded(&mut t, a, 0.0);
        // A 1 MiB binary frame header and 64 KiB of its payload.
        let mut head = vec![0x82, 0x80 | 127];
        head.extend_from_slice(&(1u64 << 20).to_be_bytes());
        head.extend_from_slice(&[9, 9, 9, 9]);
        s.set_nonblocking(false).unwrap();
        s.write_all(&head).unwrap();
        let _ = s.write_all(&vec![0u8; 65536]);
        settle(&mut t, 0.0);
        assert!(t.conns.iter().all(|c| !matches!(c.phase, Phase::Open(_))), "refused");
        assert_eq!(t.stats.datagrams_in, 0);
    }
}
