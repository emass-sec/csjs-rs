// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R9: the review's mixed-world spike (section 10.3), limited as the owner asked (no C++ layout layer). ReGameDLL
//! is hosted as in `objectives.rs`; a counter-terrorist throws a high-explosive grenade at a terrorist placed 200 units
//! away. With `CSRS_SPIKE_NATIVE=1`, the engine first makes one entity through the native interface beside the
//! terrorist: solid, damageable, 100 health, and no C++ object behind its edict, which is what a Rust entity in a mixed
//! world would be; with `=2` the same entity not solid, so that no trace can hit it. The run prints what the game did: the terrorist's health, the native entity's health, and how many
//! times the game's blast walked the sphere (`pfnFindEntityInSphere`) against the entities the engine finds in it.
//! A spike, not a regression test: ignored unless run by name (`experiments/mixed-grenade-spike/README.md`).
//!
//! Inputs: `CSRS_GAMEDLL`, `GAME_DATA` (as M1). i686 Linux only; its own process (one hosting per process).

#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::path::PathBuf;

use csrs_delta::encoders::ReGame;
use csrs_delta::table::Tables;
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_engine::Resources;
use csrs_engine::{Engine, Settings};
use csrs_game::{Context, EntityStore, MoveType, Query, Record, Solid, StringStore};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;
use csrs_probe::{Command, Probe};

const IN_ATTACK: u16 = 1;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

fn aim(eye: [f32; 3], at: [f32; 3]) -> [f32; 3] {
    let (dx, dy, dz) = (at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]);
    [-dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees(), dy.atan2(dx).to_degrees(), 0.0]
}

#[test]
#[ignore = "S4-R R9 spike: run by name, see experiments/mixed-grenade-spike/README.md"]
fn a_grenade_beside_an_entity_without_a_cpp_object() {
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    // 1: the native entity solid, as a Rust player or crate would be; 2: not solid, so that no trace can hit it.
    let variant = std::env::var("CSRS_SPIKE_NATIVE").unwrap_or_default();
    let native = variant == "1" || variant == "2";
    let find_slot = csrs_abi::names::ENGINE_FUNCS.iter().position(|n| *n == "pfnFindEntityInSphere").expect("slot name");
    let res = DirResources::open(&data).expect("game data");
    let tables = Tables::from_delta_lst(&res.load("delta.lst").expect("delta.lst")).expect("delta.lst parses");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, 1 << 16).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config::default()).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, 7);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_bones(game.bones().expect("ReGameDLL exports Server_GetBlendingInterface"));
    e.set_resources(Box::new(res));
    e.set_delta(tables.clone(), Box::new(ReGame::new(-1)));
    e.init(&mut game);
    for (k, v) in [("mp_freezetime", "0"), ("mp_startmoney", "16000"), ("mp_logdetail", "3"), ("mp_friendlyfire", "1")] {
        e.set_cvar(k, v);
    }
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peers = [Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 }, Peer { id: 10, addr: [10, 0, 0, 10], port: 27005 }];
    let mut probes: Vec<Probe> = ["target", "thrower"]
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let mut p = Probe::new(&format!("\\name\\{n}\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1"), tables.clone(), 91 + k as i32);
            let files = DirResources::open(&data).expect("game data");
            p.set_files(Box::new(move |path| files.load(path)));
            p
        })
        .collect();
    for (p, peer) in probes.iter_mut().zip(peers) {
        for d in p.start() {
            tr.inbox.push_back((peer, d));
        }
    }
    let mut clock = ManualClock(50.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let (target, thrower) = (1usize, 2usize);
    let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
    let eye = |e: &Engine<CEdictStore>, i: usize| {
        let r = e.store().get(i).unwrap();
        [r.origin()[0] + r.view_ofs()[0], r.origin()[1] + r.view_ofs()[1], r.origin()[2] + r.view_ofs()[2]]
    };
    let mut log: Vec<String> = Vec::new();
    let (mut joined, mut start, mut native_at) = ([false; 2], None::<u32>, None::<usize>);
    // The grenade in flight: its slot and origin, and what the engine finds in the sphere the game's blast will walk:
    // 350 units (3.5 times the damage of 100, `basemonster.cpp:555-556`) around its origin raised 1 (`combat.cpp:258`).
    let (mut grenade, mut in_sphere): (Option<(usize, [f32; 3])>, Vec<usize>) = (None, Vec::new());
    let mut exploded: Option<(u32, u64, Vec<usize>, usize)> = None;
    let mut health_before = None;
    for frame in 0..6_000u32 {
        for (k, p) in probes.iter_mut().enumerate() {
            if p.active() && !joined[k] {
                p.queue_command(if k == 0 { "jointeam 1" } else { "jointeam 2" });
                p.queue_command("joinclass 1");
                joined[k] = true;
            }
        }
        if start.is_none() && log.iter().any(|m| m.contains("Game_Commencing")) && alive(&e, target) && alive(&e, thrower) {
            start = Some(frame + 400);
        }
        let mut cmds = [Command { msec: 10, ..Command::default() }, Command { msec: 10, ..Command::default() }];
        if let Some(t) = start.and_then(|s| frame.checked_sub(s)) {
            if t == 100 {
                probes[1].queue_command("hegren");
            }
            if t == 150 {
                let d = e.store().get(thrower).unwrap().origin();
                let s = e.store().get(target).unwrap().origin();
                let (dx, dy) = (s[0] - d[0], s[1] - d[1]);
                let l = (dx * dx + dy * dy).sqrt();
                let at = [d[0] + dx / l * 200.0, d[1] + dy / l * 200.0, d[2] + 1.0];
                assert!(e.place_entity(target, at));
                if native {
                    // Beside the target, 40 units to its side across the line of the throw, not in the way.
                    let side = [at[0] - dy / l * 40.0, at[1] + dx / l * 40.0, at[2]];
                    native_at = Some(e.with_native(|cx| {
                        let n = cx.create().expect("a free edict");
                        let name = cx.alloc_string("native_target");
                        let r = cx.ent_mut(n).unwrap();
                        r.set_classname(name);
                        r.set_solid(if variant == "1" { Solid::BBOX } else { Solid::NOT });
                        r.set_movetype(MoveType::NONE);
                        r.set_takedamage(1.0);
                        r.set_health(100.0);
                        cx.set_size(n, [-16.0, -16.0, -36.0], [16.0, 16.0, 36.0]);
                        cx.set_origin(n, side);
                        usize::from(n.index())
                    }));
                }
            }
            if t == 200 {
                probes[1].queue_command("weapon_hegrenade");
            }
            if (300..400).contains(&t) && alive(&e, target) {
                let s = e.store().get(target).unwrap().origin();
                let buttons = if t < 350 { IN_ATTACK } else { 0 };
                cmds[1] = Command { msec: 10, viewangles: aim(eye(&e, thrower), [s[0], s[1], s[2] - 36.0]), buttons, ..Command::default() };
            }
            if t == 340 {
                health_before = e.store().get(target).map(|r| r.health());
            }
        }
        for (p, c) in probes.iter_mut().zip(cmds) {
            if p.active() {
                p.set_command(c);
            }
        }
        for (p, peer) in probes.iter_mut().zip(peers) {
            if let Some(d) = p.tick() {
                tr.inbox.push_back((peer, d));
            }
        }
        let calls_before = report::snapshot().calls[find_slot];
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut game, &mut tr, f);
        }
        let calls = report::snapshot().calls[find_slot] - calls_before;
        log.extend(e.take_messages());
        // The high-explosive grenade: found by its world model; gone (or no longer that model) when it went off.
        let now = (1..max_edicts).find(|&i| e.store().get(i).is_some_and(|r| e.store().string(r.model()).ends_with("w_hegrenade.mdl")));
        match (grenade, now) {
            (_, Some(i)) => {
                let o = e.store().get(i).unwrap().origin();
                grenade = Some((i, o));
                in_sphere = e.with_native(|cx| {
                    let mut v = Vec::new();
                    let mut at = None;
                    while let Some(x) = cx.find_in_sphere(at, [o[0], o[1], o[2] + 1.0], 350.0) {
                        v.push(usize::from(x.index()));
                        at = Some(x);
                    }
                    v
                });
            }
            (Some((i, _)), None) if exploded.is_none() => exploded = Some((frame, calls, in_sphere.clone(), i)),
            _ => {}
        }
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = peers.iter().position(|p| p.id == to.id).expect("a known peer");
            for reply in probes[k].receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
        if exploded.as_ref().is_some_and(|x| frame > x.0 + 100) {
            break;
        }
    }
    let r = report::snapshot();
    let hits: Vec<&String> = log.iter().filter(|m| m.contains("attacked") || m.contains("killed")).collect();
    eprintln!("spike: native entity {}", native_at.map_or("none".into(), |i| format!("at slot {i}")));
    eprintln!("spike: the terrorist's health before the throw {health_before:?}, after {:?}", e.store().get(target).map(|r| r.health()));
    if let Some(i) = native_at {
        eprintln!("spike: the native entity's health after {:?}", e.store().get(i).map(|r| r.health()));
    }
    eprintln!("spike: exploded (frame, pfnFindEntityInSphere calls in that frame, slots in its sphere the frame before, the grenade's slot) {exploded:?}");
    eprintln!("spike: game log hits {hits:#?}");
    eprintln!("spike: panics {:?}; unsupported {}; refused {}", r.panics, r.unsupported.iter().sum::<u64>(), r.refused.iter().sum::<u64>());
    assert!(exploded.is_some(), "the grenade never went off");
}
