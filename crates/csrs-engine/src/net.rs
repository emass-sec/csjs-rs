// SPDX-License-Identifier: GPL-3.0-or-later
//! The network side of the server (S4 task 5c): a datagram [`Transport`], an in-memory backend, challenges, and
//! [`NetServer`], which runs client connections on the S3 crates and feeds the engine.
//!
//! **The engine core sees datagrams only.** It never opens a socket: a host gives it a [`Transport`], whose
//! datagrams may come from an in-memory queue (tests, an in-process client), a WebSocket listener (one binary
//! message per datagram, as this tree's `net_ws.c` frames them), or UDP. Each backend lives outside this crate;
//! only [`MemoryTransport`] is here.
//!
//! What a connection goes through, in the C engine's order (`SV_ReadPackets`, `SV_ConnectionlessPacket`,
//! `SV_ConnectClient`, `SV_ExecuteClientMessage`, `SV_SendClientMessages`, `SV_CheckTimeouts`):
//! 1. out of band: `getchallenge` is answered with a challenge (MD5 over the address, the 16 salts drawn at map
//!    load and a 5 s time window, `sv_client.c:75-120`); `connect` is admitted by `csrs_signon::server::admit`,
//!    then the game's `ClientConnect` may still refuse; an accepted client gets a slot and a netchan whose initial
//!    outgoing sequence is drawn from the engine's generator (`net_chan.c:254`);
//! 2. in band: each packet goes through the netchan, then the `clc` decoder; string commands drive the sign-on
//!    machine (`csrs_signon::server::Slot`), `clc_move` goes to [`crate::Engine::client_move`];
//! 3. every frame each connection transmits (its reliable data, and an empty unreliable part for now);
//! 4. a spawned client silent for `sv_timeout` (65 s) of host time, or a connecting one for `sv_connect_timeout`
//!    (60 s), is dropped; a dropped slot is a zombie for one frame.
//!
//! **Not yet here** (task 5c continues, then M2): the sign-on payload beyond `svc_serverdata`, an empty resource
//! list and `svc_signonnum` (delta descriptions, user messages, baselines, the consistency list), and the per-frame
//! snapshot (`svc_time`, client data, packet entities). The scripted client of the tests therefore reaches the
//! spawned state and plays commands, but does not see entities.

use std::collections::VecDeque;

use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::table::Tables;
use csrs_game::{ClientId, EntityStore, Game};
use csrs_msg::clc::{self, Clc};
use csrs_msg::server::ServerState;
use csrs_msg::svc::{self, ResourceList, ServerData, Svc};
use csrs_msg::{Step, Text};
use csrs_netchan::chan::{BlockSizes, Config, Netchan, Sock, DEFAULT_SEQUENCE_WINDOW};
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::RandomLong;
use csrs_signon::oob::{ClientOob, ServerOob};
use csrs_signon::server::{self as signon, OobAnswer, Placement, Policy, Reply, Slot};

use crate::client::{usercmd_from_bytes, ClientMove};
use crate::time::HostFrame;
use crate::{Cx, Engine};

/// A peer as the transport numbers it, with the address bytes the challenge is computed from (an IPv4 address,
/// or the WebSocket gateway's view of one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Peer {
    pub id: u64,
    pub addr: [u8; 4],
}

/// A datagram transport: the only way packets reach the engine.
pub trait Transport {
    fn recv(&mut self) -> Option<(Peer, Vec<u8>)>;
    fn send(&mut self, to: Peer, data: Vec<u8>);
}

/// Datagrams in memory: the host pushes into `inbox` and drains `outbox`.
#[derive(Debug, Default)]
pub struct MemoryTransport {
    pub inbox: VecDeque<(Peer, Vec<u8>)>,
    pub outbox: Vec<(Peer, Vec<u8>)>,
}

impl Transport for MemoryTransport {
    fn recv(&mut self) -> Option<(Peer, Vec<u8>)> {
        self.inbox.pop_front()
    }
    fn send(&mut self, to: Peer, data: Vec<u8>) {
        self.outbox.push((to, data));
    }
}

/// `CHALLENGE_WINDOW_SECONDS` (`sv_client.c:24`).
pub const CHALLENGE_WINDOW_SECONDS: f64 = 5.0;
/// `sv_timeout` and `sv_connect_timeout` defaults (`sv_main.c:44-45`).
pub const SV_TIMEOUT: f64 = 65.0;
pub const SV_CONNECT_TIMEOUT: f64 = 60.0;

/// `SV_GetChallenge` for an IPv4 or WebSocket peer: the first four bytes of MD5(address, salts, window), little
/// endian.
pub fn challenge(addr: &[u8; 4], salts: &[i32; 16], window: u32) -> i32 {
    let mut data = Vec::with_capacity(4 + 64 + 4);
    data.extend_from_slice(addr);
    for s in salts {
        data.extend_from_slice(&s.to_le_bytes());
    }
    data.extend_from_slice(&window.to_le_bytes());
    let d = md5(&data);
    i32::from_le_bytes([d[0], d[1], d[2], d[3]])
}

/// The time window of a host time.
pub fn challenge_window(realtime: f64) -> u32 {
    (realtime / CHALLENGE_WINDOW_SECONDS) as u32
}

/// MD5 (RFC 1321), as the engine's `MD5Init`/`MD5Update`/`MD5Final` compute it.
pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
        21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    // K[i] = floor(|sin(i + 1)| * 2^32), computed once rather than tabulated.
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32).collect();
    let mut st: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    for chunk in msg.chunks_exact(64) {
        let m: Vec<u32> = chunk.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let [mut a, mut b, mut c, mut d] = st;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let t = d;
            d = c;
            c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = t;
        }
        st = [st[0].wrapping_add(a), st[1].wrapping_add(b), st[2].wrapping_add(c), st[3].wrapping_add(d)];
    }
    let mut out = [0u8; 16];
    for (i, w) in st.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// The engine's generator as the netchan's `RandomLong` (one generator for the whole engine, as in C).
pub struct EngineRng<'a>(pub &'a mut csrs_game::XashRng);

impl RandomLong for EngineRng<'_> {
    fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
        self.0.random_long(lo, hi)
    }
}

/// One connected client.
#[derive(Debug)]
struct Conn {
    peer: Peer,
    chan: Netchan,
    slot: Slot,
    sv: ServerState,
    /// `cl->connection_started` and `netchan.last_received`, host time.
    started: f64,
    last_received: f64,
    /// Reliable messages waiting for the netchan's reliable buffer.
    pending: Vec<Vec<u8>>,
}

/// The network part of the server.
#[derive(Debug)]
pub struct NetServer {
    tables: Tables,
    conns: Vec<Option<Conn>>,
    /// Zombies to free at the next timeout check.
    zombies: Vec<usize>,
    pub timeout: f64,
    pub connect_timeout: f64,
    /// Counters for tests and logs.
    pub dropped_packets: u64,
}

struct Admission<'a> {
    salts: &'a [i32; 16],
    addr: [u8; 4],
    realtime: f64,
    placement: Placement,
}

impl Policy for Admission<'_> {
    fn challenge_valid(&self, c: i32) -> bool {
        // `SV_ValidateChallenge`: this window or the one before.
        let w = challenge_window(self.realtime);
        challenge(&self.addr, self.salts, w) == c || challenge(&self.addr, self.salts, w.wrapping_sub(1)) == c
    }
    fn placement(&self) -> Placement {
        self.placement
    }
}

impl NetServer {
    /// `tables`: the delta tables from the game's `delta.lst`, which `clc_move` is decoded with.
    pub fn new(tables: Tables, max_clients: u8) -> Self {
        NetServer { tables, conns: (0..max_clients).map(|_| None).collect(), zombies: Vec::new(), timeout: SV_TIMEOUT, connect_timeout: SV_CONNECT_TIMEOUT, dropped_packets: 0 }
    }

    /// The sign-on state of a client slot, if connected.
    pub fn slot(&self, c: ClientId) -> Option<&Slot> {
        self.conns.get(usize::from(c.0)).and_then(|c| c.as_ref()).map(|c| &c.slot)
    }

    /// One host frame with the network in it: `Host_ServerFrame` (`sv_main.c:754-797`).
    pub fn frame<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, host: HostFrame)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        if !e.frame_begin(host) {
            // No map: connectionless packets are still answered (the C server answers `info` without one).
            while let Some((peer, d)) = t.recv() {
                if packet::classify(&d) == Class::OutOfBand {
                    self.connectionless(e, game, t, peer, &d);
                }
            }
            return;
        }
        while let Some((peer, d)) = t.recv() {
            self.packet(e, game, t, peer, &d);
        }
        self.check_timeouts(e, game);
        if !e.frame_simulate(game) {
            return;
        }
        self.send(t);
        e.frame_end();
    }

    fn packet<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, peer: Peer, d: &[u8])
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        match packet::classify(d) {
            Class::OutOfBand => self.connectionless(e, game, t, peer, d),
            Class::Netchan | Class::Runt => {
                let Some(ci) = self.conns.iter().position(|c| c.as_ref().is_some_and(|c| c.peer == peer)) else {
                    self.dropped_packets += 1;
                    return;
                };
                let Some(conn) = self.conns[ci].as_mut() else { return };
                if matches!(conn.slot, Slot::Zombie) {
                    return;
                }
                let a = match conn.chan.process(d) {
                    Ok(a) => a,
                    Err(_) => {
                        self.dropped_packets += 1;
                        return;
                    }
                };
                conn.last_received = e.realtime;
                let mut msgs = Vec::new();
                if let Some(m) = a.message {
                    msgs.push((m.data, m.start_bit, m.end_bit));
                }
                while let Some(Ok(asm)) = conn.chan.copy_normal_fragments() {
                    let n = asm.data.len() * 8;
                    msgs.push((asm.data, 0, n));
                }
                for (data, start, end) in msgs {
                    self.client_message(e, game, ci, &data, start, end, a.dropped);
                }
            }
            // Split and compressed datagrams come only from server to client in this protocol.
            _ => self.dropped_packets += 1,
        }
    }

    fn connectionless<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, peer: Peer, d: &[u8])
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        let Some(m) = ClientOob::parse(d) else { return };
        let window = challenge_window(e.realtime);
        let own = challenge(&peer.addr, &e.challenge_salt, window);
        let reuse = self.conns.iter().position(|c| c.as_ref().is_some_and(|c| c.peer == peer));
        let free = self.conns.iter().position(Option::is_none);
        let placement = if reuse.is_some() { Placement::Reuse } else if free.is_some() { Placement::New } else { Placement::Full };
        let policy = Admission { salts: &e.challenge_salt, addr: peer.addr, realtime: e.realtime, placement };
        // The bandwidth test packet is not offered (`skip_bandwidth_test`): the browser client accepts either.
        match signon::on_oob(&m, own, false, &policy) {
            OobAnswer::Send(v) => {
                for o in v {
                    if let Ok(b) = o.encode() {
                        t.send(peer, b);
                    }
                }
            }
            OobAnswer::Accept(acc) => {
                let Some(ci) = reuse.or(free) else { return };
                let c = ClientId(ci as u8);
                if let Some(old) = self.conns[ci].take() {
                    let _ = old;
                    e.drop_client(game, c);
                }
                let name = match &m {
                    ClientOob::Connect(k) => csrs_netchan::info::value_for_key(&k.userinfo, "name").to_owned(),
                    _ => String::new(),
                };
                if let Err(reason) = e.client_connect(game, c, &name) {
                    for o in ServerOob::rejection(&format!("{reason}\n")) {
                        if let Ok(b) = o.encode() {
                            t.send(peer, b);
                        }
                    }
                    return;
                }
                let n = &acc.negotiated;
                let config = Config { sock: Sock::Server, qport: n.qport as u16, use_lzss: true, use_cookie: n.cookie.is_some(), local: false, sequence_window: DEFAULT_SEQUENCE_WINDOW };
                let mut chan = Netchan::setup(config, &mut EngineRng(&mut e.rng));
                if let Some(k) = n.cookie {
                    chan.set_cookie(k);
                }
                self.conns[ci] = Some(Conn { peer, chan, slot: Slot::Connected(Default::default()), sv: ServerState::new(self.tables.clone()), started: e.realtime, last_received: e.realtime, pending: Vec::new() });
                if let Ok(b) = acc.reply.encode() {
                    t.send(peer, b);
                }
            }
            OobAnswer::TestPacket { .. } | OobAnswer::Info | OobAnswer::None => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn client_message<S, G>(&mut self, e: &mut Engine<S>, game: &mut G, ci: usize, data: &[u8], start: usize, end: usize, dropped: i32)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
    {
        let c = ClientId(ci as u8);
        let mut r = BitReader::with_bits(data, end);
        if r.seek(start).is_err() {
            return;
        }
        let Some(conn) = self.conns[ci].as_mut() else { return };
        conn.sv.begin();
        let seq = conn.chan.incoming_sequence;
        loop {
            let Some(conn) = self.conns[ci].as_mut() else { return };
            let m = match conn.sv.read(&mut r) {
                Step::Msg(m) => m,
                Step::End { .. } | Step::Err(_) => return,
            };
            match &m.msg {
                Clc::StringCmd(text) => {
                    let world = signon::World { spawncount: e.spawncount, maxclients: e.settings.max_clients };
                    let reply = conn.slot.string_cmd(&text.bytes, &world);
                    self.reply(e, game, c, reply, &text.bytes);
                }
                Clc::Move(mv) => {
                    let key = (m.start + 8) >> 3;
                    let size = (m.end >> 3) as isize - key as isize - 1;
                    let checksum_ok = size >= 0 && key + 1 + size as usize <= data.len() && clc::block_sequence_crc(&data[key + 1..key + 1 + size as usize], seq as i32) == mv.checksum;
                    let cmds = mv.decoded.iter().filter_map(|b| usercmd_from_bytes(b)).collect();
                    let cm = ClientMove { packet_loss: mv.packet_loss, numbackup: mv.numbackup, numcmds: mv.newcmds, cmds, checksum_ok };
                    if matches!(conn.slot, Slot::Spawned) {
                        e.client_move(game, c, &cm, dropped, seq);
                    }
                    if !e.clients.get(ci).is_some_and(|k| k.active) {
                        if let Some(conn) = self.conns[ci].as_mut() {
                            conn.slot.drop_client();
                        }
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    /// The engine's part of a sign-on reply.
    fn reply<S, G>(&mut self, e: &mut Engine<S>, game: &mut G, c: ClientId, reply: Reply, text: &[u8])
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        match reply {
            Reply::ServerData | Reply::ServerDataAgain => {
                let d = ServerData {
                    protocol: csrs_signon::oob::PROTOCOL_VERSION,
                    spawncount: e.spawncount,
                    map_crc: e.map_crc as i32,
                    playernum: c.0,
                    maxclients: e.settings.max_clients,
                    max_edicts: e.settings.max_edicts as u16,
                    max_models: 512,
                    map: Text::new(format!("maps/{}.bsp", e.map_name).as_bytes()),
                    title: Text::new(e.map_name.as_bytes()),
                    background: false,
                    gamefolder: Text::new(b"cstrike"),
                    features: 0,
                    hulls: hull_bytes(&e.hulls),
                };
                self.queue(ci, &Svc::ServerData(d));
            }
            Reply::Resources => self.queue(ci, &Svc::ResourceList(ResourceList { resources: Vec::new(), consistency: None })),
            Reply::PutInServer => {
                e.put_in_server(game, c);
                self.queue(ci, &Svc::SignonNum(1));
            }
            Reply::Spawned => e.begin(game, c),
            Reply::Dropped => {
                e.drop_client(game, c);
                self.zombies.push(ci);
            }
            Reply::NotSignon => e.client_command(game, c, &String::from_utf8_lossy(text)),
            Reply::NotValid | Reply::ResourcesAlreadySent => {}
        }
    }

    fn queue(&mut self, ci: usize, m: &Svc) {
        let Some(conn) = self.conns[ci].as_mut() else { return };
        let mut w = BitWriter::new(1 << 16);
        svc::write(&mut w, &self.tables, m);
        let n = w.pos();
        let mut b = w.finish();
        b.truncate(n.div_ceil(8));
        conn.pending.push(b);
    }

    /// `SV_SendClientMessages`, the netchan part: queued reliable data into the reliable buffer when it is free,
    /// then one datagram per connection.
    fn send<T: Transport>(&mut self, t: &mut T) {
        let sizes = BlockSizes { frag: 1400, split: 0, unreliable: 1400 };
        for conn in self.conns.iter_mut().flatten() {
            if matches!(conn.slot, Slot::Zombie | Slot::Free) {
                continue;
            }
            if !conn.pending.is_empty() {
                for b in conn.pending.drain(..) {
                    conn.chan.message().write_bytes(&b);
                }
            }
            if let Some(d) = conn.chan.transmit(&[], 0, sizes) {
                t.send(conn.peer, d);
            }
        }
    }

    /// `SV_CheckTimeouts` (`sv_main.c:508-560`).
    fn check_timeouts<S, G>(&mut self, e: &mut Engine<S>, game: &mut G)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
    {
        for ci in std::mem::take(&mut self.zombies) {
            self.conns[ci] = None;
        }
        let realtime = e.realtime;
        for ci in 0..self.conns.len() {
            let Some(conn) = self.conns[ci].as_ref() else { continue };
            let late = match conn.slot {
                Slot::Spawned => conn.last_received < realtime - self.timeout,
                Slot::Connected(_) | Slot::Spawning => conn.started < realtime - self.connect_timeout && conn.last_received < realtime - self.connect_timeout,
                _ => false,
            };
            if late {
                e.drop_client(game, ClientId(ci as u8));
                if let Some(conn) = self.conns[ci].as_mut() {
                    conn.slot.drop_client();
                }
                self.zombies.push(ci);
            }
        }
    }
}

/// `svc_serverdata`'s hull bytes: per hull, mins then maxs, each as a signed char.
fn hull_bytes(h: &csrs_world::pm::PlayerHulls) -> [u8; 24] {
    let mut out = [0u8; 24];
    for i in 0..4 {
        for k in 0..3 {
            out[i * 6 + k] = h.mins[i][k] as i8 as u8;
            out[i * 6 + 3 + k] = h.maxs[i][k] as i8 as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_rfc_1321() {
        let hex = |d: [u8; 16]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(md5(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")), "57edf4a22be3c955ac49da2e2107b67a");
    }

    #[test]
    fn challenges_depend_on_address_salts_and_window() {
        let s = [7i32; 16];
        let a = challenge(&[10, 0, 0, 1], &s, 3);
        assert_eq!(a, challenge(&[10, 0, 0, 1], &s, 3));
        assert_ne!(a, challenge(&[10, 0, 0, 2], &s, 3));
        assert_ne!(a, challenge(&[10, 0, 0, 1], &s, 4));
        assert_eq!(challenge_window(14.9), 2);
    }
}
