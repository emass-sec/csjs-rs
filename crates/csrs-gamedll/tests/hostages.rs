// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6e: hostages. ReGameDLL hosted by the Rust engine on `cs_office` (four `hostage_entity`, two
//! `func_hostage_rescue`), with two of S3's headless clients, a terrorist and a counter-terrorist, and the default
//! `hostage_ai_enable 0` (the classic hostages, `dlls/hostage/hostage.cpp`, as the CSJS server runs them):
//! 1. the counter-terrorist is placed in front of a hostage, looks at it and holds `+use` (`CHostage::Use`: it follows;
//!    `Touched_A_Hostage`);
//! 2. it walks away for three seconds, and the hostage must follow (its own navigation: `CLocalNav`, monster hull
//!    traces, `hostage_localnav.cpp`);
//! 3. the counter-terrorist and the following hostage are placed in a rescue zone, 120 units apart (an operator's move,
//!    as the objectives test places the bomber); the hostage walks to its leader and is rescued (`Rescued_A_Hostage`);
//! 4. the terrorist is placed in front of another hostage and shoots it until it dies (`Killed_A_Hostage`).
//!
//! The checks: each step's game log line; the following hostage moved; no unsupported or refused call (a fail-stop
//! ends the test with the slot's name), no bad argument, no world error.
//!
//! Inputs: `CSRS_GAMEDLL`, `GAME_DATA` (as M1), and `CSRS_FS_STDIO` (the `csrs-fs-stdio` library, optional: the game's
//! file system, which the classic hostages do not use). With `CSRS_HOSTAGE_AI=1` the game's improved hostages run instead
//! (`hostage_ai_enable 1`), and with `CSRS_BOT_DATA` (S4 task 9: the private profile folder with their models, voices and
//! the pinned `cs_office.nav`) the test also checks that they did. i686 Linux only; its own process.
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
const IN_FORWARD: u16 = 1 << 3;
const IN_USE: u16 = 1 << 5;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The box of each brush entity of `classname` (its model's mins and maxs, from the BSP's model lump).
fn brush_boxes(bsp: &[u8], classname: &[u8]) -> Vec<([f32; 3], [f32; 3])> {
    let word = |at: usize| u32::from_le_bytes(bsp[at..at + 4].try_into().unwrap()) as usize;
    let float = |at: usize| f32::from_le_bytes(bsp[at..at + 4].try_into().unwrap());
    let (ofs, len) = (word(4), word(8));
    let ents = csrs_bsp::entities::spawn_pairs(&bsp[ofs..ofs + len]).expect("entity lump");
    let models = word(4 + 14 * 8);
    ents.iter()
        .filter(|p| p.iter().any(|(k, v)| k == b"classname" && v == classname))
        .filter_map(|p| p.iter().find(|(k, _)| k == b"model"))
        .map(|(_, v)| {
            let n: usize = std::str::from_utf8(&v[1..]).unwrap().parse().unwrap();
            let m = models + n * 64;
            ([float(m), float(m + 4), float(m + 8)], [float(m + 12), float(m + 16), float(m + 20)])
        })
        .collect()
}

/// The view angles from `eye` to `at`.
fn aim(eye: [f32; 3], at: [f32; 3]) -> [f32; 3] {
    let (dx, dy, dz) = (at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]);
    [-dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees(), dy.atan2(dx).to_degrees(), 0.0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Join,
    Use,
    Follow,
    Rescue,
    Kill,
    Done,
}

#[test]
fn hostages_follow_are_rescued_and_can_be_killed() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("hostages");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    // `CSRS_BOT_DATA` (S4 task 9): a private profile folder over the game data (`configs/README.md`): the improved
    // hostages' models and voices and the pinned `cs_office.nav`, without which they walk the classic way.
    let profile = env_path("CSRS_BOT_DATA");
    let mut res = DirResources::open(&data).expect("game data");
    if let Some(p) = &profile {
        res = res.with_game_dir(p);
    }
    let tables = Tables::from_delta_lst(&res.load("delta.lst").expect("delta.lst")).expect("delta.lst parses");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, 1 << 16).unwrap();
    let config = Config { filesystem: env_path("CSRS_FS_STDIO"), call_log: profile.is_some(), ..Config::default() };
    let mut game = CGame::open(&lib, &mut store, config).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, 7);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_bones(game.bones().expect("ReGameDLL exports Server_GetBlendingInterface"));
    e.set_resources(Box::new(res));
    e.set_delta(tables.clone(), Box::new(ReGame::new(-1)));
    e.init(&mut game);
    for (k, v) in [("mp_freezetime", "0"), ("mp_startmoney", "16000"), ("mp_logdetail", "3"), ("mp_roundtime", "5")] {
        e.set_cvar(k, v);
    }
    // `CSRS_HOSTAGE_AI=1`: the game's other hostages (`hostage_ai_enable 1`: its file system and voice lengths; without
    // a navigation mesh they still walk the classic way, `player.cpp:4313`).
    // Set and not empty (the suite passes it empty for the classic run).
    let ai = std::env::var_os("CSRS_HOSTAGE_AI").is_some_and(|v| !v.is_empty());
    if ai {
        e.set_cvar("hostage_ai_enable", "1");
    }
    let bsp = std::fs::read(data.join("cstrike/maps/cs_office.bsp")).expect("cs_office");
    let rescue = brush_boxes(&bsp, b"func_hostage_rescue");
    assert!(!rescue.is_empty(), "cs_office has rescue zones");
    e.load_map(&mut game, "cs_office", &bsp).expect("load cs_office");

    let hostages: Vec<usize> = (1..max_edicts)
        .filter(|&i| e.store().get(i).is_some_and(|r| e.store().string(r.classname()) == "hostage_entity"))
        .collect();
    eprintln!("hostages: entities {hostages:?}");
    assert_eq!(hostages.len(), 4, "cs_office's four hostages");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peers = [Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 }, Peer { id: 10, addr: [10, 0, 0, 10], port: 27005 }];
    let mut probes: Vec<Probe> = ["terrorist", "rescuer"]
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
    let (terrorist, rescuer) = (1usize, 2usize);
    let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
    let origin = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).unwrap().origin();
    let eye = |e: &Engine<CEdictStore>, i: usize| {
        let r = e.store().get(i).unwrap();
        [r.origin()[0] + r.view_ofs()[0], r.origin()[1] + r.view_ofs()[1], r.origin()[2] + r.view_ofs()[2]]
    };
    let mut log: Vec<(u32, String)> = Vec::new();
    let logged = |log: &[(u32, String)], since: u32, s: &str| log.iter().any(|(f, m)| *f >= since && m.contains(s));
    let mut joined = [false; 2];
    let mut step = Step::Join;
    let mut mark = 0u32;
    let mut commenced: Option<u32> = None;
    let mut reached: Vec<(Step, u32)> = Vec::new();
    let (follower, victim) = (hostages[0], hostages[2]);
    let mut follow_start = [0.0f32; 3];
    let mut follow_moved = 0.0f32;
    for frame in 0..30_000u32 {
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
        let both = alive(&e, terrorist) && alive(&e, rescuer);
        let t = frame - mark;
        match step {
            Step::Join if commenced.is_some_and(|c| frame > c + 400) && both => {
                reached.push((step, frame));
                step = Step::Use;
                mark = frame;
            }
            Step::Use => {
                if t == 20 {
                    // 48 units from the hostage at its height: east of it for the classic hostages (as since 6e), west
                    // for the improved ones, whose `+use` needs a line of sight (`CanSeeUseable`, `player.cpp:4228-4252`)
                    // and east stands behind a window pane (`func_wall` 171, `rendermode 2` with `FL_WORLDBRUSH`, which
                    // even a glass-ignoring trace hits, `sv_world.c:1130`).
                    let h = origin(&e, follower);
                    let side = if ai { -48.0 } else { 48.0 };
                    let stand = [h[0] + side, h[1], h[2] + 36.0];
                    eprintln!("hostages: the rescuer placed at {stand:?}, the hostage at {h:?}");
                    assert!(e.place_entity(rescuer, stand));
                }
                if t > 40 {
                    let h = origin(&e, follower);
                    let b = if (t / 20) % 2 == 0 { IN_USE } else { 0 };
                    cmds[1] = Command { msec: 10, viewangles: aim(eye(&e, rescuer), [h[0], h[1], h[2] + 36.0]), buttons: b, ..Command::default() };
                }
                if logged(&log, mark, "Touched_A_Hostage") {
                    reached.push((step, frame));
                    step = Step::Follow;
                    mark = frame;
                    follow_start = origin(&e, follower);
                } else if t > 600 {
                    break;
                }
            }
            Step::Follow => {
                // Away from the hostage (east), walking, for three seconds.
                if t < 300 {
                    cmds[1] = Command { msec: 10, viewangles: [0.0, 0.0, 0.0], forwardmove: 150.0, buttons: IN_FORWARD, ..Command::default() };
                }
                let h = origin(&e, follower);
                follow_moved = follow_moved.max(((h[0] - follow_start[0]).powi(2) + (h[1] - follow_start[1]).powi(2)).sqrt());
                if t == 400 {
                    reached.push((step, frame));
                    step = Step::Rescue;
                    mark = frame;
                }
            }
            Step::Rescue => {
                // The leader in the rescue zone and the hostage 120 units from it, inside too: the hostage walks to
                // its leader, and its move touches the zone's trigger (`SV_Physics_Step` links with touches only for
                // an entity that moves, as C).
                if t == 10 {
                    let (lo, hi) = rescue[0];
                    let at = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, lo[2] + 40.0];
                    let h = [at[0] + 120.0, at[1], at[2]];
                    eprintln!("hostages: the rescuer placed in the rescue zone at {at:?}, the follower at {h:?} (box {lo:?} .. {hi:?})");
                    assert!(e.place_entity(rescuer, at));
                    assert!(e.place_entity(follower, h));
                }
                if logged(&log, mark, "Rescued_A_Hostage") {
                    reached.push((step, frame));
                    step = Step::Kill;
                    mark = frame;
                } else if t > 600 {
                    break;
                }
            }
            Step::Kill => {
                if t == 20 {
                    let h = origin(&e, victim);
                    let at = [h[0], h[1] + 120.0, h[2] + 36.0];
                    eprintln!("hostages: the terrorist placed at {at:?}, the victim at {h:?}");
                    assert!(e.place_entity(terrorist, at));
                }
                if t > 60 {
                    let h = origin(&e, victim);
                    let b = if (t / 10) % 2 == 0 { IN_ATTACK } else { 0 };
                    cmds[0] = Command { msec: 10, viewangles: aim(eye(&e, terrorist), [h[0], h[1], h[2] + 30.0]), buttons: b, ..Command::default() };
                }
                if logged(&log, mark, "Killed_A_Hostage") {
                    reached.push((step, frame));
                    step = Step::Done;
                } else if t > 1500 {
                    break;
                }
            }
            Step::Done => break,
            _ => {}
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
    let named = |a: &[u64]| -> Vec<(&str, u64)> {
        a.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect()
    };
    let (unsupported, refused, partial) = (named(&r.unsupported), named(&r.refused), named(&r.partial));
    let game_log: Vec<&String> = log.iter().map(|(_, m)| m).filter(|m| m.contains("triggered") || m.contains("killed") || m.contains("attacked") || m.contains("Error")).collect();
    eprintln!("hostages: reached {reached:?}, now {step:?}; the follower moved {follow_moved:.1} units");
    eprintln!("hostages: game log {game_log:#?}");
    eprintln!("hostages: hostage_ai_enable {ai} at the start, {} at the end; FileExists {:?} (calls, found); GetApproxWavePlayLen {}",
        e.cvars().string("hostage_ai_enable"), r.fs_file_exists, r.calls[147]);
    eprintln!("hostages: unsupported {unsupported:?}, refused {refused:?}, partial {partial:?}, world errors {:?}", e.world_errors());
    eprintln!("hostages: notes {:?}", r.notes.iter().filter(|n| !n.contains("only partly done") && !n.contains("GetGameDescription")).take(20).collect::<Vec<_>>());
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments {:?}", r.notes);
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert_eq!(step, Step::Done, "stopped at {step:?}: reached {reached:?}");
    if ai && profile.is_some() {
        // The improved hostages ran: the game kept `hostage_ai_enable` (it sets it back to 0 when a model is missing,
        // `hostage.cpp:306`), read the mesh, and looked up and timed its voices.
        let nav = r.log.iter().any(|l| l.name == "eng.LoadFileForMe" && l.arg.as_deref().is_some_and(|a| a.replace('\\', "/") == "maps/cs_office.nav") && l.result.as_deref().is_some_and(|n| n != "null"));
        eprintln!("hostages: improved: mesh read {nav}, hostage_ai_enable {}", e.cvars().string("hostage_ai_enable"));
        assert!(nav, "the game read maps/cs_office.nav (the pinned mesh)");
        assert_eq!(e.cvars().string("hostage_ai_enable"), "1", "the improved hostages' models were found");
        assert!(r.calls[147] > 0, "the voices were timed (GetApproxWavePlayLen)");
    }
    assert!(follow_moved > 48.0, "the hostage did not follow ({follow_moved:.1} units)");
    for p in &probes {
        assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
    }
}
