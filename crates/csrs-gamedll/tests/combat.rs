// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 M3 (task 6d): two of S3's headless clients join ReGameDLL hosted by the Rust engine, one as a
//! counter-terrorist and one as a terrorist; once both have spawned the terrorist is placed at another
//! counter-terrorist spawn point (an operator's `setpos`, [`Engine::place_entity`]) and the counter-terrorist aims at
//! it and fires its pistol until it dies.
//!
//! The bullets are the game's own (`CBaseEntity::FireBullets3`, `TraceLine` through the engine), so they reach the
//! terrorist through the engine's hitbox trace, whose bones come from the game's blending interface
//! (`Server_GetBlendingInterface`, `csrs_gamedll::GameBones`); the texture under a miss through `TraceTexture`. The
//! check: the terrorist takes damage and dies, both clients read the `DeathMsg`, every bone setup went through the
//! game, the engine recorded no failed world query, and the adapter refused or did not implement nothing.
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
use csrs_msg::svc::Svc;
use csrs_probe::{Command, Probe};

const IN_ATTACK: u16 = 1;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The origins of every entity of `class` in the BSP's entity lump.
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

/// The user messages a client read, by name, with their bodies.
fn user_messages(p: &Probe) -> Vec<(String, Vec<u8>)> {
    p.log
        .iter()
        .filter_map(|r| match &r.msg {
            Svc::User(u) => Some((String::from_utf8_lossy(&u.name).into_owned(), u.body.clone().unwrap_or_default())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_counter_terrorist_shoots_a_terrorist_dead_through_the_game_bones() {
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        eprintln!("CSRS_GAMEDLL or GAME_DATA not set: skipped");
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
    // The S3 reference sessions' money (their server configuration), so the shooter can buy a rifle.
    e.set_cvar("mp_startmoney", "16000");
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
    // Entity numbers of the two players, found by name once they are in the game.
    let (shooter, target) = (1usize, 2usize);
    let mut placed_at: Option<u32> = None;
    let mut health_seen: Vec<f32> = Vec::new();
    let mut died_at = None;
    let mut shots = 0;
    let mut floor_shot: Option<u32> = None;
    let mut commenced_at: Option<u32> = None;
    let mut respawned_at = None;
    let (mut texture_calls_before, mut texture_after_floor) = (0u64, 0u64);
    for frame in 0..6000u32 {
        for (k, p) in probes.iter_mut().enumerate() {
            if p.active() && !joined[k] {
                p.queue_command(if k == 0 { "jointeam 2" } else { "jointeam 1" });
                p.queue_command("joinclass 1");
                joined[k] = true;
            }
        }
        let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
        if placed_at.is_none() && alive(&e, shooter) && alive(&e, target) && floor_shot.is_some_and(|f| frame > f + 160) {
            let at = e.store().get(shooter).unwrap().origin();
            let spot = ct_spots
                .iter()
                .copied()
                .map(|s| (s, ((s[0] - at[0]).powi(2) + (s[1] - at[1]).powi(2)).sqrt()))
                .filter(|&(_, d)| (96.0..=400.0).contains(&d))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .expect("another counter-terrorist spawn point near the shooter")
                .0;
            assert!(e.place_entity(target, [spot[0], spot[1], spot[2] + 1.0]));
            placed_at = Some(frame);
            eprintln!("combat: frame {frame}: shooter at {at:?}, target placed at {spot:?}");
        }
        let mut cmds = [Command { msec: 10, ..Command::default() }, Command { msec: 10, ..Command::default() }];
        // First one shot straight down at the floor, before the target is placed: the game asks the texture it hit.
        // The scenario starts once the game has commenced: the second player's join restarts the game after 3 s
        // (`#Game_Commencing`), and a round before that does not count.
        if commenced_at.is_none() && user_messages(&probes[0]).iter().any(|(n, b)| n == "TextMsg" && b.windows(15).any(|w| w == b"#Game_Commencin")) {
            commenced_at = Some(frame);
        }
        if placed_at.is_none() && floor_shot.is_none() && commenced_at.is_some_and(|c| frame > c + 400) && alive(&e, shooter) && alive(&e, target) {
            floor_shot = Some(frame);
        }
        if placed_at.is_none() && floor_shot.is_some() {
            if floor_shot.is_some_and(|f| frame == f + 5) {
                // In the buy zone at the spawn: the rifle the C reference session killed with.
                probes[0].queue_command("m4a1");
            }
            // A press every 25 frames for a second (the pistol may not be ready at once after the spawn).
            let fire = floor_shot.is_some_and(|f| frame > f + 25 && frame <= f + 125 && (frame - f) % 25 == 0);
            cmds[0] = Command { msec: 10, viewangles: [89.0, 0.0, 0.0], buttons: if fire { IN_ATTACK } else { 0 }, ..Command::default() };
            if floor_shot == Some(frame) {
                texture_calls_before = report::snapshot().calls[36];
            }
            if floor_shot.is_some_and(|f| frame == f + 126) {
                texture_after_floor = report::snapshot().calls[36] - texture_calls_before;
            }
        }
        if let (Some(t0), None) = (placed_at, died_at) {
            let (a, b) = (e.store().get(shooter).unwrap(), e.store().get(target).unwrap());
            let eye = [a.origin()[0] + a.view_ofs()[0], a.origin()[1] + a.view_ofs()[1], a.origin()[2] + a.view_ofs()[2]];
            let aim = b.origin();
            let (dx, dy, dz) = (aim[0] - eye[0], aim[1] - eye[1], aim[2] - eye[2]);
            let yaw = dy.atan2(dx).to_degrees();
            let pitch = -dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees();
            // Semi-automatic: one press every 25 frames, after a moment to settle.
            let fire = frame > t0 + 50 && (frame - t0) % 25 == 0;
            if fire {
                shots += 1;
            }
            cmds[0] = Command { msec: 10, viewangles: [pitch, yaw, 0.0], buttons: if fire { IN_ATTACK } else { 0 }, ..Command::default() };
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
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = peers.iter().position(|p| p.id == to.id).expect("a known peer");
            for reply in probes[k].receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
        if placed_at.is_some() && died_at.is_none() {
            let h = e.store().get(target).map_or(0.0, |r| r.health());
            if health_seen.last() != Some(&h) {
                health_seen.push(h);
            }
            if e.store().get(target).is_some_and(|r| r.deadflag() != 0 || r.health() <= 0.0) {
                died_at = Some(frame);
            }
        }
        // The round ends with the terrorists eliminated; the next round respawns the target.
        if died_at.is_some() && respawned_at.is_none() && alive(&e, target) {
            respawned_at = Some(frame);
        }
        if respawned_at.is_some_and(|d| frame > d + 50) {
            break;
        }
    }
    let r = report::snapshot();
    let refused: Vec<_> = r.refused.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    eprintln!("combat: placed {placed_at:?}, died {died_at:?}, respawned {respawned_at:?}, shots {shots}, target health {health_seen:?}");
    let text = |k: usize, name: &str| user_messages(&probes[k]).into_iter().filter(|(n, _)| n == name).map(|(_, b)| String::from_utf8_lossy(&b).replace('\0', "|")).collect::<Vec<_>>();
    eprintln!("combat: shooter TeamScore {:?}", text(0, "TeamScore"));
    eprintln!("combat: shooter TextMsg {:?}", text(0, "TextMsg"));
    eprintln!("combat: shooter Money {:?}", user_messages(&probes[0]).into_iter().filter(|(n, _)| n == "Money").map(|(_, b)| b).collect::<Vec<_>>());
    eprintln!("combat: bone setups {}, TraceLine {}, TraceTexture {}, refused {refused:?}, unsupported {unsupported:?}", r.bone_setups, r.calls[31], r.calls[36]);
    let names = |k: usize| user_messages(&probes[k]).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    let deaths: Vec<_> = user_messages(&probes[0]).into_iter().filter(|(n, _)| n == "DeathMsg").collect();
    eprintln!("combat: DeathMsg to the shooter {deaths:?}");
    eprintln!("combat: world errors {:?}; TraceTexture calls from the floor shot {texture_after_floor}", e.world_errors());
    let damage: Vec<_> = user_messages(&probes[1]).into_iter().filter(|(n, _)| n == "Damage").map(|(_, b)| b).collect();
    eprintln!("combat: Damage to the target {damage:?}");
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments {:?}", r.notes);
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert!(placed_at.is_some(), "the two players never both spawned");
    assert!(health_seen.len() >= 2, "the target never took damage: {health_seen:?}");
    assert!(died_at.is_some(), "the target did not die: {health_seen:?}");
    assert!(r.bone_setups > 0, "no hitbox trace asked the game for bones");
    assert!(texture_after_floor > 0, "the floor shot asked no texture (TraceTexture)");
    // `Damage` (`player.cpp`, `MESSAGE_BEGIN(MSG_ONE, gmsgDamage)`): armour, health taken, damage bits, origin; one per
    // hit the target survived or died of.
    assert!(damage.len() >= health_seen.len() - 1, "{} Damage messages for {} health changes", damage.len(), health_seen.len() - 1);
    // DeathMsg: killer 1, victim 2, no headshot flag needed, the weapon name ("usp").
    let d = deaths.first().unwrap_or_else(|| panic!("no DeathMsg; the shooter read {:?}", names(0)));
    assert_eq!((d.1[0], d.1[1]), (shooter as u8, target as u8), "DeathMsg {:?}", d.1);
    assert_eq!(&d.1[3..8], b"m4a1\0", "the kill was with the rifle bought: DeathMsg {:?}", d.1);
    assert!(text(0, "TextMsg").iter().any(|t| t.contains("#CTs_Win")), "no #CTs_Win: {:?}", text(0, "TextMsg"));
    assert!(text(0, "TeamScore").iter().any(|t| t.starts_with("CT|") && t.as_bytes().get(3) == Some(&1)), "the CT score never became 1");
    assert!(respawned_at.is_some(), "the next round never respawned the target");
    assert!(names(1).iter().any(|n| n == "DeathMsg"), "the target read no DeathMsg");
    for p in &probes {
        assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
    }
}
