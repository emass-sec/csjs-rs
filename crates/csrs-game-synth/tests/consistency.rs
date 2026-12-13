// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: file consistency end to end. The synthetic game forces a sound (exact file) and the player model
//! (inside a box), the engine sends the list after the resource list, and the headless probe answers before
//! `spawn` as the C client does. An honest answer is accepted; a different file is refused through the game's
//! `InconsistentFile`, whose message reaches the client before the disconnect; `mp_consistency 0` sends no list.

mod common;

use common::{engine, map};
use csrs_delta::{NoEncoder, Tables};
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_engine::MemResources;
use csrs_game::{ClientId, ForceType};
use csrs_game_synth::{Synth, PLAYER_MODEL};
use csrs_msg::svc::Svc;
use csrs_probe::Probe;

const DELTA_LST: &[u8] = include_bytes!("../../csrs-delta/tests/fixtures/synthetic-delta.lst");
const SOUND: &str = "doors/doormove1.wav";

struct Run {
    probe: Probe,
    awaiting: bool,
    dropped: bool,
}

fn run(probe_file: &'static [u8], consistency: bool) -> Run {
    let tables = Tables::from_delta_lst(DELTA_LST).unwrap();
    let mut e = engine(4);
    let mut files = MemResources::default();
    files.files.insert(format!("sound/{SOUND}"), b"the server's copy".to_vec());
    files.files.insert("sound/materials.txt".into(), b"C concrete\n".to_vec());
    e.set_resources(Box::new(files));
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    if !consistency {
        e.set_cvar("mp_consistency", "0");
    }
    let mut g = Synth::default();
    g.forced = vec![
        (ForceType::ExactFile, None, None, SOUND.into()),
        (ForceType::ModelSpecifyBounds, Some([-32.0, -32.0, -40.0]), Some([32.0, 32.0, 40.0]), PLAYER_MODEL.into()),
    ];
    let lump = r#"{ "classname" "worldspawn" }
{ "classname" "info_player_start" "origin" "0 0 40" "angles" "0 0 0" }"#;
    e.load_map(&mut g, "synth", &map(lump)).unwrap();
    assert_eq!(e.num_consistency(), 2, "both forced files are precached resources");
    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 3, addr: [10, 0, 0, 3], port: 27005 };
    let mut clock = ManualClock(5.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut p = Probe::new("\\name\\probe\\rate\\100000\\cl_updaterate\\60", tables, 11);
    p.set_files(Box::new(move |path| (path == format!("sound/{SOUND}")).then(|| probe_file.to_vec())));
    for d in p.start() {
        tr.inbox.push_back((peer, d));
    }
    for _ in 0..200 {
        if let Some(d) = p.tick() {
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.01);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut g, &mut tr, f);
        }
        for (_, d) in std::mem::take(&mut tr.outbox) {
            for r in p.receive(&d) {
                tr.inbox.push_back((peer, r));
            }
        }
    }
    let dropped = p.log.iter().any(|r| matches!(r.msg, Svc::Disconnect));
    Run { awaiting: e.awaiting_consistency(ClientId(0)), probe: p, dropped }
}

#[test]
fn an_honest_answer_is_accepted() {
    let r = run(b"the server's copy", true);
    assert!(r.probe.active() && !r.dropped);
    assert_eq!(&r.probe.sent_commands[..4], ["new", "sendres 1", "fileconsistency 2", "spawn 1"]);
    assert!(!r.awaiting, "the answer was checked and cleared the flag");
    let list = r.probe.log.iter().find_map(|m| if let Svc::ResourceList(l) = &m.msg { Some(l.clone()) } else { None }).unwrap();
    assert_eq!(list.checked().len(), 2);
    // The model carries its box (type 2, then mins and maxs) in the resource's reserved bytes; the sound none.
    let model = list.resources.iter().find(|r| r.name.bytes == PLAYER_MODEL.as_bytes()).unwrap();
    let b = model.reserved.expect("the box travels with the resource");
    assert_eq!(b[0], 2);
    assert_eq!(f32::from_le_bytes(b[1..5].try_into().unwrap()), -32.0);
    assert_eq!(f32::from_le_bytes(b[21..25].try_into().unwrap()), 40.0);
    assert!(list.resources.iter().find(|r| r.name.bytes == SOUND.as_bytes()).unwrap().reserved.is_none());
}

#[test]
fn a_different_file_is_refused_with_the_games_message() {
    let r = run(b"a modified copy", true);
    assert!(r.dropped, "commands {:?}", r.probe.sent_commands);
    let printed = r.probe.log.iter().any(|m| matches!(&m.msg, Svc::Print(t) if String::from_utf8_lossy(&t.bytes).contains("enforcing file consistency for doors/doormove1.wav")));
    assert!(printed, "the game's message reaches the client before the disconnect");
}

#[test]
fn no_list_when_consistency_is_off() {
    let r = run(b"a modified copy", false);
    assert!(r.probe.active() && !r.dropped);
    let list = r.probe.log.iter().find_map(|m| if let Svc::ResourceList(l) = &m.msg { Some(l.clone()) } else { None }).unwrap();
    assert!(list.consistency.is_none());
    assert!(!r.probe.sent_commands.iter().any(|c| c.starts_with("fileconsistency")));
}

/// A studio file with one body part holding one model of these vertices, and no bones or sequences.
fn vertices_model(verts: &[[f32; 3]]) -> Vec<u8> {
    let mut b = vec![0u8; 244];
    b[..4].copy_from_slice(b"IDST");
    b[4..8].copy_from_slice(&10i32.to_le_bytes());
    let put = |b: &mut Vec<u8>, at: usize, v: usize| b[at..at + 4].copy_from_slice(&(v as i32).to_le_bytes());
    let (part, model, vert) = (244, 244 + 76, 244 + 76 + 112);
    b.resize(vert, 0);
    for v in verts {
        for x in v {
            b.extend_from_slice(&x.to_le_bytes());
        }
    }
    put(&mut b, 204, 1);
    put(&mut b, 208, part);
    put(&mut b, part + 64, 1);
    put(&mut b, part + 72, model);
    put(&mut b, model + 80, verts.len());
    put(&mut b, model + 88, vert);
    b
}

fn load_same_bounds(model: Option<Vec<u8>>) -> Result<csrs_engine::Engine<csrs_game::NativeStore>, csrs_engine::LoadError> {
    let mut e = engine(4);
    let mut files = MemResources::default();
    files.files.insert("sound/materials.txt".into(), b"C concrete\n".to_vec());
    if let Some(m) = model {
        files.files.insert(PLAYER_MODEL.into(), m);
    }
    e.set_resources(Box::new(files));
    let mut g = Synth::default();
    g.forced = vec![(ForceType::ModelSameBounds, None, None, PLAYER_MODEL.into())];
    let lump = r#"{ "classname" "worldspawn" }
{ "classname" "info_player_start" "origin" "0 0 40" }"#;
    e.load_map(&mut g, "synth", &map(lump))?;
    Ok(e)
}

#[test]
fn a_same_bounds_model_carries_the_servers_own_studio_box() {
    // S4 task 6a: `Mod_GetStudioBounds` on the server's copy (`sv_custom.c:223-229`), type 1 in the reserved bytes.
    let e = load_same_bounds(Some(vertices_model(&[[-16.0, -8.0, -36.0], [16.0, 8.0, 36.0], [4.0, 0.0, 0.0]]))).unwrap();
    assert_eq!(e.num_consistency(), 1);
    let list = e.resource_list_for_reader();
    let model = list.resources.iter().find(|r| r.name.bytes == PLAYER_MODEL.as_bytes()).unwrap();
    let b = model.reserved.expect("the box travels with the resource");
    let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    assert_eq!(b[0], 1);
    assert_eq!([f(1), f(5), f(9), f(13), f(17), f(21)], [-16.0, -8.0, -36.0, 16.0, 8.0, 36.0]);
}

#[test]
fn a_same_bounds_model_without_bounds_stops_the_load_as_host_error() {
    match load_same_bounds(None) {
        Err(csrs_engine::LoadError::Consistency(m)) => assert_eq!(m, format!("couldn't get bounds for {PLAYER_MODEL}")),
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("the load went on without the model's bounds"),
    }
    assert!(matches!(load_same_bounds(Some(b"not a model".to_vec())), Err(csrs_engine::LoadError::Consistency(_))));
}
