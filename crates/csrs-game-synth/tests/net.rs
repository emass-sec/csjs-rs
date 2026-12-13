// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: one scripted client over the in-memory transport. The client side is S3's: its sign-on machine
//! (`csrs_signon::client`), a client netchan and the `svc` decoder. It asks for a challenge, connects, signs on
//! (`new`, `sendres`, `spawn`, `begin`) and sends moves; the server is `csrs_engine::net::NetServer` over the engine.

mod common;

use common::{engine, map, FnGame};
use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::{NoEncoder, Tables};
use csrs_engine::client::usercmd_to_bytes;
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_game::{ClientId, UserCmd};
use csrs_msg::client::ClientState;
use csrs_msg::{clc, Text};
use csrs_netchan::chan::{BlockSizes, Config as ChanConfig, Netchan, Sock, DEFAULT_SEQUENCE_WINDOW};
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::Scripted;
use csrs_signon::client::{Client, Config, Local, Out, SignonEvent};
use csrs_signon::oob::ServerOob;
use csrs_signon::server::Slot;

const DELTA_LST: &[u8] = include_bytes!("../../csrs-delta/tests/fixtures/synthetic-delta.lst");

struct Scripted_ {
    signon: Client,
    chan: Option<Netchan>,
    cl: ClientState,
    sent: Vec<String>,
    /// The `svc` names the client read, in order.
    seen: Vec<String>,
    moves_out: u32,
}

/// `SV_SpawnServer`'s `Delta_Init` (`sv_init.c:941`) unlinks the encoders the game registered at load, for good: the
/// first spawn leaves none active, a later spawn does not bring them back, and new tables link them again.
#[test]
fn a_map_spawn_unlinks_the_games_delta_encoders_as_c_does() {
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.set_delta(tables.clone(), Box::new(csrs_delta::ReGame::new(-1)));
    assert!(e.encoders_unlinked().is_empty(), "linked until a map spawns");
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    assert_eq!(e.encoders_unlinked(), ["Entity_Encode", "Custom_Encode", "Player_Encode"]);
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    assert_eq!(e.encoders_unlinked(), ["Entity_Encode", "Custom_Encode", "Player_Encode"], "still unlinked after another spawn");
    e.set_delta(tables, Box::new(NoEncoder));
    assert!(e.encoders_unlinked().is_empty());
}

#[test]
fn a_scripted_client_connects_signs_on_and_its_moves_run() {
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let mut net = NetServer::new(tables.clone(), 2);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 1, addr: [10, 0, 0, 7], port: 27005 };
    let mut clock = ManualClock(100.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut c = Scripted_ {
        signon: Client::new(Config {
            ident: "\\d\\5\\v\\0.21\\b\\0\\o\\linux\\a\\i386".into(),
            qport: 4321,
            userinfo: "\\name\\scripted".into(),
            test_bandwidth: false,
            require_challenge_echo: false,
        }),
        chan: None,
        cl: ClientState::new(),
        sent: Vec::new(),
        seen: Vec::new(),
        moves_out: 0,
    };
    let mut rng = Scripted::new(&[7, 7, 7, 7]);
    let mut outs = c.signon.start(&mut rng);
    let local = Local { map_crc: None, missing_resources: false };
    // The frame records (diagnostics, S4 6c): off by default, then on for this run.
    assert!(e.take_frame_records().is_empty());
    e.record_frames(true);
    let mut received: Vec<(u32, Vec<i32>)> = Vec::new();
    for _frame in 0..400 {
        // The client's outputs.
        let mut reliable: Vec<u8> = Vec::new();
        let mut rbits = BitWriter::new(1 << 14);
        for o in outs.drain(..) {
            match o {
                Out::Oob(m) => tr.inbox.push_back((peer, m.encode().expect("sendable"))),
                Out::SetupNetchan { cookie } => {
                    let cfg = ChanConfig { sock: Sock::Client, qport: 4321, use_lzss: true, use_cookie: cookie.is_some(), local: false, sequence_window: DEFAULT_SEQUENCE_WINDOW };
                    let mut ch = Netchan::setup(cfg, &mut Scripted::new(&[]));
                    if let Some(k) = cookie {
                        ch.set_cookie(k);
                    }
                    c.chan = Some(ch);
                }
                Out::StringCmd(s) => {
                    c.sent.push(s.trim().to_owned());
                    clc::write(&mut rbits, &tables, &clc::Clc::StringCmd(Text::new(s.as_bytes())));
                }
                Out::Spawn { servercount, .. } => {
                    let s = format!("spawn {servercount}");
                    c.sent.push(s.clone());
                    clc::write(&mut rbits, &tables, &clc::Clc::StringCmd(Text::new(s.as_bytes())));
                }
                Out::ClearNetchan | Out::Disconnect => {}
            }
        }
        let n = rbits.pos();
        if n > 0 {
            reliable = rbits.finish();
            reliable.truncate(n.div_ceil(8));
        }
        if let Some(ch) = c.chan.as_mut() {
            if !reliable.is_empty() {
                ch.message().write_bytes(&reliable);
            }
            // Once spawned, a move every frame in an unreliable-only packet (so the move is byte-aligned for the
            // checksum, as `CL_WritePacket` computes it over its own buffer).
            let spawned = matches!(net.slot(ClientId(0)), Some(Slot::Spawned));
            let sizes = BlockSizes { frag: 1400, split: 0, unreliable: 1400 };
            let d = if spawned && reliable.is_empty() && ch.reliable_length == 0 {
                c.moves_out += 1;
                let cmd = UserCmd { msec: 10, forwardmove: c.moves_out as f32, ..UserCmd::default() };
                let mut w = BitWriter::new(512);
                w.write_byte(i32::from(clc::MOVE));
                for b in [0u8, 0, 0, 1] {
                    w.write_byte(i32::from(b));
                }
                csrs_delta::codec::write_usercmd(&mut w, &tables, &mut NoEncoder, &[0u8; 52], &usercmd_to_bytes(&cmd)).unwrap();
                let nb = w.pos();
                let mut b = w.finish();
                b.truncate(nb.div_ceil(8));
                // `CL_WritePacket` (`cl_main.c:971-1001`): CRC over the whole bytes after the checksum byte
                // (`MSG_GetRealBytesWritten` is unpadded), keyed by the outgoing sequence before transmit.
                b[1] = clc::block_sequence_crc(&b[2..nb / 8], ch.outgoing_sequence as i32);
                ch.transmit(&b, b.len() * 8, sizes)
            } else {
                ch.transmit(&[], 0, sizes)
            };
            if let Some(d) = d {
                tr.inbox.push_back((peer, d));
            }
        }
        // One server frame.
        clock.advance(0.0100);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut g, &mut tr, f);
        }
        // The server's datagrams to the client.
        for (_, d) in std::mem::take(&mut tr.outbox) {
            if packet::classify(&d) == Class::OutOfBand {
                if let Some(m) = ServerOob::parse(&d) {
                    outs.extend(c.signon.on_oob(&m, d.len(), &mut rng));
                }
                continue;
            }
            let Some(ch) = c.chan.as_mut() else { continue };
            let Ok(a) = ch.process(&d) else { continue };
            let mut bufs = Vec::new();
            if let Some(m) = a.message {
                bufs.push((m.data, m.start_bit, m.end_bit));
            }
            while let Some(Ok(asm)) = ch.copy_normal_fragments() {
                let nb = asm.data.len() * 8;
                bufs.push((asm.data, 0, nb));
            }
            for (data, s, end) in bufs {
                c.cl.begin(ch.incoming_sequence);
                let mut r = BitReader::with_bits(&data, end);
                r.seek(s).unwrap();
                let (msgs, _, _) = c.cl.read_all(&mut r);
                for m in msgs {
                    c.seen.push(format!("{:?}", m.msg).split(['(', ' ', '{']).next().unwrap_or("").to_owned());
                    if let Some(ev) = SignonEvent::from_svc(&m.msg) {
                        outs.extend(c.signon.on_svc(&ev, &local));
                    }
                    if let (csrs_msg::svc::Svc::PacketEntities(pe), Some(f)) = (&m.msg, &c.cl.frames) {
                        if pe.applied {
                            let nums = f.frame_entities(f.frame()).iter().map(|s| i32::from_le_bytes(s[4..8].try_into().unwrap())).collect();
                            received.push((ch.incoming_sequence, nums));
                        }
                    }
                }
            }
        }
        if c.moves_out >= 20 {
            break;
        }
    }
    assert_eq!(c.sent.iter().map(String::as_str).take(4).collect::<Vec<_>>(), ["new", "sendres 1", "spawn 1", "begin"], "{:?}", c.sent);
    assert_eq!(net.slot(ClientId(0)), Some(&Slot::Spawned));
    let logged: Vec<&String> = g.log.iter().filter(|l| l.starts_with("cmd 0")).collect();
    // Every move sent ran once, in order, with the netchan's sequence as its seed.
    assert!(logged.len() >= 19, "{logged:?}");
    for (k, l) in logged.iter().enumerate() {
        assert!(l.contains(&format!("fwd {} ", k + 1)), "{k}: {l}");
    }
    assert_eq!(net.dropped_packets, 0);
    // The sign-on payloads in the C order (`SV_New_f`, `SV_SendResources`, `SV_PutClientInServer`), then the
    // movevars and userinfo the engine sends again once the client is in, then one snapshot per message.
    let seen: Vec<&str> = c.seen.iter().map(String::as_str).filter(|n| *n != "DeltaTable").collect();
    let signon = ["Print", "ServerData", "DeltaMoveVars", "StuffText", "ResourceRequest", "ResourceList", "VoiceInit", "SpawnBaseline", "SetView", "SignonNum", "DeltaMoveVars", "UpdateUserInfo"];
    assert_eq!(&seen[..signon.len()], signon, "{seen:?}");
    assert!(c.seen.iter().filter(|n| *n == "DeltaTable").count() > 50);
    let snaps: Vec<&str> = seen[signon.len()..].iter().copied().filter(|n| *n != "Choke").collect();
    assert!(snaps.len() >= 12, "{snaps:?}");
    for k in snaps.chunks(3) {
        assert_eq!(k, ["Time", "ClientData", "PacketEntities"], "{snaps:?}");
    }
    // Every frame the client applied was recorded by the server under the packet's own sequence, with the same
    // entities; nothing on the wire changed for recording them (the asserts above ran with it on).
    let records = e.take_frame_records();
    assert!(!received.is_empty() && records.len() >= received.len(), "{} records, {} frames", records.len(), received.len());
    assert!(records.windows(2).all(|w| w[0].sequence < w[1].sequence) && records.iter().all(|r| r.client == 0));
    for (seq, nums) in &received {
        let r = records.iter().find(|r| r.sequence == *seq).unwrap_or_else(|| panic!("no record for frame {seq}"));
        let rn: Vec<i32> = r.entities.iter().map(|s| i32::from_le_bytes(s[4..8].try_into().unwrap())).collect();
        assert_eq!(&rn, nums, "frame {seq}");
    }
    e.record_frames(false);
    assert!(e.take_frame_records().is_empty());
    // The prediction measurement's positive control: the player up by exactly dz; a free slot is refused.
    let z = |e: &csrs_engine::Engine<_>| csrs_game::EntityStore::get(e.store(), 1).map(|r| csrs_game::Record::origin(r)[2]).unwrap();
    let before = z(&e);
    assert!(e.nudge_entity(1, 10.0));
    assert_eq!(z(&e), before + 10.0);
    assert!(!e.nudge_entity(e.settings().max_edicts - 1, 10.0));
}

/// S4 task 6c (M2): the handshake answers C gives that the server did not: `info` (`SV_Info`, `sv_client.c:926-974`)
/// and the bandwidth test (`SV_GenerateTestPacket`, `sv_init.c:855-915`; `SV_TestBandWidth`, `sv_client.c:861-905`).
#[test]
fn the_handshake_answers_info_and_runs_the_bandwidth_test_as_c_does() {
    use csrs_engine::MemResources;
    use csrs_signon::oob::ClientOob;
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let peer = Peer { id: 1, addr: [10, 0, 0, 7], port: 27005 };
    let run = |wad_len: Option<usize>, asks: &[ClientOob]| {
        let mut e = engine(4);
        let mut g = FnGame::new();
        if let Some(n) = wad_len {
            let wad: Vec<u8> = (0..n).map(|i| (i * 7 % 251) as u8).collect();
            e.set_resources(Box::new(MemResources { files: [("gfx.wad".to_owned(), wad)].into() }));
        }
        e.set_delta(tables.clone(), Box::new(NoEncoder));
        e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
        let mut net = NetServer::new(tables.clone(), 4);
        let mut tr = MemoryTransport::default();
        let mut clock = ManualClock(100.0);
        let mut timer = HostTimer::new(clock.now(), 100.0);
        let mut replies = Vec::new();
        for a in asks {
            let a = match a {
                // The challenge the server just gave, echoed.
                ClientOob::Bandwidth { protocol, size, challenge: Some(0) } => {
                    let c = replies.iter().rev().find_map(|r: &(ServerOob, usize)| match r.0 {
                        ServerOob::Challenge { challenge, .. } => Some(challenge),
                        _ => None,
                    });
                    ClientOob::Bandwidth { protocol: *protocol, size: *size, challenge: c }
                }
                other => other.clone(),
            };
            tr.inbox.push_back((peer, a.encode().expect("sendable")));
            for _ in 0..3 {
                clock.advance(0.0100);
                if let Some(f) = timer.poll(clock.now()) {
                    net.frame(&mut e, &mut g, &mut tr, f);
                }
            }
            for (_, d) in std::mem::take(&mut tr.outbox) {
                replies.push((ServerOob::parse(&d).expect("an out-of-band reply"), d.len()));
            }
        }
        replies
    };

    // `info 49`: the short server description, `host` last; another protocol gets the version error.
    let r = run(None, &[ClientOob::Info { protocol: 49 }, ClientOob::Info { protocol: 48 }]);
    let ServerOob::Info(s) = &r[0].0 else { panic!("{r:?}") };
    assert!(s.starts_with("\\p\\49\\map\\synth\\dm\\1\\team\\0\\coop\\0\\numcl\\0\\maxcl\\4\\gamedir\\"), "{s}");
    // An empty `hostname` adds no `host` key (`Info_SetValueForStarKey` only clears, `infostring.c:435-436`).
    assert!(s.ends_with("\\gamedir\\cstrike\\password\\0"), "{s}");
    assert_eq!(r[1].0, ServerOob::Info(": wrong version\n".into()));

    // Without `gfx.wad` (or a short one) there is no test data: the challenge asks for no test.
    for wad in [None, Some(63_999)] {
        let r = run(wad, &[ClientOob::GetChallenge]);
        assert!(matches!(r[0].0, ServerOob::Challenge { bandwidth_test: false, .. }), "{wad:?}: {r:?}");
    }

    // With it, the challenge asks for the test, and `bandwidth` gets a datagram of the size asked whose CRC
    // checks; a size the test refuses (at most 508, or over 1400) gets a challenge without a test.
    let asks = [
        ClientOob::GetChallenge,
        ClientOob::Bandwidth { protocol: 49, size: 1400, challenge: Some(0) },
        ClientOob::Bandwidth { protocol: 49, size: 1200, challenge: Some(0) },
        ClientOob::Bandwidth { protocol: 49, size: 508, challenge: Some(0) },
        ClientOob::Bandwidth { protocol: 49, size: 1401, challenge: Some(0) },
    ];
    let r = run(Some(64_000), &asks);
    assert!(matches!(r[0].0, ServerOob::Challenge { bandwidth_test: true, .. }), "{r:?}");
    for (k, size) in [(1, 1400), (2, 1200)] {
        let ServerOob::TestPacket(t) = &r[k].0 else { panic!("{k}: {r:?}") };
        assert_eq!(r[k].1, size, "the datagram has the size asked");
        assert!(t.passes(size), "{k}: the client's check passes");
    }
    for k in [3, 4] {
        assert!(matches!(r[k].0, ServerOob::Challenge { bandwidth_test: false, .. }), "{k}: {r:?}");
    }
}
