// SPDX-License-Identifier: GPL-3.0-or-later
//! The sign-on machines on synthetic inputs: everything the captures do not show (refusals,
//! failed bandwidth tests, retries, reconnect from `ca_connected`, the kept quirks), and both
//! machines talking to each other in memory, with no transport.

use csrs_netchan::cookie;
use csrs_netchan::random::Scripted;
use csrs_signon::client::{Client, Config, Local, Out, Resend, SignonEvent, State, TEST_SIZES};
use csrs_signon::oob::{test_crc, ClientOob, Connect, ServerOob, TestPacket};
use csrs_signon::server::{self, admit, on_oob, OobAnswer, Placement, Policy, Reply, Slot, World};

const COOKIE: [i32; 4] = [0x1234, 0x5678, 0x9abc, 0xdef0];
const COOKIE_U64: u64 = 0x1234_5678_9abc_def0;

fn config() -> Config {
    Config {
        ident: "\\d\\0\\v\\0.21\\uuid\\0123456789abcdef0123456789abcdef".into(),
        qport: 777,
        userinfo: "\\name\\player".into(),
        test_bandwidth: true,
        require_challenge_echo: false,
    }
}

fn rng() -> Scripted {
    Scripted::new(&COOKIE)
}

struct Server {
    challenge: i32,
    placement: Placement,
    password: Option<&'static str>,
    lan_only: bool,
}

impl Policy for Server {
    fn address_allowed(&self) -> bool {
        !self.lan_only
    }
    fn challenge_valid(&self, c: i32) -> bool {
        c == self.challenge
    }
    fn password(&self) -> Option<&str> {
        self.password
    }
    fn placement(&self) -> Placement {
        self.placement
    }
}

fn policy() -> Server {
    Server { challenge: -42, placement: Placement::New, password: None, lan_only: false }
}

fn test_packet(size: usize) -> ServerOob {
    let payload: Vec<u8> = (0..size - 19).map(|i| (i * 7) as u8).collect();
    ServerOob::TestPacket(TestPacket { crc: test_crc(&payload), payload })
}

/// The server's answer to one client datagram, as datagrams.
fn answer(m: &ClientOob, p: &Server, slot: &mut Slot) -> Vec<ServerOob> {
    match on_oob(m, p.challenge, true, p) {
        OobAnswer::Send(v) => v,
        OobAnswer::TestPacket { size } => vec![test_packet(size as usize)],
        OobAnswer::Accept(a) => {
            *slot = Slot::Connected(Default::default());
            vec![a.reply]
        }
        OobAnswer::Info | OobAnswer::None => vec![],
    }
}

/// Runs the client and the server against each other until the client is active: the client's
/// datagrams go to the server machine, its string commands to the slot, and the slot's replies
/// come back as the sign-on events the server's messages would carry.
#[test]
fn both_machines_sign_on_in_memory() {
    let p = policy();
    let world = World { spawncount: 3, maxclients: 8 };
    let local = Local { map_crc: Some(0xdead_beef), missing_resources: false };
    let mut cl = Client::new(config());
    let mut slot = Slot::Free;
    let mut sent = Vec::new();
    let mut queue: Vec<Out> = cl.start(&mut rng());
    let mut steps = 0;
    while let Some(o) = (!queue.is_empty()).then(|| queue.remove(0)) {
        steps += 1;
        assert!(steps < 100, "no progress");
        sent.push(format!("{o:?}").split(['(', ' ', '{']).next().unwrap().to_string());
        match o {
            Out::Oob(m) => {
                assert_eq!(ClientOob::parse(&m.encode().unwrap()), Some(m.clone()));
                for reply in answer(&m, &p, &mut slot) {
                    let d = reply.encode().unwrap();
                    queue.extend(cl.on_oob(&ServerOob::parse(&d).unwrap(), d.len(), &mut rng()));
                    if cl.resend_delay() == Resend::Now {
                        queue.extend(cl.resend(&mut rng()));
                    }
                }
            }
            Out::SetupNetchan { cookie } => assert_eq!(cookie, Some(COOKIE_U64)),
            Out::StringCmd(c) => {
                let reply = slot.string_cmd(c.as_bytes(), &world);
                let events = match reply {
                    Reply::ServerData => vec![SignonEvent::ServerData {
                        protocol: 49,
                        spawncount: world.spawncount,
                        map_crc: 0xdead_beef,
                        playernum: 0,
                        maxclients: world.maxclients,
                    }],
                    Reply::Resources => vec![SignonEvent::ResourceList { consistency: true }],
                    Reply::Spawned => vec![SignonEvent::Frame],
                    r => panic!("unexpected reply {r:?} to {c}"),
                };
                for e in events {
                    queue.extend(cl.on_svc(&e, &local));
                }
            }
            Out::Spawn { servercount, consistency } => {
                assert!(consistency);
                assert_eq!(slot.string_cmd(format!("spawn {servercount}").as_bytes(), &world), Reply::PutInServer);
                queue.extend(cl.on_svc(&SignonEvent::SignonNum(1), &local));
            }
            o => panic!("unexpected {o:?}"),
        }
    }
    assert_eq!(sent, ["Oob", "Oob", "Oob", "SetupNetchan", "StringCmd", "StringCmd", "Spawn", "StringCmd"]);
    assert!(matches!(cl.state, State::Active(s) if s.signon == 2 && s.cookie == Some(COOKIE_U64)));
    assert_eq!(slot, Slot::Spawned);
}

/// The datagrams of a normal handshake, byte for byte, as the engines format them.
#[test]
fn handshake_datagrams() {
    let mut cl = Client::new(config());
    assert_eq!(cl.start(&mut rng()), [Out::Oob(ClientOob::GetChallenge)]);
    assert_eq!(ClientOob::GetChallenge.encode().unwrap(), b"\xff\xff\xff\xffgetchallenge steam\n");
    let ch = ServerOob::Challenge { challenge: -42, bandwidth_test: true };
    assert_eq!(ch.encode().unwrap(), b"\xff\xff\xff\xffchallenge -42 1");
    let out = cl.on_oob(&ch, 0, &mut rng());
    assert_eq!(out, [Out::Oob(ClientOob::Bandwidth { protocol: 49, size: 1400, challenge: Some(-42) })]);
    assert_eq!(cl.on_oob(&test_packet(1400), 1400, &mut rng()), []);
    assert_eq!(cl.resend_delay(), Resend::Now);
    let Out::Oob(connect) = cl.resend(&mut rng()).remove(0) else { panic!() };
    let d = connect.encode().unwrap();
    assert_eq!(
        String::from_utf8(d[4..].to_vec()).unwrap(),
        "connect 49 -42 \"\\d\\0\\v\\0.21\\uuid\\0123456789abcdef0123456789abcdef\\qport\\777\\ext\\3\\cookie\\123456789abcdef0\" \"\\name\\player\"\n"
    );
    let ClientOob::Connect(c) = connect else { panic!() };
    let a = admit(&c, &policy()).unwrap();
    assert_eq!(a.reply.encode().unwrap()[4..], b"client_connect \\ext\\3\\cheats\\0\\challenge\\-42\\cookie\\123456789abcdef0"[..]);
    assert_eq!(a.negotiated.cookie, Some(COOKIE_U64));
}

#[test]
fn challenge_without_test_connects_at_once() {
    let mut cl = Client::new(config());
    cl.start(&mut rng());
    let out = cl.on_oob(&ServerOob::Challenge { challenge: 5, bandwidth_test: false }, 0, &mut rng());
    assert!(matches!(&out[..], [Out::Oob(ClientOob::Connect(c))] if c.challenge == 5));
    // With the test turned off on the client, the same.
    let mut cl = Client::new(Config { test_bandwidth: false, ..config() });
    cl.start(&mut rng());
    let out = cl.on_oob(&ServerOob::Challenge { challenge: 5, bandwidth_test: true }, 0, &mut rng());
    assert!(matches!(&out[..], [Out::Oob(ClientOob::Connect(_))]));
}

#[test]
fn bandwidth_test_retries_then_gives_up_on_the_test() {
    let mut cl = Client::new(config());
    cl.start(&mut rng());
    cl.on_oob(&ServerOob::Challenge { challenge: 5, bandwidth_test: true }, 0, &mut rng());
    // A test packet of another size is ignored; the timer (2 s) sends the next, smaller size.
    for (retry, &size) in TEST_SIZES.iter().enumerate().skip(1) {
        assert_eq!(cl.on_oob(&test_packet(1300), 1300, &mut rng()), []);
        assert_eq!(cl.resend_delay(), Resend::After(2.0));
        assert_eq!(cl.resend(&mut rng()), [Out::Oob(ClientOob::Bandwidth { protocol: 49, size, challenge: Some(5) })], "retry {retry}");
    }
    // Past the table: retry 5 asks for the minimum size again.
    assert_eq!(cl.resend(&mut rng()), [Out::Oob(ClientOob::Bandwidth { protocol: 49, size: 508, challenge: Some(5) })]);
    // Kept, possible defect: a wrong packet now fails the test, which is meant to fall back to a
    // plain `connect` ("hope for the best"), but the resend checks the retry limit first and
    // gives up (`cl_main.c:1432-1440` before `:1459-1468`).
    let mut failed = cl.clone();
    failed.on_oob(&test_packet(1300), 1300, &mut rng());
    assert_eq!(failed.resend_delay(), Resend::Now);
    assert_eq!(failed.resend(&mut rng()), []);
    assert_eq!(failed.state, State::Disconnected);
    // What rescues it in practice: the server does not test 508 bytes and answers with a
    // challenge that asks for no test, on which the client connects at once.
    let out = cl.on_oob(&ServerOob::Challenge { challenge: 5, bandwidth_test: false }, 0, &mut rng());
    assert!(matches!(&out[..], [Out::Oob(ClientOob::Connect(_))]));
    // A test packet whose CRC does not check is not a pass.
    let mut cl = Client::new(config());
    cl.start(&mut rng());
    cl.on_oob(&ServerOob::Challenge { challenge: 5, bandwidth_test: true }, 0, &mut rng());
    let ServerOob::TestPacket(mut t) = test_packet(1400) else { panic!() };
    t.crc ^= 1;
    cl.on_oob(&ServerOob::TestPacket(t), 1400, &mut rng());
    assert_eq!(cl.resend_delay(), Resend::After(2.0));
}

#[test]
fn getchallenge_is_resent_five_times_then_the_client_gives_up() {
    let mut cl = Client::new(config());
    assert_eq!(cl.start(&mut rng()).len(), 1);
    for _ in 1..5 {
        assert_eq!(cl.resend_delay(), Resend::After(6.0));
        assert_eq!(cl.resend(&mut rng()), [Out::Oob(ClientOob::GetChallenge)]);
    }
    assert_eq!(cl.resend(&mut rng()), []);
    assert_eq!(cl.state, State::Disconnected);
}

#[test]
fn the_server_refuses_in_the_engines_order() {
    let ok = Connect {
        protocol: 49,
        challenge: -42,
        protinfo: format!("\\uuid\\{}\\qport\\1\\ext\\3\\cookie\\00000000000000ff", "a".repeat(32)),
        userinfo: "\\name\\x".into(),
    };
    let p = policy();
    assert!(admit(&ok, &p).is_ok());
    let refuse = |c: &Connect, p: &Server| admit(c, p).unwrap_err();
    assert_eq!(refuse(&Connect { protocol: 48, ..ok.clone() }, &p), "unsupported protocol (48 should be 49)\n");
    // The protocol is checked before the address and the challenge.
    assert_eq!(refuse(&Connect { protocol: 48, challenge: 1, ..ok.clone() }, &Server { lan_only: true, ..policy() }), "unsupported protocol (48 should be 49)\n");
    assert_eq!(refuse(&ok, &Server { lan_only: true, ..policy() }), "LAN servers are restricted to local clients (class C)\n");
    assert_eq!(refuse(&Connect { challenge: 1, ..ok.clone() }, &p), "no challenge for your address\n");
    assert_eq!(refuse(&Connect { protinfo: "\\qport".into(), ..ok.clone() }, &p), "invalid protinfo in connect command\n");
    assert_eq!(
        refuse(&Connect { protinfo: "\\qport\\1\\ext\\2\\cookie\\12".into(), ..ok.clone() }, &p),
        "client advertised NET_EXT_NETCHAN_COOKIE but did not supply a cookie\n"
    );
    assert_eq!(refuse(&Connect { userinfo: "\\name\\".into(), ..ok.clone() }, &p), "invalid userinfo in connect command\n");
    assert_eq!(refuse(&Connect { userinfo: "\\name\\x\\hltv\\1".into(), ..ok.clone() }, &p), "HLTV proxies are not supported\n");
    assert_eq!(refuse(&ok, &Server { password: Some("pw"), ..policy() }), "invalid password\n");
    let with_pw = Connect { userinfo: "\\name\\x\\password\\pw".into(), ..ok.clone() };
    assert!(admit(&with_pw, &Server { password: Some("pw"), ..policy() }).is_ok());
    assert_eq!(refuse(&ok, &Server { placement: Placement::Full, ..policy() }), "server is full\n");
    // Too few arguments.
    let short = ClientOob::parse(b"\xff\xff\xff\xffconnect 49 -42 \"\\a\\b\"\n").unwrap();
    let mut slot = Slot::Free;
    let out = answer(&short, &p, &mut slot);
    assert!(matches!(&out[0], ServerOob::ErrorMsg(t) if t.ends_with("insufficient connection info\n")));
    assert_eq!(out[2], ServerOob::Reject);
    assert_eq!(slot, Slot::Free);
}

#[test]
fn a_refused_client_stops_connecting() {
    let mut cl = Client::new(config());
    cl.start(&mut rng());
    for m in ServerOob::rejection("server is full\n") {
        let d = m.encode().unwrap();
        cl.on_oob(&ServerOob::parse(&d).unwrap(), d.len(), &mut rng());
    }
    assert_eq!(cl.state, State::Disconnected);
}

#[test]
fn client_connect_must_echo_the_challenge_and_the_cookie() {
    let connecting = || {
        let mut cl = Client::new(config());
        cl.start(&mut rng());
        cl.on_oob(&ServerOob::Challenge { challenge: 9, bandwidth_test: false }, 0, &mut rng());
        cl
    };
    let reply = |s: &str| ServerOob::ClientConnect(s.into());
    // Another challenge: ignored as a possible spoof.
    let mut cl = connecting();
    assert_eq!(cl.on_oob(&reply("\\ext\\3\\challenge\\8\\cookie\\123456789abcdef0"), 0, &mut rng()), []);
    assert!(matches!(cl.state, State::Connecting(_)));
    // Another cookie, or none with the extension bit: ignored.
    assert_eq!(cl.on_oob(&reply("\\ext\\3\\challenge\\9\\cookie\\123456789abcdef1"), 0, &mut rng()), []);
    assert_eq!(cl.on_oob(&reply("\\ext\\3\\challenge\\9"), 0, &mut rng()), []);
    // No challenge echo (an older server): accepted by default; a server without the cookie
    // extension gives a netchan without the cookie.
    let out = cl.on_oob(&reply("\\ext\\1\\cheats\\0"), 0, &mut rng());
    assert_eq!(out, [Out::SetupNetchan { cookie: None }, Out::StringCmd("new".into())]);
    // With cl_require_challenge_echo, a reply without the echo is ignored.
    let mut cl = Client::new(Config { require_challenge_echo: true, ..config() });
    cl.start(&mut rng());
    cl.on_oob(&ServerOob::Challenge { challenge: 9, bandwidth_test: false }, 0, &mut rng());
    assert_eq!(cl.on_oob(&reply("\\ext\\1"), 0, &mut rng()), []);
    // The cookie the client sent is what csrs-netchan reads back from the server's echo.
    assert_eq!(cookie::client_check_reply(COOKIE_U64, "\\ext\\3\\cookie\\123456789abcdef0"), cookie::ClientEcho::Accept { use_cookie: true, cookie: COOKIE_U64 });
}

fn signed_on(local: &Local) -> Client {
    let mut cl = Client::new(config());
    cl.start(&mut rng());
    cl.on_oob(&ServerOob::Challenge { challenge: 9, bandwidth_test: false }, 0, &mut rng());
    cl.on_oob(&ServerOob::ClientConnect("\\ext\\3\\challenge\\9\\cookie\\123456789abcdef0".into()), 0, &mut rng());
    let sd = SignonEvent::ServerData { protocol: 49, spawncount: 1, map_crc: 7, playernum: 0, maxclients: 4 };
    assert_eq!(cl.on_svc(&sd, local), [Out::StringCmd("sendres 1\n".into())]);
    cl
}

#[test]
fn serverdata_checks_the_map_and_the_slots() {
    // The map CRC differs from the client's own: disconnect (sending `disconnect`).
    let mut cl = signed_on(&Local::default());
    let sd = SignonEvent::ServerData { protocol: 49, spawncount: 1, map_crc: 7, playernum: 0, maxclients: 4 };
    assert_eq!(cl.on_svc(&sd, &Local { map_crc: Some(8), ..Default::default() }), [Out::Disconnect]);
    assert_eq!(cl.state, State::Disconnected);
    // No map of its own: no check.
    let mut cl = signed_on(&Local::default());
    assert_eq!(cl.on_svc(&sd, &Local::default()), [Out::StringCmd("sendres 1\n".into())]);
    for bad in [
        SignonEvent::ServerData { protocol: 48, spawncount: 1, map_crc: 7, playernum: 0, maxclients: 4 },
        SignonEvent::ServerData { protocol: 49, spawncount: 1, map_crc: 7, playernum: 32, maxclients: 4 },
        SignonEvent::ServerData { protocol: 49, spawncount: 1, map_crc: 7, playernum: 0, maxclients: 0 },
        SignonEvent::ServerData { protocol: 49, spawncount: 1, map_crc: 7, playernum: 0, maxclients: 33 },
    ] {
        let mut cl = signed_on(&Local::default());
        assert_eq!(cl.on_svc(&bad, &Local::default()), [Out::Disconnect], "{bad:?}");
    }
}

#[test]
fn signon_numbers_resources_and_the_first_frame() {
    let local = Local::default();
    let mut cl = signed_on(&local);
    // Missing resources: nothing until they are ready.
    let missing = Local { missing_resources: true, ..local };
    assert_eq!(cl.on_svc(&SignonEvent::ResourceList { consistency: false }, &missing), []);
    assert!(matches!(cl.state, State::Validate(_)));
    assert_eq!(cl.resources_ready(false), [Out::Spawn { servercount: 1, consistency: false }]);
    // A frame before signon 1 changes nothing.
    cl.on_svc(&SignonEvent::Frame, &local);
    assert!(matches!(cl.state, State::Validate(s) if s.signon == 0));
    assert_eq!(cl.on_svc(&SignonEvent::SignonNum(1), &local), [Out::StringCmd("begin".into())]);
    cl.on_svc(&SignonEvent::Frame, &local);
    assert!(matches!(cl.state, State::Active(s) if s.signon == 2));
    // A signon number not above the current one disconnects.
    assert_eq!(cl.on_svc(&SignonEvent::SignonNum(1), &local), [Out::Disconnect]);
    assert_eq!(cl.state, State::Disconnected);
    // Once active, a resource list does not spawn again (CL_RegisterResources).
    let mut cl = signed_on(&local);
    cl.on_svc(&SignonEvent::ResourceList { consistency: false }, &local);
    cl.on_svc(&SignonEvent::SignonNum(1), &local);
    cl.on_svc(&SignonEvent::Frame, &local);
    assert_eq!(cl.resources_ready(false), []);
}

#[test]
fn reconnect_from_each_state() {
    let local = Local::default();
    // From ca_connected: same netchan, `new` again.
    let mut cl = signed_on(&local);
    let text = b"echo x;reconnect\n".to_vec();
    assert_eq!(cl.on_svc(&SignonEvent::StuffText(text.clone()), &local), [Out::ClearNetchan, Out::StringCmd("new".into())]);
    // From ca_active: disconnect, then a new handshake at once.
    let mut cl = signed_on(&local);
    for e in [SignonEvent::ResourceList { consistency: false }, SignonEvent::SignonNum(1), SignonEvent::Frame] {
        cl.on_svc(&e, &local);
    }
    assert_eq!(cl.on_svc(&SignonEvent::StuffText(text.clone()), &local), [Out::Disconnect]);
    assert_eq!(cl.resend_delay(), Resend::Now);
    assert_eq!(cl.resend(&mut rng()), [Out::Oob(ClientOob::GetChallenge)]);
    // A second copy of the message reaches a client that is connecting: nothing.
    assert_eq!(cl.on_svc(&SignonEvent::StuffText(text), &local), []);
    // `reconnect` inside quotes or a comment is not a command.
    let mut cl = signed_on(&local);
    assert_eq!(cl.on_svc(&SignonEvent::StuffText(b"say \"reconnect\" // reconnect\n".to_vec()), &local), []);
    // svc_disconnect from the server.
    assert_eq!(cl.on_svc(&SignonEvent::Disconnect, &local), [Out::Disconnect]);
}

#[test]
fn duplicate_client_connect() {
    let local = Local::default();
    let dup = ServerOob::ClientConnect("\\ext\\3\\challenge\\9\\cookie\\123456789abcdef0".into());
    // In ca_connected: ignored ("dup connect received").
    let mut cl = signed_on(&local);
    assert_eq!(cl.on_oob(&dup, 0, &mut rng()), []);
    // Kept, possible defect: in ca_active, a late duplicate restarts the sign-on. The echo is
    // checked against a challenge of 0 there, so only an echo-less reply does it.
    cl.on_svc(&SignonEvent::ResourceList { consistency: false }, &local);
    cl.on_svc(&SignonEvent::SignonNum(1), &local);
    cl.on_svc(&SignonEvent::Frame, &local);
    let out = cl.on_oob(&ServerOob::ClientConnect("\\ext\\1".into()), 0, &mut rng());
    assert_eq!(out, [Out::SetupNetchan { cookie: None }, Out::StringCmd("new".into())]);
    assert!(matches!(cl.state, State::Connected(s) if s.signon == 0));
}

#[test]
fn server_slot_transitions_and_kept_quirks() {
    let world = World { spawncount: 2, maxclients: 4 };
    let mut slot = Slot::Free;
    assert_eq!(slot.string_cmd(b"new", &world), Reply::NotValid);
    slot = Slot::Connected(Default::default());
    assert_eq!(slot.string_cmd(b"begin", &world), Reply::NotValid);
    assert_eq!(slot.string_cmd(b"new", &world), Reply::ServerData);
    assert_eq!(slot.string_cmd(b"sendres 2\n", &world), Reply::Resources);
    // `spawn` with an older spawn count: serverdata again, still connected.
    assert_eq!(slot.string_cmd(b"spawn 1", &world), Reply::ServerDataAgain);
    assert!(matches!(slot, Slot::Connected(_)));
    assert_eq!(slot.string_cmd(b"spawn 2", &world), Reply::PutInServer);
    assert_eq!(slot.string_cmd(b"new", &world), Reply::NotValid);
    assert_eq!(slot.string_cmd(b"spawn 2", &world), Reply::NotValid);
    assert_eq!(slot.string_cmd(b"jointeam 1", &world), Reply::NotSignon);
    assert_eq!(slot.string_cmd(b"begin", &world), Reply::Spawned);
    // Level change: back to connected. Kept, possible defect: resources are not sent again in
    // multiplayer, because the flag survives.
    assert!(slot.level_change());
    let next = World { spawncount: 3, ..world };
    assert_eq!(slot.string_cmd(b"new", &next), Reply::ServerData);
    assert_eq!(slot.string_cmd(b"sendres 3\n", &next), Reply::ResourcesAlreadySent);
    // In single player they are.
    assert_eq!(slot.string_cmd(b"sendres 3\n", &World { maxclients: 1, ..next }), Reply::Resources);
    // Disconnect: a zombie, which stays one, until the engine frees it.
    assert_eq!(slot.string_cmd(b"disconnect", &next), Reply::Dropped);
    assert_eq!(slot, Slot::Zombie);
    assert!(!slot.level_change());
    assert_eq!(slot.string_cmd(b"disconnect", &next), Reply::Dropped);
    assert_eq!(slot, Slot::Zombie);
    slot.free();
    assert_eq!(slot, Slot::Free);
    assert_eq!(server::Shape::reconnect(1), "svc_changing");
}

#[test]
fn the_server_answers_the_handshake_datagrams() {
    let p = policy();
    let mut slot = Slot::Free;
    assert_eq!(answer(&ClientOob::GetChallenge, &p, &mut slot), [ServerOob::Challenge { challenge: -42, bandwidth_test: true }]);
    // Without test data, the challenge asks for no test.
    assert_eq!(on_oob(&ClientOob::GetChallenge, 1, false, &p), OobAnswer::Send(vec![ServerOob::Challenge { challenge: 1, bandwidth_test: false }]));
    let bw = |size, challenge| ClientOob::Bandwidth { protocol: 49, size, challenge };
    assert_eq!(on_oob(&bw(1400, Some(-42)), -42, true, &p), OobAnswer::TestPacket { size: 1400 });
    // Sizes the server will not test, and an older client without a challenge: a challenge
    // that asks for no test.
    for m in [bw(508, Some(-42)), bw(1401, Some(-42)), bw(1400, None)] {
        assert_eq!(on_oob(&m, -42, true, &p), OobAnswer::Send(vec![ServerOob::Challenge { challenge: -42, bandwidth_test: false }]), "{m:?}");
    }
    let OobAnswer::Send(v) = on_oob(&bw(1400, Some(1)), -42, true, &p) else { panic!() };
    assert_eq!(v.len(), 3);
    assert_eq!(on_oob(&ClientOob::Info { protocol: 49 }, 0, true, &p), OobAnswer::Info);
    assert_eq!(on_oob(&ClientOob::Other(b"rcon x".to_vec()), 0, true, &p), OobAnswer::None);
}
