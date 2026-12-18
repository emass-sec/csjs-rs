// SPDX-License-Identifier: GPL-3.0-or-later
//! Routine tests on synthetic messages: hand-built packets with the fixture `delta.lst` written for
//! this repository (csrs-delta's). The layouts follow the engine code cited in the crate; the
//! captures (`examples/verify_capture.rs`) check them against real traffic.

use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::codec::{self, DeltaType};
use csrs_delta::snapshot::{self, ServerCtx};
use csrs_delta::{layout, NoEncoder, State, StructId, Tables};
use csrs_msg::clc::{self, Clc, Reply};
use csrs_msg::client::ClientState;
use csrs_msg::server::ServerState;
use csrs_msg::svc::{self, Check, Hltv, Resource, ResourceList, ServerData, Svc};
use csrs_msg::{Error, Located, Step, Text};

fn tables() -> Tables {
    Tables::from_delta_lst(include_bytes!("../../csrs-delta/tests/fixtures/synthetic-delta.lst")).unwrap()
}

fn serverdata(maxclients: u8) -> ServerData {
    ServerData {
        protocol: 49,
        spawncount: 3,
        map_crc: -12345,
        playernum: 0,
        maxclients,
        max_edicts: 2048,
        max_models: 4096,
        map: Text::new(b"maps/test.bsp"),
        title: Text::new(b"A test"),
        background: false,
        gamefolder: Text::new(b"cstrike"),
        features: 0x24,
        hulls: [0xF0, 0xF0, 0xDC, 0x10, 0x10, 0x24, 0xF0, 0xF0, 0xEE, 0x10, 0x10, 0x12, 0xE0, 0xE0, 0xDC, 0x20, 0x20, 0x24, 0xF0, 0xF0, 0xEE, 0x10, 0x10, 0x12],
    }
}

fn put(w: &mut BitWriter, m: &Svc) {
    svc::write(w, &Tables::default(), m);
}

/// Bits `a..b` of `data`, from bit 0, pad bits cleared.
fn bits(data: &[u8], a: usize, b: usize) -> Vec<u8> {
    let mut r = BitReader::with_bits(data, b);
    r.seek(a).unwrap();
    let v = r.read_bits(b - a).unwrap();
    let mut w = BitWriter::new(v.len() + 8);
    w.write_bits(&v, b - a);
    let n = b - a;
    let mut out = w.finish()[..n.div_ceil(8)].to_vec();
    if n % 8 != 0 {
        *out.last_mut().unwrap() &= (1u8 << (n % 8)) - 1;
    }
    out
}

/// Every message re-encodes to exactly its own bits, and the messages tile the buffer.
fn check_svc(st: &ClientState, data: &[u8], end: usize, msgs: &[Located<Svc>], from: usize) {
    let mut at = from;
    for m in msgs {
        assert_eq!(m.start, at, "{} starts where the previous one ended", m.msg.name());
        let mut w = BitWriter::new(1 << 16);
        svc::write(&mut w, &st.tables.tables, &m.msg);
        let n = w.pos();
        assert_eq!(n, m.end - m.start, "{} length", m.msg.name());
        assert_eq!(bits(&w.finish(), 0, n), bits(data, m.start, m.end), "{} bits", m.msg.name());
        at = m.end;
    }
    assert!(end - at < 8, "only padding is left");
}

fn ent(number: i32, f: impl FnOnce(&mut State)) -> Vec<u8> {
    let mut s = State::zeroed(StructId::EntityState);
    s.set_i32("entityType", codec::ENTITY_NORMAL).set_i32("number", number);
    f(&mut s);
    s.bytes
}

#[test]
fn a_sign_on_and_a_frame_parse_in_order() {
    let t = tables();
    let mut enc = NoEncoder;
    let mut w = BitWriter::new(1 << 16);
    // Reliable part: the sign-on.
    put(&mut w, &Svc::ServerData(serverdata(4)));
    t.write_description(&mut w);
    let zero_mv = vec![0; layout(StructId::MoveVars).size];
    let mut mv = State::zeroed(StructId::MoveVars);
    mv.set_f32("gravity", 800.0).set_f32("maxspeed", 320.0).set_str("skyName", b"desert");
    assert!(codec::write_movevars(&mut w, &t, &mut enc, &zero_mv, &mv.bytes).unwrap());
    for (id, size, name) in [(64u8, 1u16, &b"Health"[..]), (65, 65535, b"SayText"), (66, 6, b"ScreenShake")] {
        put(&mut w, &Svc::RegisterUserMessage { id, size, name: Text::new(name) });
    }
    put(&mut w, &Svc::LightStyle { style: 0, pattern: Text::new(b"m"), time: 0.0 });
    let e5 = ent(5, |s| {
        s.set_f32("origin[0]", 100.0).set_i32("modelindex", 3);
    });
    let p2 = ent(2, |s| {
        s.set_f32("origin[2]", 36.0);
    });
    snapshot::write_spawnbaseline(&mut w, &t, &mut enc, &[(DeltaType::Player, p2.clone()), (DeltaType::Entity, e5.clone())], &[], 2048).unwrap();
    put(&mut w, &Svc::SignonNum(1));
    // Unreliable part: a frame, then sounds, events and user messages.
    put(&mut w, &Svc::Time(12.5));
    let zcd = vec![0; layout(StructId::ClientData).size];
    let mut cd = State::zeroed(StructId::ClientData);
    cd.set_f32("health", 100.0).set_f32("maxspeed", 250.0);
    snapshot::write_clientdata(&mut w, &t, &mut enc, None, &zcd, &cd.bytes, None, 12.5).unwrap();
    let base = |n: i32| match n {
        2 => p2.clone(),
        5 => e5.clone(),
        _ => vec![0; layout(StructId::EntityState).size],
    };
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
    snapshot::emit_packet_entities(&mut w, &t, &mut enc, None, &[p2.clone(), e5b.clone()], &cx).unwrap();
    let mut ev = State::zeroed(StructId::Event);
    ev.set_i32("iparam1", -7);
    w.write_byte(svc::EVENT as i32);
    w.write_ubits(1, 5);
    w.write_ubits(9, svc::MAX_EVENT_BITS);
    w.write_bit(true);
    w.write_ubits(1, 13);
    w.write_bit(true);
    codec::write_event(&mut w, &t, &mut enc, &vec![0; layout(StructId::Event).size], &ev.bytes).unwrap();
    w.write_bit(false);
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
    let end = w.pos();
    let data = w.finish();

    let mut st = ClientState::new();
    st.begin(0);
    let mut r = BitReader::with_bits(&data, end);
    let (msgs, err, ignored) = st.read_all(&mut r);
    assert_eq!(err, None);
    assert_eq!(ignored, 0);
    let names: Vec<String> = msgs.iter().map(|m| m.msg.name()).collect();
    let tables_sent: usize = csrs_delta::TableId::ALL.iter().map(|&id| t[id].fields.len()).sum();
    let mut want = vec!["svc_serverdata".to_string()];
    want.extend(std::iter::repeat("svc_deltatable".to_string()).take(tables_sent));
    want.extend(
        [
            "svc_deltamovevars", "svc_usermessage", "svc_usermessage", "svc_usermessage", "svc_lightstyle", "svc_spawnbaseline", "svc_signonnum", "svc_time",
            "svc_clientdata", "svc_packetentities", "svc_event", "svc_sound", "svc_temp_entity", "user:Health", "user:SayText", "user:ScreenShake",
        ]
        .map(String::from),
    );
    assert_eq!(names, want);
    check_svc(&st, &data, end, &msgs, 0);

    // The context the messages built.
    assert!(csrs_delta::TableId::ALL.iter().all(|&id| st.tables.tables[id].fields == t[id].fields));
    assert_eq!(st.movevars, mv.bytes);
    assert_eq!(st.user.by_id(65).unwrap().size, -1);
    let f = st.frames.as_ref().unwrap();
    assert_eq!((&f.baselines[2], &f.baselines[5]), (&p2, &e5));
    assert_eq!(f.frame_entities(f.frame()), vec![p2, e5b]);
    assert_eq!(&f.frame().clientdata, &cd.bytes);
    let Svc::User(u) = &msgs.last().unwrap().msg else { panic!() };
    assert_eq!((u.size, u.body.as_deref()), (None, Some(&[1u8, 2, 3, 4, 5, 6][..])), "ScreenShake: 6 bytes, no size word");
}

/// Messages with no delta coding, each kind once, in one buffer.
#[test]
fn every_plain_message_round_trips() {
    let all = vec![
        Svc::Nop,
        Svc::Changing(true),
        Svc::SetView(3),
        Svc::Sound(svc::Sound { flags: 0x1FFF & !(1 << 2), sound: 2047, channel: 15, volume: Some(1), attenuation: Some(2), pitch: Some(3), entity: 8191, origin: [-1, 0, 1], restore: None }),
        Svc::Sound(svc::Sound { flags: 0, sound: 1, channel: 6, volume: None, attenuation: None, pitch: None, entity: 0, origin: [0; 3], restore: Some((4, [7; 16])) }),
        Svc::Print(Text::new(b"hello 100%")),
        Svc::StuffText(Text::new(b"cmd\n")),
        Svc::SetAngle([1, 32768, 65535]),
        Svc::UpdateUserInfo { slot: 31, userid: -2, info: Some((Text::new(b"\\name\\x"), [9; 16])) },
        Svc::UpdateUserInfo { slot: 1, userid: 5, info: None },
        Svc::Resource(Resource { kind: 15, name: Text::new(b"sound/a.wav"), index: 4095, download_size: -5, flags: 1, md5: None, reserved: Some([3; 32]) }),
        Svc::Pings(vec![(0, 4095, 127), (31, 0, 0)]),
        Svc::Particle { origin: [1, 2, 3], dir: [-1, 0, 1], count: 255, color: 7, life: 8 },
        Svc::TempEntity(vec![]),
        Svc::SetPause(false),
        Svc::CenterPrint(Text::new(b"")),
        Svc::Intermission,
        Svc::Finale(Text::new(b"end")),
        Svc::CdTrack(2, 3),
        Svc::Restore { name: Text::new(b"save"), maps: vec![Text::new(b"a"), Text::new(b"b")] },
        Svc::Cutscene(Text::new(b"")),
        Svc::WeaponAnim(4, 1),
        Svc::BspDecal(svc::BspDecal { origin: [1, 1, 1], decal: 3, entity: 4, model: Some(5), flags: 1, scale: 4096 }),
        Svc::BspDecal(svc::BspDecal { origin: [1, 1, 1], decal: 3, entity: 0, model: None, flags: 1, scale: 4096 }),
        Svc::RoomType(-3),
        Svc::AddAngle(1234),
        Svc::Choke,
        Svc::ResourceList(ResourceList {
            resources: vec![Resource { kind: 2, name: Text::new(b"models/a.mdl"), index: 1, download_size: 100, flags: 0, md5: None, reserved: None }],
            consistency: Some(vec![Check::Delta(0), Check::Absolute(40)]),
        }),
        Svc::ResourceList(ResourceList { resources: vec![], consistency: None }),
        Svc::ResourceRequest { spawncount: 3, start: 0 },
        Svc::Customization(svc::Customization { player: 2, kind: 3, name: Text::new(b"!MD5x"), index: -1, download_size: 9, flags: svc::RES_CUSTOM, md5: Some([1; 16]) }),
        Svc::CrosshairAngle(-5, 5),
        Svc::SoundFade([1, 2, 3, 4]),
        Svc::FileTxferFailed(Text::new(b"f")),
        Svc::Hltv(Hltv::Status([2; 18])),
        Svc::Hltv(Hltv::Listen(Text::new(b"x"))),
        Svc::Hltv(Hltv::Other(9)),
        Svc::Director(vec![1, 2, 3]),
        Svc::VoiceInit { codec: Text::new(b"voice_speex"), quality: 5 },
        Svc::VoiceData(svc::VoiceData { player: 0, rest: Some((1, 3, Some(vec![1, 2, 3]))) }),
        Svc::VoiceData(svc::VoiceData { player: 1, rest: Some((1, 0, Some(vec![]))) }),
        Svc::ResourceLocation(Text::new(b"http://example.invalid/")),
        Svc::QueryCvarValue(Text::new(b"rate")),
        Svc::QueryCvarValue2 { request_id: 7, name: Text::new(b"rate") },
        Svc::Exec { is_class: 1, class: Some(3) },
        Svc::Exec { is_class: 0, class: None },
    ];
    let mut w = BitWriter::new(1 << 14);
    put(&mut w, &Svc::ServerData(serverdata(2)));
    for m in &all {
        put(&mut w, m);
    }
    let end = w.pos();
    let data = w.finish();
    let mut st = ClientState::new();
    st.begin(0);
    let mut r = BitReader::with_bits(&data, end);
    let (msgs, err, _) = st.read_all(&mut r);
    assert_eq!(err, None);
    let got: Vec<&Svc> = msgs.iter().skip(1).map(|m| &m.msg).collect();
    assert_eq!(got, all.iter().collect::<Vec<_>>());
    check_svc(&st, &data, end, &msgs, 0);
}

fn read(st: &mut ClientState, data: &[u8], end: usize) -> (Vec<Located<Svc>>, Option<csrs_msg::Failed>, usize) {
    let mut r = BitReader::with_bits(data, end);
    st.read_all(&mut r)
}

#[test]
fn unknown_and_bad_commands_are_reported_where_they_start() {
    let mut w = BitWriter::new(64);
    put(&mut w, &Svc::Print(Text::new(b"hi")));
    w.write_byte(70);
    w.write_byte(1);
    let end = w.pos();
    let d = w.finish();
    let (msgs, err, left) = read(&mut ClientState::new(), &d, end);
    assert_eq!(msgs.len(), 1);
    let err = err.unwrap();
    assert_eq!((err.id, err.start, err.error), (Some(70), 32, Error::UnregisteredUserMessage));
    assert_eq!(left, 8, "nothing after the failure is read");
    // The unused system ids are unregistered user messages to the engine too.
    for id in [27u8, 54] {
        let (_, err, _) = read(&mut ClientState::new(), &[id], 8);
        assert_eq!(err.unwrap().error, Error::UnregisteredUserMessage);
    }
    let (_, err, _) = read(&mut ClientState::new(), &[0], 8);
    assert_eq!(err.unwrap().error, Error::Bad);
    // svc_time with two of its four bytes.
    let (msgs, err, _) = read(&mut ClientState::new(), &[1, 7, 0, 0], 32);
    assert_eq!(msgs.len(), 1);
    assert_eq!(err.unwrap(), csrs_msg::Failed { id: Some(7), start: 8, error: Error::Truncated });
    // A frame before svc_serverdata: no context.
    let (_, err, _) = read(&mut ClientState::new(), &[15, 0], 16);
    assert!(matches!(err.unwrap().error, Error::NoContext(_)));
    // A protocol other than 49.
    let mut w = BitWriter::new(256);
    put(&mut w, &Svc::ServerData(ServerData { protocol: 48, ..serverdata(1) }));
    let end = w.pos();
    let (_, err, _) = read(&mut ClientState::new(), &w.finish(), end);
    assert!(matches!(err.unwrap().error, Error::Rejected(_)));
}

#[test]
fn disconnect_stops_the_client() {
    let d = [1u8, 2, 1, 1];
    let (msgs, err, ignored) = read(&mut ClientState::new(), &d, 32);
    assert_eq!(err, None);
    assert_eq!(msgs.iter().map(|m| m.msg.clone()).collect::<Vec<_>>(), vec![Svc::Nop, Svc::Disconnect]);
    assert_eq!(ignored, 16);
}

/// CL_ParseVoiceData stops after the player byte when the player is out of range: the rest of the
/// message is read as commands.
#[test]
fn voicedata_for_a_player_out_of_range_reads_one_byte() {
    let mut w = BitWriter::new(256);
    put(&mut w, &Svc::ServerData(serverdata(2)));
    let at = w.pos();
    w.write_byte(svc::VOICEDATA as i32);
    w.write_byte(2); // player 3 of 2
    w.write_byte(svc::NOP as i32); // the server's "frames" byte
    w.write_byte(svc::CHOKE as i32);
    let end = w.pos();
    let d = w.finish();
    let mut st = ClientState::new();
    let (msgs, err, _) = read(&mut st, &d, end);
    assert_eq!(err, None);
    let tail: Vec<Svc> = msgs[1..].iter().map(|m| m.msg.clone()).collect();
    assert_eq!(tail, vec![Svc::VoiceData(svc::VoiceData { player: 2, rest: None }), Svc::Nop, Svc::Choke]);
    check_svc(&st, &d, end, &msgs[1..], at);
}

/// A user message of 2048 bytes or more is not read (CL_ParseUserMessage): its bytes become
/// commands.
#[test]
fn an_oversized_user_message_is_not_read() {
    let mut w = BitWriter::new(256);
    put(&mut w, &Svc::RegisterUserMessage { id: 80, size: 65535, name: Text::new(b"Big") });
    w.write_byte(80);
    w.write_word(2048);
    w.write_byte(svc::NOP as i32);
    let end = w.pos();
    let d = w.finish();
    let mut st = ClientState::new();
    let (msgs, err, _) = read(&mut st, &d, end);
    assert_eq!(err, None);
    let Svc::User(u) = &msgs[1].msg else { panic!() };
    assert_eq!((u.size, &u.body), (Some(2048), &None));
    assert_eq!(msgs[2].msg, Svc::Nop);
    check_svc(&st, &d, end, &msgs, 0);
    // Registering over a system id is refused.
    let mut w = BitWriter::new(64);
    put(&mut w, &Svc::RegisterUserMessage { id: 59, size: 1, name: Text::new(b"X") });
    let end = w.pos();
    let (_, err, _) = read(&mut ClientState::new(), &w.finish(), end);
    assert!(matches!(err.unwrap().error, Error::Rejected(_)));
}

#[test]
fn a_string_of_4095_bytes_leaves_its_nul_unread() {
    let mut d = vec![svc::PRINT];
    d.extend(std::iter::repeat(b'a').take(4095));
    d.push(svc::NOP);
    let end = d.len() * 8;
    let mut st = ClientState::new();
    let (msgs, err, _) = read(&mut st, &d, end);
    assert_eq!(err, None);
    let Svc::Print(t) = &msgs[0].msg else { panic!() };
    assert_eq!((t.bytes.len(), t.terminated), (4095, false));
    assert_eq!(msgs[1].msg, Svc::Nop);
    check_svc(&st, &d, end, &msgs, 0);
}

#[test]
fn a_spectator_clientdata_has_no_body() {
    let mut w = BitWriter::new(256);
    put(&mut w, &Svc::ServerData(serverdata(2)));
    put(&mut w, &Svc::Hltv(Hltv::Active));
    w.write_byte(svc::CLIENTDATA as i32);
    w.write_byte(svc::NOP as i32);
    let end = w.pos();
    let d = w.finish();
    let mut st = ClientState::new();
    let (msgs, err, _) = read(&mut st, &d, end);
    assert_eq!(err, None);
    assert_eq!(msgs[2].msg, Svc::ClientData(None));
    assert_eq!(msgs[3].msg, Svc::Nop);
    assert!(st.spectator);
}

#[test]
fn a_second_sign_on_starts_new_tables() {
    let t = tables();
    let mut w = BitWriter::new(1 << 14);
    put(&mut w, &Svc::ServerData(serverdata(2)));
    t.write_description(&mut w);
    let zero_mv = vec![0; layout(StructId::MoveVars).size];
    let mut mv = State::zeroed(StructId::MoveVars);
    mv.set_f32("gravity", 800.0);
    codec::write_movevars(&mut w, &t, &mut NoEncoder, &zero_mv, &mv.bytes).unwrap();
    put(&mut w, &Svc::ServerData(serverdata(2)));
    t.write_description(&mut w);
    let end = w.pos();
    let d = w.finish();
    let mut st = ClientState::new();
    let (_, err, _) = read(&mut st, &d, end);
    assert_eq!(err, None);
    assert!(csrs_delta::TableId::ALL.iter().all(|&id| st.tables.tables[id].fields == t[id].fields), "the tables, once, not twice");
}

// ---- client to server --------------------------------------------------------------------------

fn put_clc(w: &mut BitWriter, t: &Tables, m: &Clc) {
    clc::write(w, t, m);
}

fn resources() -> ResourceList {
    let r = |name: &[u8], reserved| Resource { kind: 2, name: Text::new(name), index: 1, download_size: 0, flags: 0, md5: None, reserved };
    ResourceList {
        resources: vec![r(b"models/a.mdl", None), r(b"models/b.mdl", None), r(b"models/c.mdl", Some([1; 32]))],
        consistency: Some(vec![Check::Delta(0), Check::Delta(2)]),
    }
}

#[test]
fn client_messages_round_trip() {
    let t = tables();
    let z = vec![0; layout(StructId::UserCmd).size];
    let mut c1 = State::zeroed(StructId::UserCmd);
    c1.set_u8("msec", 10).set_f32("forwardmove", 250.0);
    let mut c2 = c1.clone();
    c2.set_u8("msec", 11).set_f32("viewangles[1]", 90.0);
    let mut w = BitWriter::new(4096);
    put_clc(&mut w, &t, &Clc::Nop);
    put_clc(&mut w, &t, &Clc::StringCmd(Text::new(b"say hi")));
    w.write_byte(clc::MOVE as i32);
    for b in [0u8, 1, 1, 1] {
        w.write_byte(b as i32);
    }
    codec::write_usercmd(&mut w, &t, &mut NoEncoder, &z, &c1.bytes).unwrap();
    codec::write_usercmd(&mut w, &t, &mut NoEncoder, &c1.bytes, &c2.bytes).unwrap();
    let all = vec![
        Clc::Delta(7),
        Clc::FileConsistency { replies: vec![Reply::Hash { index: 0, value: 0xDEADBEEF }, Reply::Bounds { index: 2, bounds: [4; 24] }], unplaced: None },
        Clc::VoiceData { loopback: 1, frames: 2, size: 3, data: Some(vec![1, 2, 3]) },
        Clc::CvarValue(Text::new(b"25000")),
        Clc::CvarValue2 { request_id: 4, name: Text::new(b"rate"), value: Text::new(b"25000") },
        Clc::ResourceList { count: 1, resources: vec![clc::ClcResource { name: Text::new(b"tempdecal.wad"), kind: 3, index: 0, download_size: 10, flags: svc::RES_CUSTOM, md5: Some([5; 16]) }], stopped: false },
    ];
    for m in &all {
        put_clc(&mut w, &t, m);
    }
    let end = w.pos();
    let d = w.finish();
    let mut sv = ServerState::new(t.clone());
    sv.learn_resources(&resources());
    sv.begin();
    let mut r = BitReader::with_bits(&d, end);
    let (msgs, err, _) = sv.read_all(&mut r);
    assert_eq!(err, None);
    let Clc::Move(mv) = &msgs[2].msg else { panic!() };
    assert_eq!((mv.numbackup, mv.newcmds, mv.cmds.len()), (1, 1, 2));
    assert_eq!(mv.decoded[0][..], c1.bytes[..]);
    assert_eq!(State::from_bytes(StructId::UserCmd, &mv.decoded[1]).f32("viewangles[1]"), c2.f32("viewangles[1]"));
    assert_eq!(msgs[3..].iter().map(|m| &m.msg).collect::<Vec<_>>(), all.iter().collect::<Vec<_>>());
    let mut at = 0;
    for m in &msgs {
        assert_eq!(m.start, at);
        let mut w = BitWriter::new(1024);
        clc::write(&mut w, &t, &m.msg);
        let n = w.pos();
        assert_eq!(bits(&w.finish(), 0, n), bits(&d, m.start, m.end), "{}", m.msg.name());
        at = m.end;
    }
    assert!(end - at < 8);
}

#[test]
fn the_server_stops_at_a_second_move_and_at_unknown_ids() {
    let t = tables();
    let mut w = BitWriter::new(64);
    for _ in 0..2 {
        w.write_byte(clc::MOVE as i32);
        for b in [0, 0, 0, 0] {
            w.write_byte(b);
        }
    }
    let end = w.pos();
    let d = w.finish();
    let mut sv = ServerState::new(t.clone());
    sv.begin();
    let mut r = BitReader::with_bits(&d, end);
    assert!(matches!(sv.read(&mut r), Step::Msg(_)));
    assert_eq!(sv.read(&mut r), Step::End { ignored: 40 });
    // The next message may move again.
    sv.begin();
    let mut r = BitReader::with_bits(&d, end);
    assert!(matches!(sv.read(&mut r), Step::Msg(_)));

    for id in [0u8, 6, 11, 200] {
        let mut sv = ServerState::new(t.clone());
        let (_, err, _) = sv.read_all(&mut BitReader::new(&[id]));
        assert_eq!(err.unwrap().error, Error::Bad, "id {id}");
    }
    // 63 commands: the server drops the client.
    let mut sv = ServerState::new(t.clone());
    let (_, err, _) = sv.read_all(&mut BitReader::new(&[2, 0, 0, 31, 32]));
    assert!(matches!(err.unwrap().error, Error::Rejected(_)));
    // Consistency replies need the resource list.
    let mut sv = ServerState::new(t);
    let (_, err, _) = sv.read_all(&mut BitReader::new(&[7, 0]));
    assert!(matches!(err.unwrap().error, Error::NoContext(_)));
}

/// SV_ParseConsistencyResponse stops at an index it cannot place; the bits after it are read as
/// commands.
#[test]
fn a_consistency_reply_for_an_unchecked_resource_ends_the_list() {
    let t = tables();
    let mut w = BitWriter::new(64);
    w.write_byte(clc::FILECONSISTENCY as i32);
    w.write_bit(true);
    w.write_ubits(1, 12); // resource 1 is not RES_CHECKFILE
    w.write_ubits(clc::NOP as u32, 8);
    let end = w.pos();
    let d = w.finish();
    let mut sv = ServerState::new(t.clone());
    sv.learn_resources(&resources());
    let (msgs, err, _) = sv.read_all(&mut BitReader::with_bits(&d, end));
    assert_eq!(err, None);
    assert_eq!(msgs[0].msg, Clc::FileConsistency { replies: vec![], unplaced: Some(1) });
    assert_eq!(msgs[1].msg, Clc::Nop);
    let mut w = BitWriter::new(64);
    clc::write(&mut w, &t, &msgs[0].msg);
    assert_eq!(w.pos(), msgs[0].end);
}

#[test]
fn the_move_checksum_is_crc32_with_a_sequence_salt() {
    assert_eq!(clc::crc32(b"123456789"), 0xCBF4_3926, "the standard check value");
    let base: Vec<u8> = (0..70).collect();
    assert_eq!(clc::block_sequence_crc(&base, 5), clc::block_sequence_crc(&base[..60], 5), "60 bytes at most");
    assert_eq!(clc::block_sequence_crc(&base, -77), clc::block_sequence_crc(&base, 77));
    // The salt is 4 bytes of the table: for sequence 0, entry 0 (0x00000000) is all zeros.
    assert_eq!(clc::block_sequence_crc(b"ab", 0), clc::crc32(b"ab\0\0\0\0") as u8);
    // Sequence 1: bytes 1..5 of entries 0 and 1 (0x00000000, 0x77073096 little-endian).
    assert_eq!(clc::block_sequence_crc(b"ab", 1), clc::crc32(&[b'a', b'b', 0, 0, 0, 0x96]) as u8);
}
