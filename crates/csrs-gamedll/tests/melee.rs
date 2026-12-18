// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 M3, the second manual playtest's stop: the server stopped 20 to 30 seconds into each session at
//! `pfnTraceHull` (engine slot 34). A knife swing traces a line 48 units ahead and, when the line hits nothing, a hull
//! (`CKnife::Swing` and `Stab`, `dlls/wpn_shared/wpn_knife.cpp:280-296`, `:492`): swinging at the air stops a server
//! without it. The playtest's terrorist carried the bomb; in its third session it planted the bomb, then swung.
//!
//! Two of S3's headless clients on de_dust2, a terrorist ("cutter") and a counter-terrorist ("target"), as one
//! session:
//! 1. the terrorist takes its knife and swings at the sky, with the primary attack and then the secondary;
//! 2. the counter-terrorist is placed in front of it and the terrorist knifes it (the game logs the hit `with "knife"`);
//! 3. the terrorist is placed in bomb site B, plants the bomb, takes the knife again and swings at the air while
//!    walking away (the third session's sequence);
//! 4. the bomb explodes and fires its target, which breaks the site's five crates (`func_breakable`, trigger only,
//!    `tgt_b`, each with an explosion); site A's five stay; the next round restores them.
//!
//! The checks: the hull traces were asked and answered; each step's game log line; the adapter refused and lacked
//! nothing; no failed world query.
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
use csrs_game::{EntityStore, Record, StringStore};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;
use csrs_probe::{Command, Probe};

const IN_ATTACK: u16 = 1;
const IN_ATTACK2: u16 = 1 << 11;
const TRACE_HULL: usize = 34;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The box of each `func_bomb_target` (its brush model's mins and maxs, from the BSP's model lump).
fn bomb_sites(bsp: &[u8]) -> Vec<([f32; 3], [f32; 3])> {
    let word = |at: usize| u32::from_le_bytes(bsp[at..at + 4].try_into().unwrap()) as usize;
    let float = |at: usize| f32::from_le_bytes(bsp[at..at + 4].try_into().unwrap());
    let (ofs, len) = (word(4), word(8));
    let ents = csrs_bsp::entities::spawn_pairs(&bsp[ofs..ofs + len]).expect("entity lump");
    let models = word(4 + 14 * 8);
    ents.iter()
        .filter(|p| p.iter().any(|(k, v)| k == b"classname" && v == b"func_bomb_target"))
        .filter_map(|p| p.iter().find(|(k, _)| k == b"model"))
        .map(|(_, v)| {
            let n: usize = std::str::from_utf8(&v[1..]).unwrap().parse().unwrap();
            let m = models + n * 64;
            ([float(m), float(m + 4), float(m + 8)], [float(m + 12), float(m + 16), float(m + 20)])
        })
        .collect()
}

fn aim(eye: [f32; 3], at: [f32; 3]) -> [f32; 3] {
    let (dx, dy, dz) = (at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]);
    [-dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees(), dy.atan2(dx).to_degrees(), 0.0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Join,
    Air,
    Hit,
    PlantAndSwing,
    Explode,
    Restart,
    Done,
}

#[test]
fn knife_swings_at_the_air_and_after_a_plant_and_the_bomb_breaks_the_crates() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("melee");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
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
    for (k, v) in [("mp_freezetime", "0"), ("mp_c4timer", "10"), ("mp_logdetail", "3")] {
        e.set_cvar(k, v);
    }
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    let site_b = bomb_sites(&bsp)[0];
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peers = [Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 }, Peer { id: 10, addr: [10, 0, 0, 10], port: 27005 }];
    let mut probes: Vec<Probe> = ["cutter", "target"]
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let mut p = Probe::new(&format!("\\name\\{n}\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1"), tables.clone(), 61 + k as i32);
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
    let (cutter, target) = (1usize, 2usize);
    let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
    // The crates still standing, by site. A broken crate stays in the world, drawn no more and not solid, so that the
    // next round can restore it (`CBreakable::Die`, `func_break.cpp`; `EF_NODRAW` 128, `SOLID_NOT` 0); a freed slot
    // keeps its record, so only slots in use count.
    let crates = |e: &Engine<CEdictStore>, site: &str| {
        (1..max_edicts)
            .filter(|&i| e.entity_at(i as u16).is_some())
            .filter_map(|i| e.store().get(i))
            .filter(|r| e.store().string(r.classname()) == "func_breakable" && e.store().string(r.targetname()) == site)
            .filter(|r| r.effects() & 128 == 0 && r.solid().0 != 0)
            .count()
    };
    let mut log: Vec<(u32, String)> = Vec::new();
    let logged = |log: &[(u32, String)], since: u32, s: &str| log.iter().any(|(f, m)| *f >= since && m.contains(s));
    let mut joined = [false; 2];
    let mut step = Step::Join;
    let mut mark = 0u32;
    let mut commenced: Option<u32> = None;
    let mut reached: Vec<(Step, u32)> = Vec::new();
    // TraceHull calls made during each step.
    let mut hulls: Vec<(Step, u64)> = Vec::new();
    let mut hulls_at_mark = 0u64;
    let mut crates_before = (0, 0);
    let mut crates_broken = (0, 0);
    for frame in 0..20_000u32 {
        for (k, p) in probes.iter_mut().enumerate() {
            if p.active() && !joined[k] {
                p.queue_command(if k == 0 { "jointeam 1" } else { "jointeam 2" });
                p.queue_command("joinclass 1");
                joined[k] = true;
            }
        }
        if commenced.is_none() && logged(&log, 0, "Game_Commencing") {
            commenced = Some(frame);
        }
        let mut cmds = [Command { msec: 10, ..Command::default() }, Command { msec: 10, ..Command::default() }];
        let both = alive(&e, cutter) && alive(&e, target);
        let t = frame.saturating_sub(mark);
        let mut next: Option<Step> = None;
        match step {
            Step::Join if commenced.is_some_and(|c| frame > c + 400) && both => {
                crates_before = (crates(&e, "tgt_a"), crates(&e, "tgt_b"));
                next = Some(Step::Air);
            }
            Step::Air => {
                if t == 10 {
                    probes[0].queue_command("weapon_knife");
                }
                // Looking straight up (the terrorist spawn is under the open sky): the line hits nothing.
                let buttons = match t {
                    100..=200 => IN_ATTACK,
                    250..=350 => IN_ATTACK2,
                    _ => 0,
                };
                cmds[0] = Command { msec: 10, viewangles: [-89.0, 0.0, 0.0], buttons, ..Command::default() };
                if t > 450 {
                    next = Some(Step::Hit);
                }
            }
            Step::Hit => {
                let c = e.store().get(cutter).unwrap().origin();
                if t == 10 {
                    assert!(e.place_entity(target, [c[0] + 40.0, c[1], c[2] + 1.0]));
                }
                if t > 60 && alive(&e, target) {
                    let g = e.store().get(target).unwrap().origin();
                    let eye = [c[0], c[1], c[2] + 17.0];
                    let buttons = if (100..=300).contains(&t) { IN_ATTACK } else { 0 };
                    cmds[0] = Command { msec: 10, viewangles: aim(eye, [g[0], g[1], g[2] + 10.0]), buttons, ..Command::default() };
                }
                if t > 400 {
                    // The next round (if the knife killed the target), or the same one: both alive again.
                    if both {
                        next = Some(Step::PlantAndSwing);
                    } else if t > 1500 {
                        break;
                    }
                }
            }
            Step::PlantAndSwing => {
                if t == 20 {
                    let (lo, hi) = site_b;
                    assert!(e.place_entity(cutter, [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, lo[2] + 40.0]));
                    // The counter-terrorist out of the way, back at its spawn's side of the map.
                    let g = e.store().get(target).unwrap().origin();
                    let _ = e.place_entity(target, [g[0] + 600.0, g[1], g[2] + 1.0]);
                }
                if t == 80 {
                    probes[0].queue_command("weapon_c4");
                }
                let planted = log.iter().find(|(f, m)| *f >= mark && m.contains("Planted_The_Bomb")).map(|(f, _)| *f);
                match planted {
                    None if t > 180 => cmds[0] = Command { msec: 10, viewangles: [60.0, 0.0, 0.0], buttons: IN_ATTACK, ..Command::default() },
                    None if t > 1200 => break,
                    None => {}
                    Some(p) => {
                        let since = frame - p;
                        if since == 50 {
                            probes[0].queue_command("weapon_knife");
                        }
                        // Swinging at the sky while walking towards the site's middle line.
                        if (150..=350).contains(&since) {
                            let buttons = if since < 250 { IN_ATTACK } else { IN_ATTACK2 };
                            cmds[0] = Command { msec: 10, viewangles: [-89.0, 90.0, 0.0], forwardmove: 0.0, sidemove: 250.0, buttons, ..Command::default() };
                        }
                        if since > 360 {
                            next = Some(Step::Explode);
                        }
                    }
                }
            }
            Step::Explode => {
                if logged(&log, mark, "Target_Bombed") && t > 300 {
                    crates_broken = (crates(&e, "tgt_a"), crates(&e, "tgt_b"));
                    next = Some(Step::Restart);
                } else if t > 2000 {
                    break;
                }
            }
            Step::Restart => {
                // The next round restores the broken crates (`CBreakable::Restart`).
                let started = log.iter().position(|(f, m)| *f >= mark && m.contains("Round_Start"));
                if started.is_some() && t > 100 + log[started.unwrap()].0.saturating_sub(mark) {
                    next = Some(Step::Done);
                } else if t > 1500 {
                    break;
                }
            }
            Step::Done => break,
            _ => {}
        }
        if let Some(n) = next {
            let calls = report::snapshot().calls[TRACE_HULL];
            if step != Step::Join {
                hulls.push((step, calls - hulls_at_mark));
            }
            hulls_at_mark = calls;
            reached.push((step, frame));
            step = n;
            mark = frame;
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
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut game, &mut tr, f);
        }
        for m in e.take_messages() {
            log.push((frame, m));
        }
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = peers.iter().position(|p| p.id == to.id).expect("a known peer");
            for reply in probes[k].receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
    }
    let r = report::snapshot();
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    let game_log: Vec<&String> = log.iter().map(|(_, m)| m).filter(|m| m.contains("triggered") || m.contains("attacked") || m.contains("killed") || m.contains("Error")).collect();
    let crates_after = (crates(&e, "tgt_a"), crates(&e, "tgt_b"));
    eprintln!("melee: reached {reached:?}, now {step:?}; TraceHull calls by step {hulls:?}");
    eprintln!("melee: crates standing (site A, site B) before {crates_before:?}, after the explosion {crates_broken:?}, next round {crates_after:?}");
    eprintln!("melee: game log {game_log:#?}");
    eprintln!("melee: unsupported {unsupported:?}, world errors {:?}", e.world_errors());
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments {:?}", r.notes);
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert_eq!(step, Step::Done, "stopped at {step:?}: reached {reached:?}");
    let in_step = |s: Step| hulls.iter().find(|(x, _)| *x == s).map_or(0, |&(_, n)| n);
    assert!(in_step(Step::Air) > 0, "swinging at the sky asked no hull trace: {hulls:?}");
    assert!(in_step(Step::PlantAndSwing) > 0, "swinging after the plant asked no hull trace: {hulls:?}");
    let texts: Vec<&str> = log.iter().map(|(_, m)| m.as_str()).collect();
    assert!(texts.iter().any(|m| m.contains("attacked \"target") && m.contains("with \"knife\"")), "the knife hit nobody");
    for s in ["Planted_The_Bomb", "Target_Bombed"] {
        assert!(texts.iter().any(|m| m.contains(s)), "no {s} in the game log");
    }
    assert_eq!(crates_before, (5, 5), "de_dust2 has five crates at each site");
    assert_eq!(crates_broken, (5, 0), "the bomb at site B broke its five crates and none at A");
    assert_eq!(crates_after, (5, 5), "the next round restored them");
    for p in &probes {
        assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
    }
}
