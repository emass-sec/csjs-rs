// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 M3 coverage beyond the duel: the bomb and the grenades, with ReGameDLL hosted by the Rust engine and two of S3's
//! headless clients, a terrorist ("bomber") and a counter-terrorist ("defuser"), on de_dust2. Four rounds:
//! 1. the terrorist, placed in a bomb site (an operator's `setpos`, [`Engine::place_entity`]) with the C4 the game
//!    gave it, plants it (`CC4::PrimaryAttack`, three seconds of attack) and the bomb explodes (`#Target_Bombed`);
//! 2. it plants again, and the counter-terrorist, with the defuse kit it bought, is placed beside the bomb and
//!    defuses it (`+use` at the bomb: `CGrenade::DefuseBombStart`, five seconds with a kit; `#Bomb_Defused`);
//! 3. the counter-terrorist throws a high-explosive grenade, a flashbang and a smoke grenade at the terrorist, placed
//!    in front of it: the explosion damages it (the game logs the hit `with "grenade"`), the flash blinds it
//!    (`ScreenFade`), the smoke grenade bursts (`events/createsmoke.sc`);
//! 4. the counter-terrorist dies (`kill`, which drops its kit), and in the next round defuses a third bomb without a
//!    kit (ten seconds; `mp_c4timer` raised to 25 for it; `Begin_Bomb_Defuse_Without_Kit`). Added after the third
//!    manual playtest, which did not try defusing (`docs/s4-results.md` 6e-4).
//!
//! The checks: each step's game log line and round end; the adapter refused and lacked nothing (no unsupported
//! engine slot: a fail-stop would end the session as in the first manual playtest); no failed world query. Its first
//! run stopped at `pfnPointContents`, which the game asks for the C4 and the grenades (`docs/s4-results.md` 6d-16).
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
use csrs_msg::svc::Svc;
use csrs_probe::{Command, Probe};

const IN_ATTACK: u16 = 1;
const IN_USE: u16 = 1 << 5;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The box of each `func_bomb_target` (its brush model's mins and maxs, from the BSP's model lump).
fn bomb_sites(bsp: &[u8]) -> Vec<([f32; 3], [f32; 3])> {
    let word = |at: usize| u32::from_le_bytes(bsp[at..at + 4].try_into().unwrap()) as usize;
    let float = |at: usize| f32::from_le_bytes(bsp[at..at + 4].try_into().unwrap());
    let (ofs, len) = (word(4), word(8));
    let ents = csrs_bsp::entities::spawn_pairs(&bsp[ofs..ofs + len]).expect("entity lump");
    // Lump 14, the models: 64 bytes each, mins and maxs first.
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

/// The view angles from `eye` to `at`.
fn aim(eye: [f32; 3], at: [f32; 3]) -> [f32; 3] {
    let (dx, dy, dz) = (at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]);
    [-dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees(), dy.atan2(dx).to_degrees(), 0.0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Join,
    /// Round 1 (`n` = 1) and 2: the bomber placed in a site, the C4 selected, then attack held until it is planted.
    Plant(u8),
    /// Round 1: until the bomb explodes and the next round respawns both.
    Explode,
    /// Round 2 (with the kit) and 4 (without): the defuser placed beside the bomb, `+use` held until it is defused
    /// and the next round respawns both.
    Defuse(bool),
    /// Round 3: the grenades, one at a time.
    Grenades,
    /// The end of round 3: the counter-terrorist dies, losing its kit, and the next round respawns both.
    KitLoss,
    Done,
}

#[test]
fn the_bomb_is_planted_explodes_and_is_defused_and_the_grenades_go_off() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("objectives");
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
    for (k, v) in [("mp_freezetime", "0"), ("mp_startmoney", "16000"), ("mp_c4timer", "10"), ("mp_logdetail", "3"), ("mp_friendlyfire", "1")] {
        e.set_cvar(k, v);
    }
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    let sites = bomb_sites(&bsp);
    assert!(!sites.is_empty(), "de_dust2 has bomb targets");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peers = [Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 }, Peer { id: 10, addr: [10, 0, 0, 10], port: 27005 }];
    let mut probes: Vec<Probe> = ["bomber", "defuser"]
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
    let (bomber, defuser) = (1usize, 2usize);
    let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
    let eye = |e: &Engine<CEdictStore>, i: usize| {
        let r = e.store().get(i).unwrap();
        [r.origin()[0] + r.view_ofs()[0], r.origin()[1] + r.view_ofs()[1], r.origin()[2] + r.view_ofs()[2]]
    };
    // The planted bomb: the `grenade` entity with the C4's world model.
    let bomb = |e: &Engine<CEdictStore>| {
        (1..max_edicts).find_map(|i| {
            let r = e.store().get(i)?;
            (e.store().string(r.classname()) == "grenade" && e.store().string(r.model()).ends_with("w_c4.mdl")).then(|| r.origin())
        })
    };
    let mut log: Vec<(u32, String)> = Vec::new();
    let logged = |log: &[(u32, String)], since: u32, s: &str| log.iter().any(|(f, m)| *f >= since && m.contains(s));
    let mut joined = [false; 2];
    let mut step = Step::Join;
    let mut mark = 0u32;
    let mut commenced: Option<u32> = None;
    let mut reached: Vec<(Step, u32)> = Vec::new();
    let mut thrown: Vec<(&str, u32)> = Vec::new();
    let mut target_health: Vec<f32> = Vec::new();
    // Each grenade's world model: first and last origin seen, and the frames.
    let mut grenades: std::collections::BTreeMap<String, ([f32; 3], [f32; 3], u32, u32)> = Default::default();
    let mut placed_target = [0.0f32; 3];
    // The counter-terrorist's StatusIcon messages (the buy zone icon), with the frame each arrived in.
    let (mut ct_seen, mut icons) = (0usize, Vec::<(u32, String)>::new());
    // The frames the terrorist read a ScreenFade in.
    let (mut t_seen, mut fade_frames) = (0usize, Vec::<u32>::new());
    for frame in 0..45_000u32 {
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
        let both = alive(&e, bomber) && alive(&e, defuser);
        match step {
            Step::Join if commenced.is_some_and(|c| frame > c + 400) && both => {
                // At the spawn, in the buy zone: the kit (a five-second defusal).
                probes[1].queue_command("defuser");
                step = Step::Plant(1);
                mark = frame;
                reached.push((Step::Join, frame));
            }
            Step::Plant(n) => {
                let t = frame - mark;
                if t == 20 {
                    let (lo, hi) = sites[0];
                    let at = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, lo[2] + 40.0];
                    eprintln!("objectives: round {n}: bomber placed at {at:?} (site box {lo:?} .. {hi:?})");
                    assert!(e.place_entity(bomber, at));
                }
                if t == 80 {
                    probes[0].queue_command("weapon_c4");
                }
                // Attack held, looking down, from a second after the selection.
                if t > 180 {
                    cmds[0] = Command { msec: 10, viewangles: [60.0, 0.0, 0.0], buttons: IN_ATTACK, ..Command::default() };
                }
                if logged(&log, mark, "Planted_The_Bomb") {
                    reached.push((step, frame));
                    step = match n { 1 => Step::Explode, 2 => Step::Defuse(true), _ => Step::Defuse(false) };
                    mark = frame;
                } else if t > 1200 {
                    break;
                }
            }
            Step::Explode => {
                // The next round: started (the round end's five seconds), both respawned.
                let next = log.iter().position(|(f, m)| *f >= mark && m.contains("Target_Bombed"))
                    .is_some_and(|k| log[k..].iter().any(|(_, m)| m.contains("Round_Start")));
                if next && both && frame > mark + 200 {
                    reached.push((Step::Explode, frame));
                    step = Step::Plant(2);
                    mark = frame;
                } else if frame > mark + 3000 {
                    break;
                }
            }
            Step::Defuse(kit) => {
                let t = frame - mark;
                if t == 20 {
                    let b = bomb(&e).expect("the planted bomb");
                    assert!(e.place_entity(defuser, [b[0] + 40.0, b[1], b[2] + 37.0]));
                }
                if t > 60 && !logged(&log, mark, "Defused_The_Bomb") && !logged(&log, mark, "Target_Bombed") {
                    if let Some(b) = bomb(&e) {
                        cmds[1] = Command { msec: 10, viewangles: aim(eye(&e, defuser), b), buttons: IN_USE, ..Command::default() };
                    }
                }
                let next = log.iter().position(|(f, m)| *f >= mark && m.contains("Bomb_Defused"))
                    .is_some_and(|k| log[k..].iter().any(|(_, m)| m.contains("Round_Start")));
                if next && both && frame > mark + 200 {
                    reached.push((step, frame));
                    step = if kit { Step::Grenades } else { Step::Done };
                    mark = frame;
                } else if t > 3000 || logged(&log, mark, "Target_Bombed") {
                    break;
                }
            }
            Step::Grenades => {
                let t = frame - mark;
                // A second after the round started: the respawned player's buy zone signal comes with its first
                // moves (about half a second after the round start here).
                if t == 100 {
                    for g in ["hegren", "flash", "sgren"] {
                        probes[1].queue_command(g);
                    }
                }
                if t == 150 {
                    let d = e.store().get(defuser).unwrap().origin();
                    let s = e.store().get(bomber).unwrap().origin();
                    // The terrorist 200 units from the counter-terrorist, towards the terrorist's spawn.
                    let (dx, dy) = (s[0] - d[0], s[1] - d[1]);
                    let l = (dx * dx + dy * dy).sqrt();
                    placed_target = [d[0] + dx / l * 200.0, d[1] + dy / l * 200.0, d[2] + 1.0];
                    eprintln!("objectives: round 3: the counter-terrorist at {d:?}, the terrorist placed at {placed_target:?}");
                    assert!(e.place_entity(bomber, placed_target));
                }
                // Each grenade: selected, then attack held for half a second and released (the throw), and four
                // seconds for it to go off.
                for (name, start) in [("weapon_hegrenade", 200u32), ("weapon_flashbang", 700), ("weapon_smokegrenade", 1200)] {
                    if t == start {
                        probes[1].queue_command(name);
                    }
                    // The aim is held through the release too: the game throws on the first command without attack
                    // (`CHEGrenade::WeaponIdle`), in that command's view direction.
                    if t >= start + 100 && t < start + 200 && alive(&e, bomber) {
                        let s = e.store().get(bomber).unwrap().origin();
                        // At its feet: a 200-unit throw lands and bounces about there.
                        let v = aim(eye(&e, defuser), [s[0], s[1], s[2] - 36.0]);
                        let buttons = if t < start + 150 { IN_ATTACK } else { 0 };
                        cmds[1] = Command { msec: 10, viewangles: v, buttons, ..Command::default() };
                        if t == start + 150 {
                            thrown.push((name, frame));
                        }
                    }
                }
                for i in 1..max_edicts {
                    let Some(r) = e.store().get(i) else { continue };
                    let m = e.store().string(r.model()).into_owned();
                    if e.store().string(r.classname()) == "grenade" && (m.contains("grenade") || m.contains("flashbang")) {
                        let row = grenades.entry(m).or_insert((r.origin(), r.origin(), frame, frame));
                        row.1 = r.origin();
                        row.3 = frame;
                    }
                }
                if alive(&e, bomber) {
                    let h = e.store().get(bomber).unwrap().health();
                    if target_health.last() != Some(&h) {
                        target_health.push(h);
                    }
                }
                if t > 1800 {
                    reached.push((Step::Grenades, frame));
                    step = Step::KitLoss;
                    mark = frame;
                }
            }
            Step::KitLoss => {
                let t = frame - mark;
                if t == 20 {
                    // Read at the next round's start (`ReadMultiplayCvars`): room for the ten-second defusal.
                    e.set_cvar("mp_c4timer", "25");
                    probes[1].queue_command("kill");
                }
                let next = log.iter().position(|(f, m)| *f >= mark && m.contains("Terrorists_Win"))
                    .is_some_and(|k| log[k..].iter().any(|(_, m)| m.contains("Round_Start")));
                if next && both && frame > mark + 200 {
                    reached.push((Step::KitLoss, frame));
                    step = Step::Plant(3);
                    mark = frame;
                } else if t > 3000 {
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
        for m in &probes[1].log[ct_seen..] {
            if let Svc::User(u) = &m.msg {
                if u.name == b"StatusIcon" {
                    icons.push((frame, String::from_utf8_lossy(u.body.as_deref().unwrap_or(&[])).replace('\0', "|")));
                }
            }
        }
        ct_seen = probes[1].log.len();
        fade_frames.extend(probes[0].log[t_seen..].iter().filter(|m| matches!(&m.msg, Svc::User(u) if u.name == b"ScreenFade")).map(|_| frame));
        t_seen = probes[0].log.len();
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = peers.iter().position(|p| p.id == to.id).expect("a known peer");
            for reply in probes[k].receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
    }
    let r = report::snapshot();
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    let refused: Vec<_> = r.refused.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    let game_log: Vec<&String> = log.iter().map(|(_, m)| m).filter(|m| m.contains("triggered") || m.contains("attacked") || m.contains("killed") || m.contains("Error")).collect();
    eprintln!("objectives: reached {reached:?}, now {step:?}");
    eprintln!("objectives: game log {game_log:#?}");
    eprintln!("objectives: grenades thrown {thrown:?}; the terrorist's health in round 3 {target_health:?}; placed at {placed_target:?}");
    eprintln!("objectives: grenade models seen (first, last origin, frames) {grenades:?}");
    let money: Vec<Vec<u8>> = probes[1].log.iter().filter_map(|m| match &m.msg { Svc::User(u) if u.name == b"Money" => u.body.clone(), _ => None }).collect();
    eprintln!("objectives: the counter-terrorist's Money {money:?}");
    let ct_texts: Vec<String> = probes[1].log.iter().filter_map(|m| match &m.msg { Svc::User(u) if u.name == b"TextMsg" => Some(String::from_utf8_lossy(u.body.as_deref().unwrap_or(&[])).replace('\0', "|")), _ => None }).collect();
    eprintln!("objectives: TextMsg to the counter-terrorist {ct_texts:?}");
    eprintln!("objectives: StatusIcon to the counter-terrorist {icons:?}");
    eprintln!("objectives: unsupported {unsupported:?}, refused {refused:?}, world errors {:?}", e.world_errors());
    // After the flashbang left the hand and before the smoke grenade was selected (`CGrenade::Explode2` blinds
    // through `UTIL_ScreenFade` the players that can see it).
    let flash_at = thrown.iter().find(|(n, _)| *n == "weapon_flashbang").map_or(u32::MAX, |&(_, f)| f);
    let fades = fade_frames.iter().filter(|&&f| f > flash_at && f < flash_at + 500).count();
    let events: usize = probes[1].log.iter().filter(|m| matches!(&m.msg, Svc::Event(_) | Svc::EventReliable { .. })).count();
    eprintln!("objectives: ScreenFade to the terrorist at frames {fade_frames:?} ({fades} after the flash), events to the counter-terrorist {events}");
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments {:?}", r.notes);
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert_eq!(step, Step::Done, "stopped at {step:?}: reached {reached:?}");
    let texts: Vec<&str> = log.iter().map(|(_, m)| m.as_str()).collect();
    for s in ["Planted_The_Bomb", "Target_Bombed", "Begin_Bomb_Defuse_With_Kit", "Begin_Bomb_Defuse_Without_Kit", "Defused_The_Bomb", "Bomb_Defused"] {
        assert!(texts.iter().any(|m| m.contains(s)), "no {s} in the game log");
    }
    assert_eq!(texts.iter().filter(|m| m.contains("Planted_The_Bomb")).count(), 3, "three plants");
    assert_eq!(texts.iter().filter(|m| m.contains("Defused_The_Bomb")).count(), 2, "two defusals, with and without the kit");
    // The defusal without the kit took the game's ten seconds, the one with it five (`CGrenade::Use`).
    let begin = |s: &str| log.iter().find(|(_, m)| m.contains(s)).map(|(f, _)| *f);
    let ends: Vec<u32> = log.iter().filter(|(_, m)| m.contains("Defused_The_Bomb")).map(|(f, _)| *f).collect();
    let (with, without) = (begin("Begin_Bomb_Defuse_With_Kit").unwrap(), begin("Begin_Bomb_Defuse_Without_Kit").unwrap());
    eprintln!("objectives: defusals took {} and {} frames (kit, none)", ends[0] - with, ends[1] - without);
    assert!((480..=560).contains(&(ends[0] - with)), "the kit's defusal took {} frames", ends[0] - with);
    assert!((980..=1060).contains(&(ends[1] - without)), "the defusal without a kit took {} frames", ends[1] - without);
    assert!(texts.iter().any(|m| m.contains("attacked \"bomber") && m.contains("with \"grenade\"")), "the grenade hit nobody");
    assert!(target_health.len() >= 2, "the terrorist took no damage in round 3: {target_health:?}");
    assert!(fades > 0, "the flashbang blinded nobody (no ScreenFade)");
    for p in &probes {
        assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
    }
}
