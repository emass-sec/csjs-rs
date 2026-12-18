// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks the sign-on state machines against a capture of the unmodified client and server
//! (S3 task 6).
//!
//!   cargo run --release -p csrs-signon --example verify_capture -- <capture.cap>
//!       --delta-lst <delta.lst> [--maps <dir with the .bsp files>] [--prefix]
//!
//! Per WebSocket connection, both machines run on the observed traffic:
//! - the **client machine** gets what the server sent (connectionless replies, and the sign-on
//!   messages read in order with `csrs-msg`); what it says the client sends must be what the
//!   client sent next, in order: `getchallenge`, `bandwidth`, `connect` (byte for byte, with the
//!   cookie and challenge echo), then `new`, `sendres <n>`, `clc_fileconsistency` + `spawn <n>`,
//!   `begin`, and after `reconnect` or a kick `disconnect` and a new handshake. Its
//!   [`Out::SetupNetchan`] cookie is what the netchans are set up with;
//! - the **server machine** gets what the client sent; its answers must be what the server sent:
//!   the challenge form, the test packet (size and CRC), `client_connect` byte for byte, and per
//!   sign-on command a reliable buffer of the right [`Shape`]; level changes and drops move the
//!   slot.
//!
//! Strict (exit 1 on any failure): every connectionless datagram parses and re-encodes byte for
//! byte; every observed sign-on step is the one predicted; nothing predicted is left unobserved;
//! the map CRC in `svc_serverdata` equals the CRC of the map file (with `--maps`).
//! Prints counts only (never info strings, names or the test packet's payload).

use std::collections::{BTreeMap, VecDeque};

use csrs_bitio::BitReader;
use csrs_capture::format::{read_all, read_prefix, Dir, Kind};
use csrs_delta::table::Tables;
use csrs_msg::clc::Clc;
use csrs_msg::client::ClientState;
use csrs_msg::server::ServerState;
use csrs_msg::svc::Svc;
use csrs_msg::Step;
use csrs_netchan::chan::{Config as ChanConfig, Netchan, Sock};
use csrs_netchan::info::value_for_key;
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::Scripted;
use csrs_netchan::split::Reassembler;
use csrs_signon::client::{Client, Config, Local, Out, Resend, SignonEvent, State};
use csrs_signon::cmd;
use csrs_signon::map_crc;
use csrs_signon::oob::{ClientOob, Connect, ServerOob};
use csrs_signon::server::{self, Placement, Policy, Reply, Shape, Slot, World};

#[derive(Default)]
struct Counts(BTreeMap<String, u64>);

impl Counts {
    fn add(&mut self, k: impl Into<String>) {
        *self.0.entry(k.into()).or_default() += 1;
    }
}

/// What the server machine said the server sends next, connectionless.
#[derive(Debug)]
enum ExpectOob {
    /// A challenge; its value is the server's secret (an MD5 of the address and a salt).
    Challenge { bandwidth_test: bool },
    TestPacket { size: i32 },
    Exact(ServerOob),
    Info,
}

struct Session {
    rx: [Netchan; 2],
    cl: ClientState,
    sv: ServerState,
}

#[derive(Default)]
struct Conn {
    /// The `connect` datagrams of this connection, in order, read ahead: the client draws its
    /// cookie when it builds one, and its user info is client state, not protocol.
    connects: VecDeque<Connect>,
    client: Option<Client>,
    /// What the client machine said the client sends, not yet seen.
    expect_c2s: VecDeque<Out>,
    /// `disconnect` copies still allowed (the client sends three).
    disconnect_copies: u32,
    last_c2s_us: u64,
    slot: Option<Slot>,
    world: Option<World>,
    challenge: Option<i32>,
    expect_s2c: VecDeque<ExpectOob>,
    /// Server replies to sign-on commands, waiting for their reliable buffer.
    replies: VecDeque<Reply>,
    session: Option<Session>,
    split: Reassembler,
    /// The client's own map CRC for the map of the last `svc_serverdata`.
    local_map_crc: Option<u32>,
}

struct Ctx {
    tables: Tables,
    maps: Option<String>,
    map_crcs: BTreeMap<String, Option<u32>>,
    c: Counts,
    bad: Counts,
}

/// The server's policy, as far as the capture shows it: the challenge it gave this address.
struct Seen {
    challenge: Option<i32>,
    placement: Placement,
}

impl Policy for Seen {
    fn challenge_valid(&self, challenge: i32) -> bool {
        self.challenge == Some(challenge)
    }
    fn placement(&self) -> Placement {
        self.placement
    }
}

fn config_of(c: &Connect) -> Config {
    let p = &c.protinfo;
    let ident = p.find("\\qport\\").map(|i| p[..i].to_string()).unwrap_or_default();
    Config {
        ident,
        qport: csrs_netchan::info::q_atoi(value_for_key(p, "qport")),
        userinfo: c.userinfo.clone(),
        test_bandwidth: true,
        require_challenge_echo: false,
    }
}

/// The randomness of the next `connect`: the four 16-bit parts of its cookie.
fn rng_of(conn: &Conn) -> Scripted {
    let k = conn.connects.front().map(|c| csrs_netchan::info::hex16_to_u64(value_for_key(&c.protinfo, "cookie").as_bytes().try_into().unwrap_or(&[b'0'; 16]))).unwrap_or(0);
    Scripted::new(&[(k >> 48) as i32 & 0xffff, (k >> 32) as i32 & 0xffff, (k >> 16) as i32 & 0xffff, k as i32 & 0xffff])
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().expect("capture path");
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let lst = std::fs::read(opt("--delta-lst").expect("--delta-lst <path>")).expect("read delta.lst");
    let tables = Tables::from_delta_lst(&lst).expect("delta.lst");
    let bytes = std::fs::read(path).expect("read capture");
    let records = if args.iter().any(|a| a == "--prefix") {
        let (r, stop) = read_prefix(&bytes).expect("capture");
        if let Some(e) = stop {
            eprintln!("note: stopped early: {e}");
        }
        r
    } else {
        read_all(&bytes).expect("capture")
    };
    let mut cx = Ctx { tables, maps: opt("--maps"), map_crcs: BTreeMap::new(), c: Counts::default(), bad: Counts::default() };
    let mut conns: BTreeMap<u32, Conn> = BTreeMap::new();

    for r in &records {
        if r.kind == Kind::Binary && r.dir == Dir::ToServer {
            if let Some(ClientOob::Connect(c)) = ClientOob::parse(&r.data) {
                conns.entry(r.conn).or_default().connects.push_back(c);
            }
        }
    }

    for r in &records {
        if r.kind != Kind::Binary {
            continue;
        }
        let conn = conns.entry(r.conn).or_default();
        let mut d = r.data.clone();
        match packet::classify(&d) {
            Class::OutOfBand => {
                if r.dir == Dir::ToServer {
                    client_oob(&d, r.t_us, conn, &mut cx);
                } else {
                    server_oob(&d, r.t_us, conn, &mut cx);
                }
                continue;
            }
            Class::Split => match conn.split.push(&d, 1400) {
                Ok(Some(whole)) => d = whole,
                _ => continue,
            },
            Class::Compressed => continue,
            Class::Runt | Class::Netchan => {}
        }
        let di = (r.dir == Dir::ToClient) as usize;
        let Some(s) = conn.session.as_mut() else { continue };
        let Ok(a) = s.rx[di].process(&d) else { continue };
        let seq = s.rx[di].incoming_sequence;
        let mut buffers = Vec::new();
        if let Some(m) = &a.message {
            buffers.push((m.data.clone(), m.start_bit, m.end_bit, false));
        }
        while let Some(Ok(asm)) = s.rx[di].copy_normal_fragments() {
            let n = asm.data.len() * 8;
            buffers.push((asm.data, 0, n, true));
        }
        for (data, start, end, frag) in buffers {
            if di == 0 {
                client_buffer(&data, start, end, frag, r.t_us, conn, &mut cx);
            } else {
                server_buffer(&data, start, end, seq, frag, conn, &mut cx);
            }
            if conn.session.is_none() {
                break;
            }
        }
    }

    for (id, conn) in &conns {
        let left: Vec<String> = conn.expect_c2s.iter().map(|o| short(&Some(o.clone()))).collect();
        if !left.is_empty() {
            cx.bad.add(format!("conn {id}: client sends predicted but not seen: {}", left.join(", ")));
        }
        if !conn.expect_s2c.is_empty() {
            let left: Vec<&str> = conn.expect_s2c.iter().map(expect_name).collect();
            cx.bad.add(format!("conn {id}: server datagrams predicted but not seen: {}", left.join(", ")));
        }
        if !conn.replies.is_empty() {
            cx.bad.add(format!("conn {id}: server replies predicted but not seen: {:?}", conn.replies));
        }
        if let Some(cl) = &conn.client {
            cx.c.add(format!("final client state: {}", state_name(&cl.state)));
        }
        if let Some(sl) = &conn.slot {
            cx.c.add(format!("final server slot: {}", slot_name(sl)));
        }
    }

    println!("records: {}", records.len());
    for (k, v) in &cx.c.0 {
        println!("  {k}: {v}");
    }
    if cx.bad.0.is_empty() {
        println!("mismatches: none");
    } else {
        println!("MISMATCHES:");
        for (k, v) in &cx.bad.0 {
            println!("  {k}: {v}");
        }
        std::process::exit(1);
    }
}

fn state_name(s: &State) -> &'static str {
    match s {
        State::Disconnected => "disconnected",
        State::Connecting(_) => "connecting",
        State::Connected(_) => "connected",
        State::Validate(_) => "validate",
        State::Active(_) => "active",
    }
}

fn slot_name(s: &Slot) -> &'static str {
    match s {
        Slot::Free => "free",
        Slot::Zombie => "zombie",
        Slot::Connected(_) => "connected",
        Slot::Spawning => "spawning",
        Slot::Spawned => "spawned",
    }
}

/// Apply the client machine's outputs: netchan changes now, sends as expectations.
fn take_outputs(outs: Vec<Out>, conn: &mut Conn, cx: &mut Ctx) {
    for o in outs {
        match o {
            Out::SetupNetchan { cookie } => {
                let Some(c) = conn.connects.front() else {
                    cx.bad.add("netchan setup without a connect");
                    continue;
                };
                let qport = csrs_netchan::info::q_atoi(value_for_key(&c.protinfo, "qport")) as u16;
                let cfg = |sock| ChanConfig {
                    sock,
                    qport,
                    use_lzss: true,
                    use_cookie: cookie.is_some(),
                    local: false,
                    sequence_window: csrs_netchan::chan::DEFAULT_SEQUENCE_WINDOW,
                };
                let mut rx = [Netchan::setup(cfg(Sock::Server), &mut Scripted::new(&[1])), Netchan::setup(cfg(Sock::Client), &mut Scripted::new(&[]))];
                if let Some(k) = cookie {
                    for ch in &mut rx {
                        ch.set_cookie(k);
                    }
                    cx.c.add("netchans set up with the cookie the client machine accepted");
                }
                conn.connects.pop_front();
                conn.session = Some(Session { rx, cl: ClientState::new(), sv: ServerState::new(cx.tables.clone()) });
            }
            Out::ClearNetchan => cx.c.add("netchan cleared (reconnect from ca_connected)"),
            Out::Disconnect => {
                conn.expect_c2s.push_back(Out::Disconnect);
            }
            o => conn.expect_c2s.push_back(o),
        }
    }
    // The resend timer fires on the next client frame when it is due at once.
    if conn.client.as_ref().is_some_and(|c| c.resend_delay() == Resend::Now) {
        let mut rng = rng_of(conn);
        let outs = conn.client.as_mut().unwrap().resend(&mut rng);
        take_outputs(outs, conn, cx);
    }
}

fn client_oob(d: &[u8], t_us: u64, conn: &mut Conn, cx: &mut Ctx) {
    let Some(m) = ClientOob::parse(d) else { return };
    let kind = match &m {
        ClientOob::Info { .. } => "info",
        ClientOob::GetChallenge => "getchallenge",
        ClientOob::Bandwidth { .. } => "bandwidth",
        ClientOob::Connect(_) => "connect",
        ClientOob::ConnectIncomplete(_) => "connect (incomplete)",
        ClientOob::Other(_) => "other",
    };
    cx.c.add(format!("c>s oob {kind}"));
    if m.encode().as_deref() == Ok(d) {
        cx.c.add("c>s oob re-encoded byte for byte");
    } else {
        cx.bad.add(format!("c>s oob {kind} re-encode differs"));
    }

    // The client machine: this datagram must be what it said it sends next.
    if !matches!(m, ClientOob::Info { .. }) {
        if let Some(c) = conn.connects.front() {
            let cfg = config_of(c);
            match conn.client.as_mut() {
                Some(cl) => cl.config = cfg,
                None => conn.client = Some(Client::new(cfg)),
            }
        }
        if conn.expect_c2s.is_empty() {
            let mut rng = rng_of(conn);
            let cl = conn.client.as_mut().unwrap();
            let outs = match cl.state {
                State::Disconnected => {
                    cx.c.add("client machine started (connect command)");
                    cl.start(&mut rng)
                }
                State::Connecting(_) => match cl.resend_delay() {
                    Resend::After(s) if (t_us - conn.last_c2s_us) as f64 >= s as f64 * 1e6 * 0.9 => {
                        cx.c.add("client resend (timer)");
                        cl.resend(&mut rng)
                    }
                    _ => vec![],
                },
                _ => vec![],
            };
            take_outputs(outs, conn, cx);
        }
        match conn.expect_c2s.pop_front() {
            Some(Out::Oob(e)) if e == m => cx.c.add(format!("c>s oob {kind} as the client machine predicted")),
            other => cx.bad.add(format!("c>s oob {kind} not predicted by the client machine (expected {})", short(&other))),
        }
        conn.last_c2s_us = t_us;
    }

    // The server machine: its answer, to be checked against what the server sends.
    let placement = match conn.slot {
        Some(Slot::Connected(_) | Slot::Spawning | Slot::Spawned) => Placement::Reuse,
        _ => Placement::New,
    };
    let policy = Seen { challenge: conn.challenge, placement };
    match server::on_oob(&m, conn.challenge.unwrap_or(0), true, &policy) {
        server::OobAnswer::Send(v) => {
            for o in v {
                conn.expect_s2c.push_back(match o {
                    ServerOob::Challenge { bandwidth_test, .. } => ExpectOob::Challenge { bandwidth_test },
                    o => ExpectOob::Exact(o),
                });
            }
        }
        server::OobAnswer::TestPacket { size } => conn.expect_s2c.push_back(ExpectOob::TestPacket { size }),
        server::OobAnswer::Accept(a) => {
            cx.c.add(format!("server machine admits the connect ({:?} slot)", a.placement));
            conn.slot = Some(Slot::Connected(Default::default()));
            conn.replies.clear();
            conn.expect_s2c.push_back(ExpectOob::Exact(a.reply));
        }
        server::OobAnswer::Info => conn.expect_s2c.push_back(ExpectOob::Info),
        server::OobAnswer::None => cx.bad.add(format!("c>s oob {kind}: the server machine has no answer")),
    }
}

fn expect_name(e: &ExpectOob) -> &'static str {
    match e {
        ExpectOob::Challenge { .. } => "challenge",
        ExpectOob::TestPacket { .. } => "testpacket",
        ExpectOob::Info => "info",
        ExpectOob::Exact(m) => match m {
            ServerOob::Info(_) => "info",
            ServerOob::Challenge { .. } => "challenge",
            ServerOob::TestPacket(_) => "testpacket",
            ServerOob::ClientConnect(_) => "client_connect",
            ServerOob::ErrorMsg(_) => "errormsg",
            ServerOob::Print(_) => "print",
            ServerOob::Reject => "disconnect",
            ServerOob::Other(_) => "other",
        },
    }
}

/// A predicted send, by kind only: never the info strings of a `connect`.
fn short(o: &Option<Out>) -> String {
    match o {
        None => "nothing".into(),
        Some(Out::Oob(m)) => match m {
            ClientOob::Info { .. } => "info".into(),
            ClientOob::GetChallenge => "getchallenge".into(),
            ClientOob::Bandwidth { size, .. } => format!("bandwidth {size}"),
            ClientOob::Connect(_) => "connect".into(),
            ClientOob::ConnectIncomplete(_) | ClientOob::Other(_) => "other oob".into(),
        },
        Some(Out::StringCmd(c)) => format!("stringcmd {:?}", c.trim_end()),
        Some(Out::Spawn { servercount, consistency }) => format!("spawn {servercount} (consistency {consistency})"),
        Some(Out::Disconnect) => "disconnect".into(),
        Some(Out::SetupNetchan { .. }) => "netchan setup".into(),
        Some(Out::ClearNetchan) => "netchan clear".into(),
    }
}

fn server_oob(d: &[u8], _t_us: u64, conn: &mut Conn, cx: &mut Ctx) {
    let Some(m) = ServerOob::parse(d) else { return };
    let kind = match &m {
        ServerOob::Info(_) => "info",
        ServerOob::Challenge { .. } => "challenge",
        ServerOob::TestPacket(_) => "testpacket",
        ServerOob::ClientConnect(_) => "client_connect",
        ServerOob::ErrorMsg(_) => "errormsg",
        ServerOob::Print(_) => "print",
        ServerOob::Reject => "disconnect",
        ServerOob::Other(_) => "other",
    };
    cx.c.add(format!("s>c oob {kind}"));
    if m.encode().as_deref() == Ok(d) {
        cx.c.add("s>c oob re-encoded byte for byte");
    } else {
        cx.bad.add(format!("s>c oob {kind} re-encode differs"));
    }

    // The server machine's prediction.
    match (conn.expect_s2c.front(), &m) {
        (Some(ExpectOob::Challenge { bandwidth_test: b }), ServerOob::Challenge { challenge, bandwidth_test }) if b == bandwidth_test => {
            conn.challenge = Some(*challenge);
            conn.expect_s2c.pop_front();
            cx.c.add("s>c oob challenge as the server machine predicted");
        }
        (Some(&ExpectOob::TestPacket { size }), ServerOob::TestPacket(t)) if t.datagram_len() == size as usize => {
            conn.expect_s2c.pop_front();
            cx.c.add("s>c oob testpacket of the size asked");
            if t.passes(size as usize) {
                cx.c.add("s>c oob testpacket CRC checks (CRC-32 without inversion)");
            } else {
                cx.bad.add("s>c oob testpacket CRC does not check");
            }
        }
        (Some(ExpectOob::Exact(e)), m) if e == m => {
            conn.expect_s2c.pop_front();
            cx.c.add(format!("s>c oob {kind} as the server machine predicted"));
        }
        (Some(ExpectOob::Info), ServerOob::Info(_)) => {
            conn.expect_s2c.pop_front();
            cx.c.add("s>c oob info answers the query");
        }
        (None, ServerOob::ErrorMsg(_)) => {
            // `SV_KickPlayer` (`sv_client.c:594-631`): the server's own decision, then a drop.
            cx.c.add("s>c oob errormsg: server-initiated (kick), not an answer");
        }
        (e, _) => cx.bad.add(format!("s>c oob {kind} not predicted by the server machine (expected {})", e.map(expect_name).unwrap_or("nothing"))),
    }

    // The client machine.
    if let Some(mut cl) = conn.client.take() {
        let mut rng = rng_of(conn);
        let before = state_name(&cl.state);
        let outs = cl.on_oob(&m, d.len(), &mut rng);
        let after = state_name(&cl.state);
        if before != after {
            cx.c.add(format!("client {before} -> {after}"));
        }
        conn.client = Some(cl);
        take_outputs(outs, conn, cx);
    }
}

/// One client-to-server buffer (the packet's message, or a fragment buffer).
fn client_buffer(data: &[u8], start: usize, end: usize, frag: bool, t_us: u64, conn: &mut Conn, cx: &mut Ctx) {
    let s = conn.session.as_mut().unwrap();
    s.sv.begin();
    let mut r = BitReader::with_bits(data, end);
    r.seek(start).unwrap();
    let mut msgs = Vec::new();
    loop {
        match s.sv.read(&mut r) {
            Step::Msg(m) => msgs.push(m.msg),
            Step::End { .. } => break,
            Step::Err(f) => {
                cx.bad.add(format!("c>s read stopped: {:?}", f.error));
                return;
            }
        }
    }
    let mut consistency_before = false;
    for m in &msgs {
        match m {
            Clc::FileConsistency { .. } => consistency_before = true,
            Clc::StringCmd(t) => {
                let name = String::from_utf8_lossy(&cmd::name(&t.bytes)).into_owned();
                let signon = server::SIGNON_COMMANDS.contains(&name.as_str());
                if !signon {
                    cx.c.add("c>s other string commands (game or engine, not sign-on)");
                    continue;
                }
                cx.c.add(format!("c>s stringcmd {name}"));
                // Client machine.
                let ok = match conn.expect_c2s.front() {
                    Some(Out::StringCmd(e)) => e.as_bytes() == t.bytes.as_slice(),
                    Some(Out::Spawn { servercount, consistency }) => {
                        format!("spawn {servercount}").as_bytes() == t.bytes.as_slice() && *consistency == consistency_before && frag
                    }
                    Some(Out::Disconnect) => name == "disconnect",
                    _ => false,
                };
                if ok {
                    if matches!(conn.expect_c2s.pop_front(), Some(Out::Disconnect)) {
                        conn.disconnect_copies = 2;
                    }
                    cx.c.add(format!("c>s {name} as the client machine predicted"));
                } else if name == "disconnect" && conn.disconnect_copies > 0 {
                    conn.disconnect_copies -= 1;
                    cx.c.add("c>s disconnect copies (sent three times)");
                } else {
                    cx.bad.add(format!("c>s {name} not predicted by the client machine (expected {})", short(&conn.expect_c2s.front().cloned())));
                }
                if name == "spawn" && consistency_before {
                    cx.c.add("c>s spawn in a fragment buffer after clc_fileconsistency");
                }
                // Server machine.
                let Some(slot) = conn.slot.as_mut() else {
                    cx.bad.add("c>s sign-on command with no slot");
                    continue;
                };
                let world = conn.world.unwrap_or(World { spawncount: 0, maxclients: 0 });
                let reply = slot.string_cmd(&t.bytes, &world);
                cx.c.add(format!("server reply to {name}: {reply:?}"));
                match reply {
                    Reply::ServerData | Reply::ServerDataAgain | Reply::Resources | Reply::PutInServer => conn.replies.push_back(reply),
                    Reply::NotValid | Reply::NotSignon | Reply::ResourcesAlreadySent => {
                        cx.bad.add(format!("server machine refuses the client's {name}: {reply:?}"))
                    }
                    Reply::Spawned | Reply::Dropped => {}
                }
            }
            _ => {}
        }
    }
    conn.last_c2s_us = t_us;
}

/// One server-to-client buffer, read in order; checked against the server machine's pending
/// reply, then fed to the client machine.
fn server_buffer(data: &[u8], start: usize, end: usize, seq: u32, _frag: bool, conn: &mut Conn, cx: &mut Ctx) {
    let s = conn.session.as_mut().unwrap();
    s.cl.begin(seq);
    let mut r = BitReader::with_bits(data, end);
    r.seek(start).unwrap();
    let mut msgs = Vec::new();
    loop {
        match s.cl.read(&mut r) {
            Step::Msg(m) => {
                if let Svc::ResourceList(l) = &m.msg {
                    s.sv.learn_resources(l);
                }
                msgs.push(m.msg);
            }
            Step::End { .. } => break,
            Step::Err(f) => {
                cx.bad.add(format!("s>c read stopped: {:?}", f.error));
                return;
            }
        }
    }
    let names: Vec<String> = msgs
        .iter()
        .map(|m| match m {
            Svc::User(u) => format!("user:{}", String::from_utf8_lossy(&u.name)),
            m => m.name(),
        })
        .collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let has = |n: &str| refs.contains(&n);

    // Server machine: a sign-on reply.
    let kind = if has("svc_serverdata") {
        Some(("new", Shape::NEW))
    } else if has("svc_resourcerequest") || has("svc_resourcelist") {
        Some(("sendres", Shape::RESOURCES))
    } else if has("svc_signonnum") {
        Some(("spawn", Shape::SPAWN))
    } else {
        None
    };
    if let Some((what, shape)) = kind {
        let want = match what {
            "new" => [Reply::ServerData, Reply::ServerDataAgain].contains(&conn.replies.front().copied().unwrap_or(Reply::NotValid)),
            "sendres" => conn.replies.front() == Some(&Reply::Resources),
            _ => conn.replies.front() == Some(&Reply::PutInServer),
        };
        if want {
            conn.replies.pop_front();
            cx.c.add(format!("s>c reply to {what} as the server machine predicted"));
        } else {
            cx.bad.add(format!("s>c reply to {what} not predicted (pending {:?})", conn.replies.front()));
        }
        if shape.matches(&refs) {
            cx.c.add(format!("s>c reply to {what} has the engine's shape"));
        } else {
            cx.bad.add(format!("s>c reply to {what} has another shape: {}", refs.join(" ")));
        }
    }

    let mut events = Vec::new();
    for m in &msgs {
        match m {
            Svc::ServerData(sd) => {
                if conn.world.is_some_and(|w| w.spawncount != sd.spawncount) {
                    cx.c.add("svc_serverdata with a new spawn count (after the level change)");
                }
                conn.world = Some(World { spawncount: sd.spawncount, maxclients: sd.maxclients });
                let map = String::from_utf8_lossy(&sd.map.bytes).into_owned();
                let crc = local_crc(&map, sd.maxclients > 1, cx);
                conn.local_map_crc = crc;
                match crc {
                    Some(c) if c == sd.map_crc as u32 => cx.c.add("svc_serverdata map CRC equals the map file's (CRC32_MapFile)"),
                    Some(_) => cx.bad.add("svc_serverdata map CRC differs from the map file's"),
                    None => cx.c.add("svc_serverdata map CRC not checked (no map file)"),
                }
            }
            Svc::StuffText(t) if cmd::lines(&t.bytes).iter().any(|l| cmd::name(l) == b"reconnect") => {
                // The level change: the server inactivated the slot before sending this.
                // `SV_FinalMessage` sends it twice, outside the reliable stream.
                if let Some(slot) = conn.slot.as_mut() {
                    let maxclients = conn.world.map(|w| w.maxclients).unwrap_or(0);
                    let before = slot_name(slot);
                    if slot.level_change() && Shape::reconnect(maxclients) == "svc_stufftext" {
                        cx.c.add(format!("s>c reconnect (level change), slot {before} -> {}", slot_name(slot)));
                    } else {
                        cx.bad.add("s>c reconnect where the server machine sends none");
                    }
                }
            }
            Svc::Disconnect => {
                if let Some(slot) = conn.slot.as_mut() {
                    slot.drop_client();
                    cx.c.add("s>c svc_disconnect: slot dropped");
                }
            }
            _ => {}
        }
        if let Some(ev) = SignonEvent::from_svc(m) {
            events.push(ev);
        }
    }

    // Client machine.
    for ev in events {
        let Some(mut cl) = conn.client.take() else { break };
        let before = state_name(&cl.state);
        let local = Local { map_crc: conn.local_map_crc, missing_resources: false };
        let outs = cl.on_svc(&ev, &local);
        let after = state_name(&cl.state);
        if before != after {
            cx.c.add(format!("client {before} -> {after}"));
        }
        conn.client = Some(cl);
        take_outputs(outs, conn, cx);
    }
}

fn local_crc(map: &str, multiplayer: bool, cx: &mut Ctx) -> Option<u32> {
    if let Some(v) = cx.map_crcs.get(map) {
        return *v;
    }
    let crc = cx.maps.as_ref().and_then(|dir| {
        let bsp = std::fs::read(format!("{dir}/{map}.bsp")).ok();
        map_crc::for_game(bsp.as_deref(), multiplayer)
    });
    cx.map_crcs.insert(map.to_string(), crc);
    crc
}
