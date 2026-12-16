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
//! 3. the sign-on payloads (`new`, `sendres`, `spawn`: [`crate::signon`]) go out as fragmented reliable buffers;
//! 4. every frame (`SV_SendClientMessages`): the engine's pending reliable bits for each client go into its netchan
//!    first, in the order the engine wrote them; then a client due a packet and not choked by its rate gets one
//!    datagram, whose unreliable part is its snapshot ([`crate::snapshot`]) once it is spawned;
//! 5. a spawned client silent for `sv_timeout` (65 s) of host time, or a connecting one for `sv_connect_timeout`
//!    (60 s), is dropped; a dropped slot is a zombie for one frame.
//!
//! The engine keeps what is authoritative (entities, clocks, buffers of bits it wrote); this module keeps only the
//! per-connection protocol state (netchan, sign-on machine, rate clock), so a host can drop a connection without
//! touching the simulation.

use std::collections::VecDeque;

use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::table::Tables;
use csrs_game::{ClientId, EntityStore, Game};
use csrs_msg::clc::{self, Clc};
use csrs_msg::server::ServerState;
use csrs_msg::svc::{self, Svc};
use csrs_msg::Step;
use csrs_netchan::chan::{BlockSizes, Config, Netchan, Sock, DEFAULT_SEQUENCE_WINDOW};
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::RandomLong;
use csrs_signon::oob::{ClientOob, ServerOob};
use csrs_signon::server::{self as signon, OobAnswer, Placement, Policy, Reply, Slot};

use crate::client::{usercmd_from_bytes, ClientMove};
use crate::msg::NetState;
use crate::time::HostFrame;
use crate::{Cx, Engine};

/// A peer as the transport numbers it, with the address bytes the challenge is computed from (an IPv4 address,
/// or the WebSocket gateway's view of one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Peer {
    pub id: u64,
    pub addr: [u8; 4],
    /// The remote port (the WebSocket's TCP port), for the address the game sees.
    pub port: u16,
}

impl Peer {
    /// `NET_AdrToString` (`net_ws.c:662-683`) for an IPv4 or IPv4 WebSocket peer: `a.b.c.d:port`.
    pub fn address(&self) -> String {
        let [a, b, c, d] = self.addr;
        format!("{a}.{b}.{c}.{d}:{}", self.port)
    }
}

/// A datagram transport: the only way packets reach the engine.
pub trait Transport {
    fn recv(&mut self) -> Option<(Peer, Vec<u8>)>;
    fn send(&mut self, to: Peer, data: Vec<u8>);
    /// Whether big datagrams are cut into split packets (`NET_SendLong`): UDP does, a WebSocket carries any
    /// datagram whole (`net_ws.c:1622-1628`).
    fn splits(&self) -> bool {
        false
    }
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

/// One connected client: what the transport keeps (the engine keeps the rest in [`crate::signon::ClientNet`]).
#[derive(Debug)]
struct Conn {
    peer: Peer,
    chan: Netchan,
    slot: Slot,
    sv: ServerState,
    /// `cl->extensions`: `NET_EXT_SPLITSIZE` decides whether datagrams may be split.
    extensions: i32,
    /// `netchan.connect_time`, `netchan.last_received`, `netchan.cleartime`, host time.
    started: f64,
    last_received: f64,
    cleartime: f64,
}

/// `SV_GetFragmentSize` (`sv_client.c:161-200`): the fragment chunk size from `cl_dlmax` (bounded 508..64000,
/// halved in game unless `cl_frmax` names a size in that range), split packets only with `NET_EXT_SPLITSIZE`, and
/// the unreliable limit from `cl_urmax` (the whole message when unset).
pub fn block_sizes(userinfo: &str, extensions: i32, spawned: bool) -> BlockSizes {
    use csrs_netchan::info::{q_atoi, value_for_key};
    const FRAGMENT_MIN_SIZE: i32 = 508;
    const FRAGMENT_MAX_SIZE: i32 = 64000;
    let ur = q_atoi(value_for_key(userinfo, "cl_urmax"));
    let unreliable = if ur == 0 { csrs_netchan::chan::NET_MAX_MESSAGE } else { ur.clamp(FRAGMENT_MAX_SIZE, csrs_netchan::chan::NET_MAX_MESSAGE as i32) as usize };
    let size = q_atoi(value_for_key(userinfo, "cl_dlmax")).clamp(FRAGMENT_MIN_SIZE, FRAGMENT_MAX_SIZE);
    let split = if extensions & csrs_netchan::cookie::NET_EXT_SPLITSIZE != 0 { size as usize } else { 0 };
    let frag = if spawned {
        let frmax = q_atoi(value_for_key(userinfo, "cl_frmax"));
        if !(FRAGMENT_MIN_SIZE..=FRAGMENT_MAX_SIZE).contains(&frmax) {
            size / 2
        } else {
            frmax
        }
    } else {
        size
    };
    BlockSizes { frag: frag as usize, split, unreliable }
}

/// `sv_failuretime` (`sv_main.c`): a client silent for longer is sent nothing until it speaks again.
pub const SV_FAILURETIME: f64 = 0.5;
/// `UDP_HEADER_SIZE` (`net_chan.c:29`): counted against the rate for every datagram, whatever the transport.
pub const UDP_HEADER_SIZE: usize = 28;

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
    /// `net.sequence_number` for split datagrams (one per process in C).
    splitter: csrs_netchan::split::Splitter,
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
    /// `tables`: the delta tables from the game's `delta.lst`, which `clc_move` is decoded with (the engine has
    /// its own copy, [`Engine::set_delta`], for everything it encodes).
    pub fn new(tables: Tables, max_clients: u8) -> Self {
        NetServer {
            tables,
            conns: (0..max_clients).map(|_| None).collect(),
            zombies: Vec::new(),
            timeout: SV_TIMEOUT,
            connect_timeout: SV_CONNECT_TIMEOUT,
            dropped_packets: 0,
            splitter: Default::default(),
        }
    }

    /// The sign-on state of a client slot, if connected.
    pub fn slot(&self, c: ClientId) -> Option<&Slot> {
        self.conns.get(usize::from(c.0)).and_then(|c| c.as_ref()).map(|c| &c.slot)
    }

    /// The client a peer holds, if any.
    pub fn client_of(&self, peer: Peer) -> Option<ClientId> {
        self.conns.iter().position(|c| c.as_ref().is_some_and(|c| c.peer == peer)).map(|i| ClientId(i as u8))
    }

    /// One host frame with the network in it: `Host_ServerFrame` (`sv_main.c:754-797`): packets, movevars,
    /// timeouts, the game frame, then each client's message.
    pub fn frame<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, host: HostFrame)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        // A level change queued during the last frame runs first (`COM_Frame`: `STATE_CHANGELEVEL`, then this frame).
        if let Some(map) = e.take_pending_level() {
            self.level_change(e, game, t, &map);
        }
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
        e.update_movevars();
        self.check_timeouts(e, game, t);
        if !e.frame_simulate(game) {
            return;
        }
        self.send_client_messages(e, game, t);
        e.frame_end();
    }

    /// A multiplayer level change (`SV_ChangeLevel`, `sv_save.c:2036-2104`), with the network's part of it:
    /// 1. `SV_InactivateClients` (`sv_frame.c:929-960`): every slot from connected up goes back to connected
    ///    ([`Slot::level_change`]) and its unsent reliable data is dropped; the engine does its side
    ///    ([`Engine::inactivate_clients`]);
    /// 2. `SV_FinalMessage` (`sv_main.c:1104-1142`): `svc_stufftext "reconnect\n"` to each of them as an unreliable
    ///    netchan payload, all clients once and then all again;
    /// 3. the new map: `SV_DeactivateServer`, `SV_SpawnServer`, `ResetGlobalState`, `SV_SpawnEntities`,
    ///    `SV_ActivateServer` ([`Engine::run_level_change`]);
    /// 4. `SV_ActivateServer`'s loop (`sv_init.c:630-640`): `Netchan_Clear` on each client from connected up.
    ///
    /// The clients answer `reconnect`: the browser client and `csrs-probe` disconnect and connect again from
    /// `getchallenge` (the CSJS change, `csrs_signon::client::Client::reconnect`); a C client in `ca_connected`
    /// would send `new` on the same channel.
    fn level_change<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, map: &str)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        let mut told = Vec::new();
        for ci in 0..self.conns.len() {
            let Some(conn) = self.conns[ci].as_mut() else { continue };
            if conn.slot.level_change() {
                conn.chan.message().clear();
                told.push(ci);
            }
        }
        e.inactivate_clients(game);
        let mut msg = BitWriter::new(64);
        svc::write(&mut msg, &self.tables, &Svc::StuffText(csrs_msg::Text::new(b"reconnect\n")));
        for _ in 0..2 {
            for &ci in &told {
                let Some(conn) = self.conns[ci].as_mut() else { continue };
                let sizes = block_sizes(&e.clients[ci].net.userinfo, conn.extensions, false);
                if let Some(d) = conn.chan.transmit(msg.data(), msg.pos(), sizes) {
                    t.send(conn.peer, d);
                }
            }
        }
        if let Err(err) = e.run_level_change(game, map) {
            e.messages.push(format!("Error: changelevel {map} failed: {err}"));
            return;
        }
        for conn in self.conns.iter_mut().flatten() {
            if matches!(conn.slot, Slot::Connected(_) | Slot::Spawning | Slot::Spawned) {
                conn.chan.clear();
                conn.cleartime = 0.0;
            }
        }
    }

    /// The transport lost a peer (a WebSocket closed): the client is dropped as on a timeout, without waiting.
    pub fn peer_closed<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, peer: Peer)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        if let Some(c) = self.client_of(peer) {
            self.drop_conn(e, game, t, usize::from(c.0), "connection closed");
        }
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
                let a = match conn.chan.process(d) {
                    Ok(a) => a,
                    Err(_) => {
                        self.dropped_packets += 1;
                        return;
                    }
                };
                conn.last_received = e.realtime;
                // `Netchan_Process` returned false (only fragments came): nothing more (`sv_main.c:418-419`).
                let Some(m) = a.message else { return };
                let mut msgs = vec![(m.data, m.start_bit, m.end_bit)];
                if conn.chan.incoming_ready(0) {
                    if let Some(Ok(asm)) = conn.chan.copy_normal_fragments() {
                        let n = asm.data.len() * 8;
                        msgs.push((asm.data, 0, n));
                    }
                }
                for (data, start, end) in msgs {
                    let Some(conn) = self.conns[ci].as_ref() else { return };
                    if matches!(conn.slot, Slot::Zombie | Slot::Free) {
                        return;
                    }
                    // Reply at the end of the frame to a client not yet in the game (and always in single player).
                    if e.settings.max_clients == 1 || !matches!(conn.slot, Slot::Spawned) {
                        e.clients[ci].net.send_net_message = true;
                    }
                    self.client_message(e, game, t, ci, &data, start, end, a.dropped);
                    e.restore_globals();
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
        // A slot without a transport may still hold a fake client (`SV_FindEmptySlot` wants `cs_free`).
        let free = (0..self.conns.len()).find(|&ci| self.conns[ci].is_none() && !e.clients.get(ci).is_some_and(|cl| cl.fake));
        let placement = if reuse.is_some() { Placement::Reuse } else if free.is_some() { Placement::New } else { Placement::Full };
        let policy = Admission { salts: &e.challenge_salt, addr: peer.addr, realtime: e.realtime, placement };
        match signon::on_oob(&m, own, e.offers_test_packet(), &policy) {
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
                // A reconnect from the same peer: the old connection is dropped first (`SV_DropClient`, quietly).
                if self.conns[ci].is_some() {
                    e.net_drop(game, c);
                    self.conns[ci] = None;
                }
                let ClientOob::Connect(k) = &m else { return };
                let n = &acc.negotiated;
                let config = Config { sock: Sock::Server, qport: n.qport as u16, use_lzss: true, use_cookie: n.cookie.is_some(), local: false, sequence_window: DEFAULT_SEQUENCE_WINDOW };
                let mut chan = Netchan::setup(config, &mut EngineRng(&mut e.rng));
                if let Some(k) = n.cookie {
                    chan.set_cookie(k);
                }
                self.conns[ci] = Some(Conn {
                    peer,
                    chan,
                    slot: Slot::Connected(Default::default()),
                    sv: ServerState::new(self.tables.clone()),
                    extensions: n.extensions,
                    started: e.realtime,
                    last_received: e.realtime,
                    cleartime: 0.0,
                });
                // The game's `ClientConnect` waits for `new` (`SV_New_f`); here only the slot and the userinfo.
                e.net_connect(game, c, &k.userinfo, &k.protinfo, &peer.address());
                if let Ok(b) = acc.reply.encode() {
                    t.send(peer, b);
                }
            }
            OobAnswer::Info => {
                let ClientOob::Info { protocol } = m else { return };
                let conns = &self.conns;
                if let Some(reply) = info_reply(e, protocol, |ci| conns.get(ci).is_some_and(Option::is_some)) {
                    if let Ok(b) = reply.encode() {
                        t.send(peer, b);
                    }
                }
            }
            OobAnswer::TestPacket { size } => {
                // Out of the data's range: a challenge that asks for no test (`sv_client.c:894-898`).
                let o = match e.test_packet(size) {
                    Some(p) => ServerOob::TestPacket(p),
                    None => ServerOob::Challenge { challenge: own, bandwidth_test: false },
                };
                if let Ok(b) = o.encode() {
                    t.send(peer, b);
                }
            }
            OobAnswer::None => {}
        }
    }

    /// `SV_ExecuteClientMessage` (`sv_client.c:3674-3752`).
    #[allow(clippy::too_many_arguments)]
    fn client_message<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, ci: usize, data: &[u8], start: usize, end: usize, dropped: i32)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        let c = ClientId(ci as u8);
        let mut r = BitReader::with_bits(data, end);
        if r.seek(start).is_err() {
            return;
        }
        let Some(conn) = self.conns[ci].as_mut() else { return };
        e.client_message_begin(c, conn.chan.incoming_acknowledged, conn.chan.outgoing_sequence);
        conn.sv.begin();
        let seq = conn.chan.incoming_sequence;
        loop {
            let Some(conn) = self.conns[ci].as_mut() else { return };
            if matches!(conn.slot, Slot::Zombie | Slot::Free) {
                return;
            }
            let m = match conn.sv.read(&mut r) {
                Step::Msg(m) => m,
                Step::End { .. } => return,
                // An overflowing read or an unknown command: the client is dropped.
                Step::Err(_) => {
                    self.drop_conn(e, game, t, ci, "bad message");
                    return;
                }
            };
            match &m.msg {
                Clc::Delta(d) => e.client_delta(c, *d),
                Clc::StringCmd(text) => {
                    let world = signon::World { spawncount: e.spawncount, maxclients: e.settings.max_clients };
                    let reply = conn.slot.string_cmd(&text.bytes, &world);
                    self.reply(e, game, t, c, reply, &text.bytes);
                }
                Clc::Move(mv) => {
                    let key = (m.start + 8) >> 3;
                    let size = (m.end >> 3) as isize - key as isize - 1;
                    let checksum_ok = size >= 0 && key + 1 + size as usize <= data.len() && clc::block_sequence_crc(&data[key + 1..key + 1 + size as usize], seq as i32) == mv.checksum;
                    let cmds = mv.decoded.iter().filter_map(|b| usercmd_from_bytes(b)).collect();
                    let cm = ClientMove { packet_loss: mv.packet_loss, numbackup: mv.numbackup, numcmds: mv.newcmds, cmds, checksum_ok };
                    if matches!(conn.slot, Slot::Spawned) {
                        e.client_move(game, c, &cm, dropped, seq);
                        // A move the engine refused (a bad checksum is a cheat, `sv_client.c:3410-3417`).
                        if !e.clients.get(ci).is_some_and(|k| k.active) {
                            self.drop_conn(e, game, t, ci, "bad move");
                            return;
                        }
                    }
                }
                Clc::FileConsistency { replies, .. } => {
                    // `SV_ParseConsistencyResponse`, only while an answer is due (`FCL_FORCE_UNMODIFIED`,
                    // `sv_client.c` reads it in any state but the engine ignores a second one).
                    if e.clients.get(ci).is_some_and(|k| k.net.force_unmodified) {
                        if let Err(why) = e.consistency_response(game, c, replies) {
                            self.drop_conn(e, game, t, ci, &why);
                            return;
                        }
                    }
                }
                // Resource lists (customizations), voice and cvar answers are read and not used (no game here asks
                // for them).
                _ => {}
            }
        }
    }

    /// The engine's part of a sign-on reply: each payload is one fragmented reliable buffer, after whatever reliable
    /// data the engine already had for this client.
    fn reply<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, c: ClientId, reply: Reply, text: &[u8])
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        let ci = usize::from(c.0);
        match reply {
            Reply::ServerData | Reply::ServerDataAgain => {
                // `SV_New_f`: a client that was in the game leaves it first.
                if e.clients[ci].net.state == NetState::Spawned {
                    e.drop_client(game, c);
                    e.set_net_state(c, NetState::Connected);
                }
                match e.net_new(game, c) {
                    Ok(msg) => self.fragments(e, ci, &msg),
                    Err(reason) => {
                        for o in ServerOob::rejection(&format!("{reason}\n")) {
                            if let Ok(b) = o.encode() {
                                if let Some(conn) = self.conns[ci].as_ref() {
                                    t.send(conn.peer, b);
                                }
                            }
                        }
                        self.drop_conn(e, game, t, ci, "refused by the game");
                    }
                }
            }
            Reply::Resources => {
                let msg = e.net_resources(c);
                // The client's consistency answer is read against this list (`SV_ParseConsistencyResponse` reads
                // the server's own resource flags).
                if let Some(Some(conn)) = self.conns.get_mut(ci) {
                    conn.sv.learn_resources(&e.resource_list_for_reader());
                }
                self.fragments(e, ci, &msg);
            }
            Reply::PutInServer => {
                let msg = e.net_spawn(game, c);
                self.fragments(e, ci, &msg);
            }
            Reply::Spawned => e.net_begin(game, c),
            Reply::Dropped => self.drop_conn(e, game, t, ci, "disconnect"),
            Reply::NotSignon => {
                let text = String::from_utf8_lossy(text).into_owned();
                let toks = csrs_text::parse::tokens(text.as_bytes(), 1024, csrs_text::parse::Flags::NONE);
                let word = |i: usize| toks.get(i).map(|t| String::from_utf8_lossy(&t.text).into_owned()).unwrap_or_default();
                match word(0).as_str() {
                    "setinfo" => e.net_setinfo(c, &word(1), &word(2)),
                    // `kill`: `SV_Kill_f` (S4 6c part 5). The engine's other commands (`ucmds`, `sv_client.c:3073-3099`):
                    // no game here needs them.
                    "kill" => e.client_kill(game, c),
                    "_sv_build_info" | "dlfile" | "god" | "info" | "noclip" | "notarget" | "pause" | "status" => {}
                    _ => e.client_command(game, c, &text),
                }
            }
            Reply::NotValid | Reply::ResourcesAlreadySent => {}
        }
    }

    /// The engine's pending reliable bits for client `ci` into its netchan, in order (`MSG_WriteBits` when they
    /// fit, a fragmented buffer otherwise, as `SV_UpdateToReliableMessages` does).
    fn drain<S: EntityStore>(&mut self, e: &mut Engine<S>, ci: usize) {
        let Some(conn) = self.conns[ci].as_mut() else { return };
        let Some(w) = e.take_reliable(ClientId(ci as u8)) else { return };
        if w.bytes_written() < crate::msg::bytes_left(conn.chan.message()) {
            crate::msg::append(conn.chan.message(), &w);
        } else {
            let sizes = block_sizes(&e.clients[ci].net.userinfo, conn.extensions, matches!(conn.slot, Slot::Spawned));
            conn.chan.create_fragments(&w, sizes.frag);
        }
    }

    /// `Netchan_CreateFragments` for a sign-on payload, after the engine's pending reliable data.
    fn fragments<S: EntityStore>(&mut self, e: &mut Engine<S>, ci: usize, msg: &BitWriter) {
        self.drain(e, ci);
        let Some(conn) = self.conns[ci].as_mut() else { return };
        let sizes = block_sizes(&e.clients[ci].net.userinfo, conn.extensions, matches!(conn.slot, Slot::Spawned));
        conn.chan.create_fragments(msg, sizes.frag);
    }

    /// `SV_DropClient` (`sv_client.c:641-712`) for a connection: `svc_disconnect` after anything pending, the
    /// engine's part (the game's `ClientDisconnect` if the client was in the game, the other clients told), one
    /// last datagram at once, and the slot a zombie.
    fn drop_conn<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T, ci: usize, why: &str)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        let Some(conn) = self.conns[ci].as_ref() else { return };
        if matches!(conn.slot, Slot::Zombie | Slot::Free) {
            return;
        }
        self.drain(e, ci);
        let c = ClientId(ci as u8);
        let name = e.clients[ci].name.clone();
        e.messages.push(format!("{name} dropped: {why}"));
        let Some(conn) = self.conns[ci].as_mut() else { return };
        svc::write(conn.chan.message(), &self.tables, &Svc::Disconnect);
        e.net_drop(game, c);
        let Some(conn) = self.conns[ci].as_mut() else { return };
        conn.slot.drop_client();
        let sizes = block_sizes("", conn.extensions, false);
        let realtime = e.realtime;
        if let Some(d) = conn.chan.transmit(&[], 0, sizes) {
            Self::count_rate(conn, d.len(), DEFAULT_RATE_F, realtime);
            t.send(conn.peer, d);
        }
        if !self.zombies.contains(&ci) {
            self.zombies.push(ci);
        }
    }

    /// `Netchan_CanPacket` (`net_chan.c:308-318`): a client not in the game is never choked.
    fn can_packet(conn: &mut Conn, choke: bool, realtime: f64) -> bool {
        if !choke {
            conn.cleartime = realtime;
            return true;
        }
        conn.cleartime < realtime
    }

    /// The rate bookkeeping after a send (`net_chan.c:1813-1820`): the datagram and a UDP header's worth of bytes
    /// at the client's rate, as a C `float` reciprocal.
    fn count_rate(conn: &mut Conn, bytes: usize, rate: f64, realtime: f64) {
        let f_rate = 1.0f32 / rate as f32;
        if conn.cleartime < realtime {
            conn.cleartime = realtime;
        }
        conn.cleartime += (bytes + UDP_HEADER_SIZE) as f64 * f64::from(f_rate);
    }

    /// `SV_SendClientMessages` (`sv_frame.c:811-890`), after `SV_UpdateToReliableMessages`.
    fn send_client_messages<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        e.update_to_reliable_messages(game);
        let realtime = e.realtime;
        let frametime = e.frametime;
        for ci in 0..self.conns.len() {
            let Some(conn) = self.conns[ci].as_ref() else { continue };
            if matches!(conn.slot, Slot::Zombie | Slot::Free) {
                continue;
            }
            // `FCL_SKIP_NET_MESSAGE`: a level change was queued this frame (`sv_frame.c:829-833`).
            if std::mem::take(&mut e.clients[ci].net.skip_message) {
                continue;
            }
            self.drain(e, ci);
            let c = ClientId(ci as u8);
            let Some(conn) = self.conns[ci].as_mut() else { continue };
            let spawned = matches!(conn.slot, Slot::Spawned);
            let n = &mut e.clients[ci].net;
            if spawned {
                let until = n.next_messagetime - (realtime + frametime);
                if until <= 0.0 || until > 2.0 {
                    n.send_net_message = true;
                }
            }
            let mut dropped = false;
            if conn.chan.message().overflowed() {
                conn.chan.message().clear();
                n.datagram.clear();
                e.messages.push(format!("reliable overflow for {}", e.clients[ci].name));
                self.drop_conn(e, game, t, ci, "overflowed");
                dropped = true;
                if let Some(conn) = self.conns[ci].as_mut() {
                    conn.cleartime = 0.0;
                }
                e.clients[ci].net.send_net_message = true;
            } else if n.send_net_message && SV_FAILURETIME < realtime - conn.last_received {
                n.send_net_message = false;
            }
            if !e.clients[ci].net.send_net_message {
                continue;
            }
            let Some(conn) = self.conns[ci].as_mut() else { continue };
            let spawned = spawned && !dropped;
            if !Self::can_packet(conn, spawned, realtime) {
                e.clients[ci].net.chokecount += 1;
                continue;
            }
            let n = &mut e.clients[ci].net;
            n.next_messagetime = realtime + frametime + n.next_messageinterval;
            n.send_net_message = false;
            let rate = n.rate;
            let sizes = block_sizes(&n.userinfo, conn.extensions, spawned);
            let seq = conn.chan.outgoing_sequence;
            let datagram = if spawned { e.client_datagram(game, c, seq) } else { None };
            // `client_datagram` may write reliable messages for this client (none today): keep them in order.
            self.drain(e, ci);
            let Some(conn) = self.conns[ci].as_mut() else { continue };
            let sent = match &datagram {
                Some(w) => conn.chan.transmit(w.data(), w.pos(), sizes),
                None => conn.chan.transmit(&[], 0, sizes),
            };
            match sent {
                Some(d) => {
                    Self::count_rate(conn, d.len(), rate, realtime);
                    let peer = conn.peer;
                    if t.splits() && sizes.split > 0 {
                        for piece in self.splitter.split(&d, sizes.split) {
                            t.send(peer, piece);
                        }
                    } else {
                        t.send(peer, d);
                    }
                }
                None => e.messages.push(format!("{}: reliable message overflowed, nothing sent", e.clients[ci].name)),
            }
        }
    }

    /// `SV_CheckTimeouts` (`sv_main.c:508-560`).
    fn check_timeouts<S, G, T>(&mut self, e: &mut Engine<S>, game: &mut G, t: &mut T)
    where
        S: EntityStore,
        G: for<'a> Game<Cx<'a, S>>,
        T: Transport,
    {
        for ci in std::mem::take(&mut self.zombies) {
            self.conns[ci] = None;
            e.set_net_state(ClientId(ci as u8), NetState::Free);
        }
        // A kicked fake client's zombie (S4 task 9): freed at the same check as a connection's.
        e.free_fake_zombies(|ci| self.conns.get(ci).is_some_and(|c| c.is_some()));
        let realtime = e.realtime;
        for ci in 0..self.conns.len() {
            let Some(conn) = self.conns[ci].as_ref() else { continue };
            let late = match conn.slot {
                Slot::Spawned => conn.last_received < realtime - self.timeout,
                Slot::Connected(_) | Slot::Spawning => conn.started < realtime - self.connect_timeout && conn.last_received < realtime - self.connect_timeout,
                _ => false,
            };
            if late {
                self.drop_conn(e, game, t, ci, "timed out");
            }
        }
        // Network clients a console `kick` named since the last frame (`SV_KickPlayer`; the drop is the transport's).
        for c in e.take_pending_kicks() {
            self.drop_conn(e, game, t, usize::from(c.0), "Kicked");
        }
    }
}

/// `DEFAULT_RATE` as the netchan starts with it.
const DEFAULT_RATE_F: f64 = crate::signon::DEFAULT_RATE;

/// `SV_Info` (`sv_client.c:926-974`): the short server description a browser or a server list asks for with
/// `info <protocol>`. Nothing in single player; `<host>: wrong version` for another protocol; otherwise `p`, `map`,
/// `dm`, `team`, `coop`, `numcl`, `maxcl`, `gamedir`, `password` and, last and cut to what is left of 512 bytes,
/// `host`. The counts follow `SV_GetPlayerCount` (`:44-62`): clients at least connected, fake ones apart (they do
/// not count in `numcl`). `dm` is the engine's rule (more than one client, no `coop`); `team` is
/// `globals->teamplay`, which only the game sets and the engine does not see yet: 0 here [recorded gap].
fn info_reply<S: EntityStore>(e: &Engine<S>, protocol: i32, connected: impl Fn(usize) -> bool) -> Option<ServerOob> {
    const SIZE: usize = 512;
    if e.settings.max_clients <= 1 {
        return None;
    }
    let host = e.cvars.string("hostname");
    if protocol != csrs_signon::oob::PROTOCOL_VERSION {
        return Some(ServerOob::Info(format!("{host}: wrong version\n")));
    }
    let players = (0..usize::from(e.settings.max_clients)).filter(|&ci| connected(ci) && !e.clients.get(ci).is_some_and(|c| c.fake)).count();
    let password = { let p = e.cvars.string("sv_password"); !p.is_empty() && !p.eq_ignore_ascii_case("none") };
    let mut s = String::new();
    // `Info_SetValueForKey` (`sv_client.c`, `SV_Info`): none of these keys is there yet or starts with `*`.
    let set = |s: &mut String, k: &str, v: &str| {
        if let Some(n) = crate::info::set_value_for_key(s, k, v, SIZE) {
            *s = n;
        }
    };
    set(&mut s, "p", &csrs_signon::oob::PROTOCOL_VERSION.to_string());
    set(&mut s, "map", &e.map_name);
    set(&mut s, "dm", if e.settings.max_clients > 1 { "1" } else { "0" });
    set(&mut s, "team", "0");
    set(&mut s, "coop", "0");
    set(&mut s, "numcl", &players.to_string());
    set(&mut s, "maxcl", &e.settings.max_clients.to_string());
    set(&mut s, "gamedir", &e.settings.game_folder);
    set(&mut s, "password", if password { "1" } else { "0" });
    // `remaining = sizeof(s) - strlen(s) - sizeof("\\host\\") - 1`, then `Q_strncpy(temp, host, remaining)`,
    // which keeps at most `remaining - 1` bytes.
    let remaining = SIZE.checked_sub(s.len() + "\\host\\".len() + 1 + 1)?;
    let mut cut = host.len().min(remaining.saturating_sub(1));
    while !host.is_char_boundary(cut) {
        cut -= 1;
    }
    set(&mut s, "host", &host[..cut]);
    Some(ServerOob::Info(s))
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
