// SPDX-License-Identifier: GPL-3.0-or-later
//! What the fuzz targets share: the repository's synthetic `delta.lst` fixture, synthetic message
//! buffers (the seeds), the datagram framing of multi-datagram inputs, and the re-encode checks.
//! Nothing here comes from a capture or from game files.

use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::codec::{self, DeltaType};
use csrs_delta::snapshot::{self, ServerCtx};
use csrs_delta::{layout, NoEncoder, State, StructId, Tables};
use csrs_msg::clc::{self, Clc, ClcResource, Reply};
use csrs_msg::client::ClientState;
use csrs_msg::server::ServerState;
use csrs_msg::svc::{self, Check, Resource, ResourceList, ServerData, Svc};
use csrs_msg::{Step, Text};
use csrs_netchan::chan::{BlockSizes, Config, Netchan, Sock, DEFAULT_SEQUENCE_WINDOW};
use csrs_netchan::random::Scripted;

/// The fixture `delta.lst` written for this repository (csrs-delta's tests).
pub const SYNTHETIC_DELTA_LST: &[u8] = include_bytes!("../../../crates/csrs-delta/tests/fixtures/synthetic-delta.lst");
pub const COOKIE: u64 = 0x1234_5678_9abc_def0;

pub fn tables() -> Tables {
    Tables::from_delta_lst(SYNTHETIC_DELTA_LST).unwrap()
}

/// Splits a fuzz input into datagrams: a little-endian 16-bit length, then that many bytes.
pub fn datagrams(input: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = input;
    while rest.len() >= 2 {
        let n = u16::from_le_bytes([rest[0], rest[1]]) as usize;
        rest = &rest[2..];
        let n = n.min(rest.len());
        out.push(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

/// The inverse of [`datagrams`], for seeds.
pub fn frame(datagrams: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for d in datagrams {
        out.extend((d.len() as u16).to_le_bytes());
        out.extend(d);
    }
    out
}

/// The bits `a..b` of `data`, from bit 0, pad bits cleared.
pub fn bits(data: &[u8], a: usize, b: usize) -> Vec<u8> {
    let mut r = BitReader::with_bits(data, b);
    r.seek(a).unwrap();
    let v = r.read_bits(b - a).unwrap();
    let mut w = BitWriter::new(v.len() + 8);
    w.write_bits(&v, b - a);
    masked(&w.finish(), b - a)
}

pub fn masked(b: &[u8], n: usize) -> Vec<u8> {
    let mut v = b[..n.div_ceil(8)].to_vec();
    if !n.is_multiple_of(8) {
        *v.last_mut().unwrap() &= (1u8 << (n % 8)) - 1;
    }
    v
}

/// Reads every server message of `data[start..end]` in order, and requires each to re-encode to
/// exactly its own bits with the context in force when it was read. Returns the messages.
pub fn read_svc_checked(st: &mut ClientState, data: &[u8], start: usize, end: usize) -> Vec<Svc> {
    let mut r = BitReader::with_bits(data, end);
    r.seek(start).unwrap();
    let mut out = Vec::new();
    let mut at = start;
    loop {
        match st.read(&mut r) {
            Step::Msg(m) => {
                assert_eq!(m.start, at, "messages tile the buffer");
                let mut w = BitWriter::new((m.end - m.start) / 8 + 1024);
                svc::write(&mut w, &st.tables.tables, &m.msg);
                let n = w.pos();
                assert_eq!(n, m.end - m.start, "{} re-encodes to its length", m.msg.name());
                assert_eq!(masked(&w.finish(), n), bits(data, m.start, m.end), "{} re-encodes to its bits", m.msg.name());
                at = m.end;
                out.push(m.msg);
            }
            Step::End { .. } | Step::Err(_) => return out,
        }
    }
}

/// The same for client messages.
pub fn read_clc_checked(sv: &mut ServerState, data: &[u8], start: usize, end: usize) -> Vec<Clc> {
    sv.begin();
    let mut r = BitReader::with_bits(data, end);
    r.seek(start).unwrap();
    let mut out = Vec::new();
    let mut at = start;
    loop {
        match sv.read(&mut r) {
            Step::Msg(m) => {
                assert_eq!(m.start, at, "messages tile the buffer");
                let mut w = BitWriter::new((m.end - m.start) / 8 + 1024);
                clc::write(&mut w, &sv.tables, &m.msg);
                let n = w.pos();
                assert_eq!(n, m.end - m.start, "{} re-encodes to its length", m.msg.name());
                assert_eq!(masked(&w.finish(), n), bits(data, m.start, m.end), "{} re-encodes to its bits", m.msg.name());
                at = m.end;
                out.push(m.msg);
            }
            Step::End { .. } | Step::Err(_) => return out,
        }
    }
}

fn put(w: &mut BitWriter, m: &Svc) {
    svc::write(w, &Tables::default(), m);
}

pub fn serverdata(maxclients: u8) -> ServerData {
    ServerData {
        protocol: 49,
        spawncount: 3,
        map_crc: -12345,
        playernum: 0,
        maxclients,
        max_edicts: 2048,
        max_models: 4096,
        map: Text::new(b"test"),
        title: Text::new(b"A test"),
        background: false,
        gamefolder: Text::new(b"cstrike"),
        features: 0x24,
        hulls: [0xF0, 0xF0, 0xDC, 0x10, 0x10, 0x24, 0xF0, 0xF0, 0xEE, 0x10, 0x10, 0x12, 0xE0, 0xE0, 0xDC, 0x20, 0x20, 0x24, 0xF0, 0xF0, 0xEE, 0x10, 0x10, 0x12],
    }
}

fn ent(number: i32, f: impl FnOnce(&mut State)) -> Vec<u8> {
    let mut s = State::zeroed(StructId::EntityState);
    s.set_i32("entityType", codec::ENTITY_NORMAL).set_i32("number", number);
    f(&mut s);
    s.bytes
}

pub fn resources() -> ResourceList {
    ResourceList {
        resources: vec![
            Resource { kind: 2, name: Text::new(b"models/a.mdl"), index: 1, download_size: 100, flags: 0, md5: None, reserved: None },
            Resource { kind: 1, name: Text::new(b"sound/b.wav"), index: 2, download_size: 50, flags: 0, md5: None, reserved: Some([1; 32]) },
        ],
        consistency: Some(vec![Check::Absolute(0), Check::Delta(1)]),
    }
}

/// A synthetic sign-on, as the server sends it in answer to `new`, `sendres` and `spawn`, in one
/// buffer: serverdata, delta tables, movevars, user-message registrations, a light style, the
/// resource list, baselines and `svc_signonnum 1`. Returns the bytes and the bit length.
pub fn signon() -> (Vec<u8>, usize) {
    let t = tables();
    let mut enc = NoEncoder;
    let mut w = BitWriter::new(1 << 16);
    put(&mut w, &Svc::Print(Text::new(b"build\n")));
    put(&mut w, &Svc::ServerData(serverdata(4)));
    t.write_description(&mut w);
    let zero_mv = vec![0; layout(StructId::MoveVars).size];
    let mut mv = State::zeroed(StructId::MoveVars);
    mv.set_f32("gravity", 800.0).set_f32("maxspeed", 320.0).set_str("skyName", b"desert");
    codec::write_movevars(&mut w, &t, &mut enc, &zero_mv, &mv.bytes).unwrap();
    for (id, size, name) in [(64u8, 1u16, &b"Health"[..]), (65, 65535, b"SayText"), (66, 6, b"ScreenShake")] {
        put(&mut w, &Svc::RegisterUserMessage { id, size, name: Text::new(name) });
    }
    put(&mut w, &Svc::LightStyle { style: 0, pattern: Text::new(b"m"), time: 0.0 });
    put(&mut w, &Svc::StuffText(Text::new(b"fullserverinfo \"\\a\\b\"\n")));
    put(&mut w, &Svc::ResourceRequest { spawncount: 3, start: 0 });
    put(&mut w, &Svc::ResourceList(resources()));
    put(&mut w, &Svc::VoiceInit { codec: Text::new(b"voice_speex"), quality: 5 });
    snapshot::write_spawnbaseline(&mut w, &t, &mut enc, &[(DeltaType::Player, base(2)), (DeltaType::Entity, base(5))], &[], 2048).unwrap();
    put(&mut w, &Svc::SetView(1));
    put(&mut w, &Svc::SignonNum(1));
    let n = w.pos();
    (w.finish(), n)
}

fn base(n: i32) -> Vec<u8> {
    match n {
        2 => ent(2, |s| {
            s.set_f32("origin[2]", 36.0);
        }),
        5 => ent(5, |s| {
            s.set_f32("origin[0]", 100.0).set_i32("modelindex", 3);
        }),
        _ => vec![0; layout(StructId::EntityState).size],
    }
}

/// A synthetic frame for a client that has read [`signon`]: time, clientdata, packet entities,
/// a sound, a temp entity, user messages and a `reconnect`.
pub fn frame_msgs() -> (Vec<u8>, usize) {
    let t = tables();
    let mut enc = NoEncoder;
    let mut w = BitWriter::new(1 << 16);
    put(&mut w, &Svc::Time(12.5));
    let zcd = vec![0; layout(StructId::ClientData).size];
    let mut cd = State::zeroed(StructId::ClientData);
    cd.set_f32("health", 100.0).set_f32("maxspeed", 250.0);
    snapshot::write_clientdata(&mut w, &t, &mut enc, None, &zcd, &cd.bytes, None, 12.5).unwrap();
    let (removed, cls) = (|_| false, |_| Vec::new());
    let cx = ServerCtx {
        maxclients: 4,
        max_edicts: 2048,
        timebase: 12.5,
        baseline: &base,
        instanced: &[],
        instanced_on: false,
        last_valid_baseline: 0,
        classname: &cls,
        removed_from_server: &removed,
    };
    let e5b = ent(5, |s| {
        s.set_f32("origin[0]", 108.0).set_i32("modelindex", 3);
    });
    snapshot::emit_packet_entities(&mut w, &t, &mut enc, None, &[base(2), e5b], &cx).unwrap();
    put(
        &mut w,
        &Svc::Sound(svc::Sound { flags: svc::SND_VOLUME | svc::SND_PITCH, sound: 17, channel: 2, volume: Some(200), attenuation: None, pitch: Some(90), entity: 2, origin: [8, -16, 24], restore: None }),
    );
    put(&mut w, &Svc::TempEntity(vec![0, 1, 2, 3, 4, 5, 6]));
    w.write_byte(64);
    w.write_byte(99);
    w.write_byte(65);
    w.write_word(3);
    w.write_bytes(b"hi\0");
    w.write_byte(66);
    w.write_bytes(&[1, 2, 3, 4, 5, 6]);
    put(&mut w, &Svc::StuffText(Text::new(b"reconnect\n")));
    let n = w.pos();
    (w.finish(), n)
}

/// A client state after the synthetic sign-on.
pub fn signed_on_client() -> ClientState {
    let (d, n) = signon();
    let mut st = ClientState::new();
    st.begin(0);
    read_svc_checked(&mut st, &d, 0, n);
    st
}

/// A server state with the synthetic tables and resource list.
pub fn server_state() -> ServerState {
    let mut sv = ServerState::new(tables());
    sv.learn_resources(&resources());
    sv
}

/// Synthetic client messages: every `clc` kind.
pub fn clc_msgs() -> (Vec<u8>, usize) {
    let t = tables();
    let z = vec![0; layout(StructId::UserCmd).size];
    let mut c1 = State::zeroed(StructId::UserCmd);
    c1.set_u8("msec", 10).set_f32("forwardmove", 250.0);
    let mut c2 = c1.clone();
    c2.set_u8("msec", 11).set_f32("viewangles[1]", 90.0);
    let mut w = BitWriter::new(4096);
    let put = |w: &mut BitWriter, m: &Clc| clc::write(w, &t, m);
    put(&mut w, &Clc::Nop);
    put(&mut w, &Clc::StringCmd(Text::new(b"spawn 3")));
    put(&mut w, &Clc::Delta(7));
    put(&mut w, &Clc::FileConsistency { replies: vec![Reply::Hash { index: 0, value: 0xDEAD_BEEF }, Reply::Bounds { index: 1, bounds: [4; 24] }], unplaced: None });
    put(&mut w, &Clc::VoiceData { loopback: 1, frames: 2, size: 3, data: Some(vec![1, 2, 3]) });
    put(&mut w, &Clc::CvarValue(Text::new(b"25000")));
    put(&mut w, &Clc::CvarValue2 { request_id: 4, name: Text::new(b"rate"), value: Text::new(b"25000") });
    put(
        &mut w,
        &Clc::ResourceList { count: 1, resources: vec![ClcResource { name: Text::new(b"tempdecal.wad"), kind: 3, index: 0, download_size: 10, flags: svc::RES_CUSTOM, md5: Some([5; 16]) }], stopped: false },
    );
    w.write_byte(clc::MOVE as i32);
    for b in [0u8, 1, 1, 1] {
        w.write_byte(b as i32);
    }
    codec::write_usercmd(&mut w, &t, &mut NoEncoder, &z, &c1.bytes).unwrap();
    codec::write_usercmd(&mut w, &t, &mut NoEncoder, &c1.bytes, &c2.bytes).unwrap();
    let n = w.pos();
    (w.finish(), n)
}

pub fn chan(sock: Sock, cookie: bool) -> Netchan {
    let cfg = Config { sock, qport: 777, use_lzss: true, use_cookie: cookie, local: false, sequence_window: DEFAULT_SEQUENCE_WINDOW };
    let mut c = Netchan::setup(cfg, &mut Scripted::new(&[1000]));
    if cookie {
        c.set_cookie(COOKIE);
    }
    c
}

/// Server-to-client datagrams carrying `reliable` as fragments (LZSS-compressed when that is
/// shorter) and `unreliable` in every packet, with the client's acknowledgements played back so
/// every fragment goes out. Synthetic, made by csrs-netchan's own sender.
pub fn server_datagrams(reliable: &[u8], unreliable: &[u8], cookie: bool, frag: usize) -> Vec<Vec<u8>> {
    let sizes = BlockSizes { frag, split: 0, unreliable: 1400 };
    let mut sv = chan(Sock::Server, cookie);
    let mut cl = chan(Sock::Client, cookie);
    let mut m = BitWriter::new(reliable.len() + 16);
    m.write_bytes(reliable);
    sv.create_fragments(&m, frag);
    let mut out = Vec::new();
    for _ in 0..40 {
        let Some(d) = sv.transmit(unreliable, unreliable.len() * 8, sizes) else { break };
        let _ = cl.process(&d);
        while cl.copy_normal_fragments().is_some() {}
        out.push(d);
        if let Some(ack) = cl.transmit(&[], 0, sizes) {
            let _ = sv.process(&ack);
        }
        if out.len() > 3 && !sv_busy(&sv) {
            break;
        }
    }
    out
}

fn sv_busy(c: &Netchan) -> bool {
    c.incoming_ready(0) || c.incoming_ready(1)
}

pub mod signon {
    //! Both sign-on machines wired together as in `csrs-signon`'s synthetic test: the server
    //! policy answers client datagrams, the slot answers string commands, and each reply comes
    //! back to the client as the sign-on events its messages carry.
    use csrs_netchan::random::EngineRandom;
    use csrs_signon::client::{Client, Config, Local, Out, Resend, SignonEvent, State};
    use csrs_signon::cmd;
    use csrs_signon::oob::{test_crc, ClientOob, ServerOob, TestPacket};
    use csrs_signon::server::{self, OobAnswer, Placement, Policy, Reply, Slot, World, SIGNON_COMMANDS};
    use std::collections::VecDeque;

    pub const CHALLENGE: i32 = -42;
    pub const MAP_CRC: u32 = 0xdead_beef;

    pub struct P;
    impl Policy for P {
        fn challenge_valid(&self, c: i32) -> bool {
            c == CHALLENGE
        }
        fn placement(&self) -> Placement {
            Placement::New
        }
    }

    pub fn config() -> Config {
        Config {
            ident: "\\d\\0\\v\\0.21\\uuid\\0123456789abcdef0123456789abcdef".into(),
            qport: 777,
            userinfo: "\\name\\player".into(),
            test_bandwidth: true,
            require_challenge_echo: false,
        }
    }

    pub fn test_packet(size: usize) -> ServerOob {
        let payload: Vec<u8> = (0..size.saturating_sub(19)).map(|i| (i * 7) as u8).collect();
        ServerOob::TestPacket(TestPacket { crc: test_crc(&payload), payload })
    }

    pub struct Pair {
        pub cl: Client,
        pub slot: Slot,
        pub world: World,
        pub local: Local,
        pub rng: EngineRandom,
        /// Client output not yet delivered.
        pub queue: VecDeque<Out>,
        /// Server datagrams not yet delivered.
        pub to_client: VecDeque<ServerOob>,
    }

    impl Pair {
        pub fn new(seed: i32) -> Pair {
            Pair {
                cl: Client::new(config()),
                slot: Slot::Free,
                world: World { spawncount: 3, maxclients: 8 },
                local: Local { map_crc: Some(MAP_CRC), missing_resources: false },
                rng: EngineRandom::seeded(seed),
                queue: VecDeque::new(),
                to_client: VecDeque::new(),
            }
        }

        /// Checks what the client sends: never a defective message.
        pub fn push(&mut self, out: Vec<Out>) {
            for o in out {
                match &o {
                    Out::Oob(m) => assert_eq!(ClientOob::parse(&m.encode().expect("the client sends only sendable datagrams")).as_ref(), Some(m), "client datagram re-parses"),
                    Out::StringCmd(c) => {
                        let t = cmd::tokenize(c.as_bytes());
                        assert!(t.first().is_some_and(|n| SIGNON_COMMANDS.iter().any(|s| s.as_bytes() == n.as_slice())), "a sign-on command");
                    }
                    Out::SetupNetchan { .. } => assert!(matches!(self.cl.state, State::Connected(s) if s.signon == 0), "netchan set up on connect"),
                    Out::Spawn { .. } | Out::ClearNetchan | Out::Disconnect => {}
                }
                self.queue.push_back(o);
            }
            assert!(self.queue.len() < 1000, "client output bounded");
        }

        pub fn check(&self) {
            if let State::Active(s) = self.cl.state {
                assert!(s.signon >= csrs_signon::client::SIGNONS, "active only after the sign-on");
            }
        }

        fn events(&self, r: Reply) -> Vec<SignonEvent> {
            match r {
                Reply::ServerData | Reply::ServerDataAgain => vec![SignonEvent::ServerData {
                    protocol: 49,
                    spawncount: self.world.spawncount,
                    map_crc: MAP_CRC,
                    playernum: 0,
                    maxclients: self.world.maxclients,
                }],
                Reply::Resources => vec![SignonEvent::ResourceList { consistency: true }],
                Reply::PutInServer => vec![SignonEvent::SignonNum(1)],
                Reply::Spawned => vec![SignonEvent::Frame],
                Reply::Dropped => vec![SignonEvent::Disconnect],
                Reply::NotValid | Reply::ResourcesAlreadySent | Reply::NotSignon => vec![],
            }
        }

        pub fn svc(&mut self, e: &SignonEvent) {
            let out = self.cl.on_svc(e, &self.local);
            self.push(out);
        }

        fn command(&mut self, text: &[u8]) {
            let before = self.slot.clone();
            let r = self.slot.string_cmd(text, &self.world);
            if self.slot == Slot::Spawned {
                assert!(matches!(before, Slot::Spawning | Slot::Spawned), "spawned only from spawning");
            }
            for e in self.events(r) {
                self.svc(&e);
            }
        }

        /// Delivers the next client output to the server, and the server's answer back.
        pub fn deliver(&mut self) -> bool {
            let Some(o) = self.queue.pop_front() else { return false };
            match o {
                Out::Oob(m) => match server::on_oob(&m, CHALLENGE, true, &P) {
                    OobAnswer::Send(v) => self.to_client.extend(v),
                    OobAnswer::TestPacket { size } => self.to_client.push_back(test_packet(size as usize)),
                    OobAnswer::Accept(a) => {
                        self.slot = Slot::Connected(Default::default());
                        self.to_client.push_back(a.reply);
                    }
                    OobAnswer::Info | OobAnswer::None => {}
                },
                Out::StringCmd(c) => self.command(c.as_bytes()),
                Out::Spawn { servercount, .. } => self.command(format!("spawn {servercount}").as_bytes()),
                Out::Disconnect => self.command(b"disconnect"),
                Out::SetupNetchan { .. } | Out::ClearNetchan => {}
            }
            true
        }

        /// Delivers the next server datagram to the client.
        pub fn deliver_oob(&mut self) -> bool {
            let Some(m) = self.to_client.pop_front() else { return false };
            let len = m.encode().expect("the server sends only sendable datagrams").len();
            self.oob(&m, len);
            true
        }

        /// A server datagram of `len` bytes reaches the client.
        pub fn oob(&mut self, m: &ServerOob, len: usize) {
            let out = self.cl.on_oob(m, len, &mut self.rng);
            self.push(out);
        }

        pub fn tick(&mut self) {
            if self.cl.resend_delay() != Resend::Never {
                let out = self.cl.resend(&mut self.rng);
                self.push(out);
            }
        }

        /// The server changes level: the slot goes back to connected, the client gets `reconnect`.
        pub fn level_change(&mut self) {
            self.world.spawncount += 1;
            if self.slot.level_change() {
                self.svc(&SignonEvent::StuffText(b"reconnect\n".to_vec()));
            }
        }

        /// Runs the honest exchange until nothing moves: delivers everything, fires due resends.
        pub fn settle(&mut self) {
            for _ in 0..200 {
                if self.deliver() || self.deliver_oob() {
                    continue;
                }
                if self.cl.resend_delay() == Resend::Now {
                    self.tick();
                    continue;
                }
                break;
            }
        }

        /// From any state: drop everything in flight, disconnect, connect again honestly. The
        /// machines must always get back to a signed-on client in a spawned slot.
        pub fn recover(&mut self) {
            self.queue.clear();
            self.to_client.clear();
            self.cl.disconnect();
            self.slot.drop_client();
            self.slot.free();
            self.local = Local { map_crc: Some(MAP_CRC), missing_resources: false };
            let out = self.cl.start(&mut self.rng);
            self.push(out);
            self.settle();
            assert!(matches!(self.cl.state, State::Active(_)), "recovers to active: {:?}", self.cl.state);
            assert_eq!(self.slot, Slot::Spawned, "recovers to spawned");
        }
    }
}
