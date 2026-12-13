// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: the synthetic game served to the headless probe (`csrs-probe`, S3's client-side code) over the
//! in-memory transport. The probe acknowledges every frame it decodes (`clc_delta`), so the server must keep its
//! frame history and delta against the frame the client really has; the probe's decoder refuses anything else.

mod common;

use common::{engine, map};
use csrs_delta::{NoEncoder, Tables};
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_game_synth::Synth;
use csrs_msg::svc::Svc;
use csrs_probe::{Command, Probe};

const DELTA_LST: &[u8] = include_bytes!("../../csrs-delta/tests/fixtures/synthetic-delta.lst");
const IN_FORWARD: u16 = 1 << 3;

#[test]
fn the_probe_joins_the_synthetic_game_and_follows_moving_entities_by_delta() {
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(4);
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let mut g = Synth::default();
    let lump = r#"{ "classname" "worldspawn" "message" "synthetic test map" }
{ "classname" "info_player_start" "origin" "0 0 40" "angles" "0 0 0" }
{ "classname" "func_door" "model" "*1" "speed" "100" "wait" "1" "lip" "8" "angles" "0 90 0" }"#;
    e.load_map(&mut g, "synth", &map(lump)).unwrap();
    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 };
    let mut clock = ManualClock(50.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut p = Probe::new("\\name\\probe\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1", tables, 77);
    for d in p.start() {
        tr.inbox.push_back((peer, d));
    }
    let mut door_positions = Vec::new();
    let mut player_positions = Vec::new();
    let mut worst = 0.0f32;
    let mut compared = 0;
    for frame in 0..500 {
        if p.active() {
            p.set_command(Command { msec: 10, forwardmove: if frame % 200 < 100 { 250.0 } else { 0.0 }, buttons: IN_FORWARD, ..Command::default() });
        }
        if let Some(d) = p.tick() {
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut g, &mut tr, f);
        }
        let before = p.log.len();
        for (_, d) in std::mem::take(&mut tr.outbox) {
            for reply in p.receive(&d) {
                tr.inbox.push_back((peer, reply));
            }
        }
        let fresh = p.log[before..].iter().any(|r| matches!(r.msg, Svc::PacketEntities(_)));
        if p.active() && fresh {
            compared += 1;
            let ents = p.entities();
            // What the probe decoded is the server's state at the frame it was sent, to the wire's precision
            // (`origin` is a 21-bit float scaled by 8 in this `delta.lst`).
            for x in &ents {
                let Some(r) = csrs_game::EntityStore::get(e.store(), x.number as usize) else { continue };
                for (a, b) in csrs_game::Record::origin(r).iter().zip(x.origin) {
                    worst = worst.max((a - b).abs());
                }
            }
            if let Some(door) = ents.iter().find(|x| x.number > 4) {
                door_positions.push(door.origin);
            }
            if let Some(pl) = ents.iter().find(|x| x.number == 1) {
                player_positions.push(pl.origin);
            }
        }
    }
    assert!(p.active(), "state {:?}; sent {:?}; seen {:?}", p.state(), p.sent_commands, p.names());
    assert_eq!(&p.sent_commands[..4], ["new", "sendres 1", "spawn 1", "begin"]);
    assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
    assert_eq!(p.refused, 0);
    assert_eq!(net.dropped_packets, 0);
    // Deltas: once the probe acknowledges frames, packet entities and client data come as deltas, all applied.
    let mut full = 0;
    let mut delta = 0;
    for r in &p.log {
        if let Svc::PacketEntities(pe) = &r.msg {
            assert!(pe.applied, "a frame the client could not apply at sequence {}", r.sequence);
            if pe.delta_from.is_some() {
                delta += 1;
            } else {
                full += 1;
            }
        }
    }
    assert!(full >= 1 && delta > 100, "full {full}, delta {delta}");
    let cd_delta = p.log.iter().filter(|r| matches!(&r.msg, Svc::ClientData(Some(c)) if c.delta_sequence.is_some())).count();
    assert!(cd_delta > 100, "{cd_delta}");
    // The game's moving entities are seen moving: the door opens at 2 s, the player walks while the probe holds
    // forward.
    let first = door_positions.first().copied().expect("door seen");
    let moved = door_positions.iter().any(|o| o != &first);
    assert!(moved, "the door never moved: {first:?}");
    // The player is seen leaving its spawn point (it falls: the test map has no player clip hull, so walking is
    // checked on a real map, over the WebSocket host).
    let spawn = player_positions[0];
    assert!(player_positions.iter().any(|o| o != &spawn));
    assert!(compared > 100, "{compared}");
    assert!(worst <= 0.125, "decoded origins differ from the server's by up to {worst}");
    // The probe received the server's own name for the map and its title.
    let sd = p.log.iter().find_map(|r| if let Svc::ServerData(d) = &r.msg { Some(d.clone()) } else { None }).unwrap();
    assert_eq!(sd.map.bytes, b"synth");
    assert_eq!(sd.title.bytes, b"synthetic test map");
    // The game's light styles arrive with the server data (style 0, the normal light, is what keeps lightmaps from
    // drawing black), and placing the player with `fixangle` 1 sends its facing exactly once (`svc_setangle`).
    let styles: Vec<(u8, Vec<u8>)> =
        p.log.iter().filter_map(|r| if let Svc::LightStyle { style, pattern, .. } = &r.msg { Some((*style, pattern.bytes.clone())) } else { None }).collect();
    assert_eq!(styles.len(), csrs_game_synth::LIGHT_STYLES.len());
    assert!(styles.contains(&(0, b"m".to_vec())));
    assert_eq!(p.log.iter().filter(|r| matches!(r.msg, Svc::SetAngle(_))).count(), 1);
}
