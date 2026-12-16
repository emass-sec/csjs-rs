// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 6e (the 6d-6 question): where a shot aimed 24 units above a standing player's origin lands, by the target's
//! facing and weapon. Two headless clients join the counter-terrorists on de_dust2 (`mp_friendlyfire 0`: the game
//! never damages the target, so it stays in place, while the engine's hitbox trace still reports the hitgroup the
//! bullet met). The target is placed at a counter-terrorist spawn point 96-400 units from the shooter (as
//! `csrs-server --duel` and `tests/combat.rs` place it) and turned, through its own commands, to eight yaws relative
//! to the direction of the shooter; for each the shooter fires three single shots from its eye 24 units above the
//! target's origin (the duel's and the combat test's head aim). Phase 0: the target holds its USP (the pistol pose of the 6d-6
//! duel); phase 1: the target has bought an M4A1 (the rifle pose).
//!
//! The bullets are the game's (`FireBullets3`); each shot's first `TraceLine` is read from the adapter's call log
//! (hit entity and hitgroup, `r.tr.hit`, `r.tr.hg`). The hitbox trace is the C engine's algorithm on the game's own
//! bones (task 4: bit for bit against the SSE2 engine), so this maps the game's geometry; it is not a comparison with
//! the C server.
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
use csrs_game::{EntityStore, Record};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;
use csrs_probe::{Command, Probe};

const IN_ATTACK: u16 = 1;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

fn spawn_points(bsp: &[u8], class: &[u8]) -> Vec<[f32; 3]> {
    let word = |at: usize| u32::from_le_bytes(bsp[at..at + 4].try_into().unwrap()) as usize;
    let (ofs, len) = (word(4), word(8));
    let ents = csrs_bsp::entities::spawn_pairs(&bsp[ofs..ofs + len]).expect("entity lump");
    ents.iter()
        .filter(|p| p.iter().any(|(k, v)| k == b"classname" && v == class))
        .filter_map(|p| p.iter().find(|(k, _)| k == b"origin"))
        .map(|(_, v)| {
            let f: Vec<f32> = std::str::from_utf8(v).unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();
            [f[0], f[1], f[2]]
        })
        .collect()
}

/// One shot: the phase, the target's yaw relative to the shooter, the hit entity and hitgroup of the bullet's trace.
#[derive(Debug)]
struct Shot {
    phase: usize,
    rel_yaw: f32,
    hit: String,
    hitgroup: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Join,
    Place { at: u32 },
    Turn { k: usize, at: u32 },
    Rearm { at: u32 },
    Done,
}

#[test]
fn where_a_head_aim_lands_by_facing_and_weapon() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("head_aim");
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
    e.set_cvar("mp_freezetime", "0");
    e.set_cvar("mp_startmoney", "16000");
    e.set_cvar("mp_friendlyfire", "0");
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    let ct_spots = spawn_points(&bsp, b"info_player_start");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peers = [Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 }, Peer { id: 10, addr: [10, 0, 0, 10], port: 27005 }];
    let mut probes: Vec<Probe> = ["shooter", "target"]
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let mut p = Probe::new(&format!("\\name\\{n}\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1"), tables.clone(), 77 + k as i32);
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
    let mut joined = [false; 2];
    let (shooter, target) = (1usize, 2usize);
    let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
    let mut step = Step::Join;
    let mut phase = 0usize;
    let mut home: Option<[f32; 3]> = None;
    let mut spot: Option<[f32; 3]> = None;
    let mut shots: Vec<Shot> = Vec::new();
    let mut target_yaw = 0.0f32;
    let mut pending: Option<(usize, f32)> = None;
    let mut both_alive_at: Option<u32> = None;
    let mut seen = 0usize;
    for frame in 0..20000u32 {
        for (k, p) in probes.iter_mut().enumerate() {
            if p.active() && !joined[k] {
                p.queue_command("jointeam 2");
                p.queue_command("joinclass 1");
                joined[k] = true;
            }
        }
        if both_alive_at.is_none() && alive(&e, shooter) && alive(&e, target) {
            both_alive_at = Some(frame);
        }
        let mut cmds = [Command { msec: 10, ..Command::default() }, Command { msec: 10, ..Command::default() }];
        // The shooter's eye and the yaw from the target to it.
        let (eye, to_shooter) = match (e.store().get(shooter), e.store().get(target)) {
            (Some(a), Some(b)) => {
                let eye = [a.origin()[0] + a.view_ofs()[0], a.origin()[1] + a.view_ofs()[1], a.origin()[2] + a.view_ofs()[2]];
                (eye, (a.origin()[1] - b.origin()[1]).atan2(a.origin()[0] - b.origin()[0]).to_degrees())
            }
            _ => ([0.0; 3], 0.0),
        };
        let mut fire = false;
        step = match step {
            Step::Join => match both_alive_at {
                Some(t) if frame > t + 200 => {
                    let at = e.store().get(shooter).unwrap().origin();
                    home = Some(e.store().get(target).unwrap().origin());
                    let s = ct_spots
                        .iter()
                        .copied()
                        .map(|s| (s, ((s[0] - at[0]).powi(2) + (s[1] - at[1]).powi(2)).sqrt()))
                        .filter(|&(_, d)| (96.0..=400.0).contains(&d))
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .expect("a spawn point near the shooter")
                        .0;
                    spot = Some([s[0], s[1], s[2] + 1.0]);
                    assert!(e.place_entity(target, spot.unwrap()));
                    eprintln!("head_aim: phase {phase}: shooter at {at:?}, target placed at {:?}", spot.unwrap());
                    Step::Place { at: frame }
                }
                _ => Step::Join,
            },
            Step::Place { at } if frame > at + 50 => Step::Turn { k: 0, at: frame },
            Step::Place { at } => Step::Place { at },
            Step::Turn { k, at } => {
                // The target turns to its yaw at once (its commands), stands 100 frames, then three shots 40 frames
                // apart (single presses: the USP fires once per press).
                let rel = 45.0 * k as f32;
                target_yaw = to_shooter + rel;
                let since = frame - at;
                if (100..220).contains(&since) && (since - 100) % 40 == 0 {
                    fire = true;
                    pending = Some((phase, rel));
                }
                if since >= 230 {
                    if k + 1 < 8 {
                        Step::Turn { k: k + 1, at: frame }
                    } else if phase == 0 {
                        // Back to its spawn (the buy zone) to buy a rifle, then placed again.
                        assert!(e.place_entity(target, home.unwrap()));
                        phase = 1;
                        Step::Rearm { at: frame }
                    } else {
                        Step::Done
                    }
                } else {
                    Step::Turn { k, at }
                }
            }
            Step::Rearm { at } => {
                if frame == at + 50 {
                    probes[1].queue_command("m4a1");
                }
                if frame > at + 250 {
                    assert!(e.place_entity(target, spot.unwrap()));
                    Step::Place { at: frame }
                } else {
                    Step::Rearm { at }
                }
            }
            Step::Done => break,
        };
        if let Some(b) = e.store().get(target) {
            let aim = [b.origin()[0], b.origin()[1], b.origin()[2] + 24.0];
            let (dx, dy, dz) = (aim[0] - eye[0], aim[1] - eye[1], aim[2] - eye[2]);
            let yaw = dy.atan2(dx).to_degrees();
            let pitch = -dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees();
            cmds[0] = Command { msec: 10, viewangles: [pitch, yaw, 0.0], buttons: if fire { IN_ATTACK } else { 0 }, ..Command::default() };
        }
        cmds[1] = Command { msec: 10, viewangles: [0.0, target_yaw, 0.0], ..Command::default() };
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
        // Log the frames that may run a shot (the press arrives with the next command the server runs).
        let logging = pending.is_some();
        if logging {
            report::set_log(true);
        }
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut game, &mut tr, f);
        }
        if logging {
            report::set_log(false);
            let r = report::snapshot();
            let new = &r.log[seen.min(r.log.len())..];
            seen = r.log.len();
            // The bullet: the first TraceLine of the frame with a result (the game's `FireBullets3`).
            let first = new.iter().find(|l| l.name == "eng.TraceLine" && l.facts.iter().any(|(k, _)| *k == "r.tr.hg"));
            if let (Some(l), Some((ph, rel))) = (first, pending) {
                let fact = |k: &str| l.facts.iter().find(|(n, _)| *n == k).map_or(String::new(), |(_, v)| v.clone());
                shots.push(Shot { phase: ph, rel_yaw: rel, hit: fact("r.tr.hit"), hitgroup: fact("r.tr.hg") });
                pending = None;
            }
        }
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = peers.iter().position(|p| p.id == to.id).expect("a known peer");
            for reply in probes[k].receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
    }
    let r = report::snapshot();
    for s in &shots {
        eprintln!("head_aim: phase {} ({}), target yaw {:>5} from facing the shooter: hit {}, hitgroup {}", s.phase, if s.phase == 0 { "USP" } else { "M4A1" }, s.rel_yaw, s.hit, s.hitgroup);
    }
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert_eq!(step, Step::Done, "the scenario did not finish");
    assert_eq!(shots.len(), 48, "48 shots logged: {shots:?}");
}
