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
use csrs_engine::Engine;
use csrs_game::{ClientId, NativeStore, UserCmd};
use csrs_msg::client::ClientState;
use csrs_msg::svc::Svc;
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

/// What a driven session leaves: the client, the server's transport, each applied frame's entity numbers under
/// its packet sequence, and every message the client decoded, with the sequence of the packet that carried it.
struct Session {
    c: Scripted_,
    net: NetServer,
    received: Vec<(u32, Vec<i32>)>,
    msgs: Vec<(u32, Svc)>,
}

/// One scripted client connects over the in-memory transport, signs on, and sends a move each frame once spawned
/// (`after_spawn` runs first, with the number of moves so far) until it has sent `moves`; the server runs a 10 ms
/// frame per client frame.
fn drive(e: &mut Engine<NativeStore>, g: &mut FnGame, tables: &Tables, userinfo: &str, moves: u32, mut after_spawn: impl FnMut(&mut FnGame, u32)) -> Session {
    let mut net = NetServer::new(tables.clone(), 2);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 1, addr: [10, 0, 0, 7], port: 27005 };
    let mut clock = ManualClock(100.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut c = Scripted_ {
        signon: Client::new(Config {
            ident: "\\d\\5\\v\\0.21\\b\\0\\o\\linux\\a\\i386".into(),
            qport: 4321,
            userinfo: userinfo.into(),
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
    let mut received: Vec<(u32, Vec<i32>)> = Vec::new();
    let mut decoded: Vec<(u32, Svc)> = Vec::new();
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
                    clc::write(&mut rbits, tables, &clc::Clc::StringCmd(Text::new(s.as_bytes())));
                }
                Out::Spawn { servercount, .. } => {
                    let s = format!("spawn {servercount}");
                    c.sent.push(s.clone());
                    clc::write(&mut rbits, tables, &clc::Clc::StringCmd(Text::new(s.as_bytes())));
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
            // The scripted client's slot: the first, unless a fake client took it before the session.
            let spawned = (0..3).any(|i| matches!(net.slot(ClientId(i)), Some(Slot::Spawned)));
            if spawned {
                after_spawn(g, c.moves_out);
            }
            let sizes = BlockSizes { frag: 1400, split: 0, unreliable: 1400 };
            let d = if spawned && reliable.is_empty() && ch.reliable_length == 0 {
                c.moves_out += 1;
                let cmd = UserCmd { msec: 10, forwardmove: c.moves_out as f32, ..UserCmd::default() };
                let mut w = BitWriter::new(512);
                w.write_byte(i32::from(clc::MOVE));
                for b in [0u8, 0, 0, 1] {
                    w.write_byte(i32::from(b));
                }
                csrs_delta::codec::write_usercmd(&mut w, tables, &mut NoEncoder, &[0u8; 52], &usercmd_to_bytes(&cmd)).unwrap();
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
            net.frame(e, g, &mut tr, f);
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
                    decoded.push((ch.incoming_sequence, m.msg.clone()));
                    if let (csrs_msg::svc::Svc::PacketEntities(pe), Some(f)) = (&m.msg, &c.cl.frames) {
                        if pe.applied {
                            let nums = f.frame_entities(f.frame()).iter().map(|s| i32::from_le_bytes(s[4..8].try_into().unwrap())).collect();
                            received.push((ch.incoming_sequence, nums));
                        }
                    }
                }
            }
        }
        if c.moves_out >= moves {
            break;
        }
    }
    Session { c, net, received, msgs: decoded }
}

#[test]
fn a_scripted_client_connects_signs_on_and_its_moves_run() {
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    // The frame records (diagnostics, S4 6c): off by default, then on for this run.
    assert!(e.take_frame_records().is_empty());
    e.record_frames(true);
    let Session { c, net, received, .. } = drive(&mut e, &mut g, &tables, "\\name\\scripted", 20, |_, _| {});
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

/// The decoded event arguments: the fields a delta sent, applied to zeros (`CL_ParseEvent` reads against null args).
fn event_args(t: &Tables, sent: &[csrs_delta::Sent]) -> Vec<u8> {
    let mut w = BitWriter::new(1024);
    csrs_delta::codec::write_sent(&mut w, &t[csrs_delta::TableId::Event], sent);
    let n = w.pos();
    let b = w.finish();
    let mut r = BitReader::with_bits(&b, n);
    let mut to = Vec::new();
    csrs_delta::codec::read_event(&mut r, t, &[0; 72], &mut to).unwrap();
    to
}
fn arg_i(a: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(a[o..o + 4].try_into().unwrap())
}
fn arg_f(a: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(a[o..o + 4].try_into().unwrap())
}

/// S4 6c part 5: `pfnPlaybackEvent` and `svc_roomtype` reach a real client as C sends them (`SV_PlaybackEventFull`,
/// `sv_game.c:3999-4198`; `SV_PlaybackReliableEvent`, `:1157-1180`; `SV_EmitEvents`, `sv_frame.c:365-477`;
/// `pfnMessageBegin`, `:2523-2541`). Decoded by the client's own parser.
#[test]
fn events_and_engine_messages_reach_the_client_as_c_sends_them() {
    events_session(false);
    events_session(true);
}

/// One session of the test above. The player's own event without `FEV_GLOBAL` goes through the fat PAS around its
/// eyes, the same set and view test as a `MSG_PAS_R` message (`SV_Multicast`, `sv_game.c:384-391`, `:441`): both
/// reach the client or neither does. The test map has one empty leaf: the player spawns outside it (cluster -1,
/// which `CHECKVISBIT` never passes), so neither does; moved `inside`, both do.
fn events_session(inside: bool) {
    use csrs_engine::event::fev;
    use csrs_game::{Context, Dest, EventParams, MsgArg, Query, UserMsgId};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let idx: Rc<RefCell<Vec<u16>>> = Rc::default();
    let stage: Rc<Cell<u32>> = Rc::default();
    let done: Rc<Cell<u32>> = Rc::default();
    let (i2, s2, d2) = (idx.clone(), stage.clone(), done.clone());
    g.on_frame = Some(Box::new(move |cx, _| {
        if i2.borrow().is_empty() {
            // While the map loads (the settle frames): two events, and a precache is idempotent.
            let a = cx.precache_event("events/a.sc").unwrap();
            let b = cx.precache_event("events\\b.sc").unwrap();
            assert_eq!(cx.precache_event("EVENTS/A.SC").unwrap(), a);
            cx.precache_model("models/p.mdl").unwrap();
            *i2.borrow_mut() = vec![a, b];
        }
        let (a, b) = (i2.borrow()[0], i2.borrow()[1]);
        let player = cx.client_entity(ClientId(0));
        let ev = |flags, invoker, index, delay, origin, i1| EventParams {
            flags, invoker, index, delay, origin, angles: None, fparam1: 0.5, fparam2: 0.0, iparam1: i1, iparam2: 0, bparam1: 0, bparam2: 0,
        };
        let s = s2.get();
        if s >= 3 && d2.get() == 0 {
            d2.set(1);
            // A model puts the player in its own packets (`default_add_to_full_pack`), so its events can name its place.
            cx.set_model(player.unwrap(), "models/p.mdl").unwrap();
            if inside {
                cx.set_origin(player.unwrap(), [64.0, 64.0, 4.0]);
            }
            cx.playback_event(&ev(fev::GLOBAL | fev::RELIABLE, None, a, 0.0, None, 7));
            cx.playback_event(&ev(fev::GLOBAL | fev::RELIABLE, None, 99, 0.0, None, 0)); // not precached
            cx.playback_event(&ev(fev::GLOBAL | fev::RELIABLE | fev::CLIENT, None, a, 0.0, None, 0)); // client-side only
            cx.playback_event(&ev(0, None, a, 0.0, None, 0)); // not global, no origin
            cx.playback_event(&ev(0, player, b, 0.25, None, 3)); // the player's, through the PAS
            let eyes = player.and_then(|p| cx.ent(p)).map(|r| {
                let (o, v) = (csrs_game::Record::origin(r), csrs_game::Record::view_ofs(r));
                [o[0] + v[0], o[1] + v[1], o[2] + v[2]]
            });
            cx.message(Dest::Pas { origin: eyes.unwrap(), reliable: true }, UserMsgId(37), &[MsgArg::Short(9)]); // the same set
            cx.playback_event(&ev(fev::HOSTONLY | fev::GLOBAL, player, b, 0.0, None, 4)); // to the invoker only
            cx.message(Dest::One(ClientId(0)), UserMsgId(37), &[MsgArg::Short(5)]); // svc_roomtype
        } else if s >= 9 && d2.get() == 1 {
            d2.set(2);
            for k in 0..40 {
                cx.playback_event(&ev(fev::GLOBAL, None, a, 0.0, Some([64.0, 0.0, 0.0]), k)); // more than a frame sends
            }
        } else if s >= 18 && d2.get() == 2 {
            d2.set(3);
            cx.playback_event(&ev(fev::GLOBAL | fev::UPDATE, player, a, 0.0, None, 1));
            cx.playback_event(&ev(fev::GLOBAL | fev::UPDATE, player, a, 0.0, None, 2)); // replaces the one before
            cx.playback_event(&ev(fev::GLOBAL, player, b, 0.0, None, 5));
            cx.playback_event(&ev(fev::GLOBAL, player, b, 0.0, None, 6)); // no update: both queued
        }
    }));
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let s3 = stage.clone();
    let Session { msgs, received, .. } = drive(&mut e, &mut g, &tables, "\\name\\scripted", 30, move |_, m| s3.set(m));
    assert_eq!(done.get(), 3);
    let (a, b) = (u32::from(idx.borrow()[0]), u32::from(idx.borrow()[1]));
    let messages = e.take_messages();
    assert!(messages.iter().any(|m| m == "SV_PlaybackEventFull: event 99 was not precached"), "{messages:?}");
    assert!(messages.iter().any(|m| m == "events/a.sc: not a FEV_GLOBAL event missing origin. Ignored."), "{messages:?}");

    // The reliable event, once: index, no delay, the arguments against zeros (no invoker: entity 0, no origin).
    let rel: Vec<&Vec<csrs_delta::Sent>> = msgs.iter().filter_map(|(_, m)| match m {
        Svc::EventReliable { index, delay: None, args } if *index == a => Some(args),
        _ => None,
    }).collect();
    assert_eq!(rel.len(), 1, "{msgs:?}");
    let r = event_args(&tables, rel[0]);
    assert_eq!((arg_i(&r, 0), arg_i(&r, 4), arg_i(&r, 56), arg_f(&r, 48)), (0, 0, 7, 0.5));
    assert!(msgs.iter().all(|(_, m)| !matches!(m, Svc::EventReliable { .. }) || matches!(m, Svc::EventReliable { index, .. } if *index == a)));
    assert_eq!(msgs.iter().filter(|(_, m)| matches!(m, Svc::RoomType(5))).count(), 1);
    let pas_message = msgs.iter().filter(|(_, m)| matches!(m, Svc::RoomType(9))).count();
    assert_eq!(pas_message, usize::from(inside));

    // The queued events, each frame's after its packet entities, the invoker by its place in that packet.
    let events: Vec<(u32, &Vec<csrs_msg::svc::QueuedEvent>)> = msgs.iter().filter_map(|(s, m)| match m {
        Svc::Event(v) => Some((*s, v)),
        _ => None,
    }).collect();
    let names: Vec<String> = msgs.iter().map(|(q, m)| format!("{q}:{}", format!("{m:?}").split(['(', ' ', '{']).next().unwrap_or(""))).collect();
    assert_eq!(events.len(), 3, "{names:?} {messages:?}");
    let place = |seq: u32, n: i32| received.iter().find(|(s, _)| *s == seq).and_then(|(_, ns)| ns.iter().position(|&x| x == n)).unwrap_or_else(|| panic!("{n} not in frame {seq}: {received:?}")) as u32;
    let frame_len = |seq: u32| received.iter().find(|(s, _)| *s == seq).unwrap().1.len() as u32;
    let decoded = |q: &csrs_msg::svc::QueuedEvent| {
        let (pi, args) = q.packet.clone().unwrap();
        (q.index, pi, args.map(|s| event_args(&tables, &s)), q.delay)
    };
    let (seq, first) = events[0];
    assert_eq!(first.len(), 1 + pas_message);
    if inside {
        let (ix, pi, args, delay) = decoded(&first[0]);
        let args = args.unwrap();
        // In the packet: origin and angles come from the entity, so they are cleared, as is `ducking`.
        assert_eq!((ix, pi, delay, arg_i(&args, 4), arg_i(&args, 56), arg_f(&args, 8)), (b, place(seq, 1), Some(25), 1, 3, 0.0));
    }
    let (ix, pi, args, delay) = decoded(first.last().unwrap());
    assert_eq!((ix, pi, delay, arg_i(&args.unwrap(), 56)), (b, place(seq, 1), None, 4));
    // 40 queued: 31 sent, in queue order, the rest dropped; no invoker, so past the packet's last entity. (Each
    // batch is a few snapshots apart: the server sends every 50 ms, and a batch queued in the same window would be
    // among the dropped.)
    let (seq, many) = events[1];
    assert_eq!(many.len(), 31);
    for (k, q) in many.iter().enumerate() {
        let (ix, pi, args, _) = decoded(q);
        let args = args.unwrap();
        assert_eq!((ix, pi, arg_i(&args, 56), arg_f(&args, 8), arg_i(&args, 0)), (a, frame_len(seq), k as i32, 64.0, 1), "{k}");
    }
    // `FEV_UPDATE` replaces the same event of the same invoker; without it both are sent.
    let (_, upd) = events[2];
    let got: Vec<(u32, i32)> = upd.iter().map(|q| { let (ix, _, args, _) = decoded(q); (ix, arg_i(&args.unwrap(), 56)) }).collect();
    assert_eq!(got, [(a, 2), (b, 5), (b, 6)]);
}

/// `FEV_NOTHOST` (`sv_game.c:4137-4138`): a client that predicts its weapons (`cl_lw 1`) does not get its own
/// event; the flag is cleared when the invoker is not a client (`:4085-4103`), so the same event from the world
/// arrives.
#[test]
fn a_nothost_event_skips_the_invoker_that_predicts_its_weapons() {
    use csrs_engine::event::fev;
    use csrs_game::{Context, EventParams, Query};
    use std::cell::Cell;
    use std::rc::Rc;
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let stage: Rc<Cell<u32>> = Rc::default();
    let (s2, fired) = (stage.clone(), Rc::new(Cell::new(false)));
    let mut index = 0u16;
    g.on_frame = Some(Box::new(move |cx, _| {
        if index == 0 {
            index = cx.precache_event("events/a.sc").unwrap();
        }
        if s2.get() >= 3 && !fired.get() {
            fired.set(true);
            let player = cx.client_entity(ClientId(0));
            let world = Some(cx.world());
            let ev = |invoker, i1| EventParams {
                flags: fev::NOTHOST | fev::GLOBAL, invoker, index, delay: 0.0, origin: None, angles: None, fparam1: 0.0, fparam2: 0.0,
                iparam1: i1, iparam2: 0, bparam1: 0, bparam2: 0,
            };
            cx.playback_event(&ev(player, 1));
            cx.playback_event(&ev(world, 2));
        }
    }));
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let s3 = stage.clone();
    let Session { msgs, .. } = drive(&mut e, &mut g, &tables, "\\name\\scripted\\cl_lw\\1", 12, move |_, m| s3.set(m));
    let got: Vec<i32> = msgs.iter().filter_map(|(_, m)| match m { Svc::Event(v) => Some(v.clone()), _ => None }).flatten()
        .map(|q| arg_i(&event_args(&tables, &q.packet.unwrap().1.unwrap()), 56)).collect();
    assert_eq!(got, [2]);
}

/// `ClientCommand` (`pfnClientCommand`, `sv_game.c:2346-2375`; S4 M3 playtest): a line for the client to run, in its
/// reliable stream as `svc_stufftext`, only when it ends in a newline or ';' (`SV_IsValidCmd`, `:1212-1220`); nothing
/// while the map loads; an entity that is not a client's (the world, none) gets C's console message; a fake client
/// gets nothing. ReGameDLL's playtest call: `slot10` when a player with the buy menu open leaves the buy zone.
#[test]
fn a_client_command_reaches_only_a_real_client_as_a_valid_line() {
    use csrs_game::{Context, Query};
    use std::cell::Cell;
    use std::rc::Rc;
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(3);
    let mut g = FnGame::new();
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let stage: Rc<Cell<u32>> = Rc::default();
    let (s2, fired, loading) = (stage.clone(), Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    let l2 = loading.clone();
    g.on_frame = Some(Box::new(move |cx, _| {
        if !l2.get() {
            // The first frame runs while the map loads (`sv.state` is not active): nothing, and no message.
            l2.set(true);
            let w = Some(cx.world());
            cx.client_command(w, b"while loading\n");
        }
        if s2.get() >= 3 && !fired.get() {
            fired.set(true);
            let (bot, player) = (cx.client_entity(ClientId(0)), cx.client_entity(ClientId(1)));
            cx.client_command(player, b"slot10\n");
            cx.client_command(player, b"echo a;");
            cx.client_command(player, b"no terminator");
            cx.client_command(player, b"");
            cx.client_command(bot, b"bot\n");
            let w = Some(cx.world());
            cx.client_command(w, b"world\n");
            cx.client_command(None, b"none\n");
        }
    }));
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let bot = e.fake_connect(&mut g, "Bot").expect("a slot for the fake client");
    assert_eq!(bot.index(), 1);
    let s3 = stage.clone();
    let Session { msgs, .. } = drive(&mut e, &mut g, &tables, "\\name\\scripted", 12, move |_, m| s3.set(m));
    assert!(loading.get());
    let stuffed: Vec<Vec<u8>> = msgs.iter().filter_map(|(_, m)| match m { Svc::StuffText(t) => Some(t.bytes.clone()), _ => None }).collect();
    let game: Vec<&Vec<u8>> = stuffed.iter().filter(|b| !b.starts_with(b"fullserverinfo")).collect();
    assert_eq!(game, [&b"slot10\n".to_vec(), &b"echo a;".to_vec()], "{stuffed:?}");
    let messages = e.take_messages();
    let ours: Vec<&String> = messages.iter().filter(|m| m.contains("stuff")).collect();
    assert_eq!(
        ours,
        ["Error: Tried to stuff bad command no terminator", "Error: Tried to stuff bad command ", "Error: stuffcmd: client is not spawned!", "Error: stuffcmd: client is not spawned!"],
        "{messages:?}"
    );
}

/// `kill` (`SV_Kill_f`, `sv_client.c:1994-2014`): the game's `ClientKill` for a spawned client that is alive; a
/// dead one is told so and the game is not called.
#[test]
fn kill_reaches_the_game_only_for_a_live_spawned_client() {
    use csrs_game::{Context, Query, Record};
    use std::cell::Cell;
    use std::rc::Rc;
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let health = Rc::new(Cell::new(None::<f32>));
    let h2 = health.clone();
    g.on_frame = Some(Box::new(move |cx, _| {
        if let (Some(v), Some(p)) = (h2.take(), cx.client_entity(ClientId(0))) {
            cx.ent_mut(p).unwrap().set_health(v);
        }
    }));
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let _ = drive(&mut e, &mut g, &tables, "\\name\\scripted", 4, |_, _| {});
    let kills = |g: &FnGame| g.log.iter().filter(|l| l.starts_with("kill")).count();
    e.client_kill(&mut g, ClientId(0)); // health 0: already dead
    assert_eq!(kills(&g), 0);
    e.client_kill(&mut g, ClientId(1)); // a free slot
    assert_eq!(kills(&g), 0);
    health.set(Some(100.0));
    e.frame(&mut g);
    e.client_kill(&mut g, ClientId(0));
    assert_eq!(g.log.iter().filter(|l| *l == "kill 0").count(), 1);
}
