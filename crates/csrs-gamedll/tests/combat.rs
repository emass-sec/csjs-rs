// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 M3 (task 6d): two of S3's headless clients join ReGameDLL hosted by the Rust engine, one as a
//! counter-terrorist and one as a terrorist. Once the game has commenced, the counter-terrorist buys a rifle in the
//! buy zone and fires at the floor; then, twice, the terrorist is placed at another counter-terrorist spawn point (an
//! operator's `setpos`, [`Engine::place_entity`]) and the counter-terrorist aims and fires until it dies: at its body
//! in the first round, at its head in the second.
//!
//! The bullets are the game's own (`CBaseEntity::FireBullets3`, `TraceLine` through the engine), so they reach the
//! terrorist through the engine's hitbox trace, whose bones come from the game's blending interface
//! (`Server_GetBlendingInterface`, `csrs_gamedll::GameBones`); a bullet that hits the world asks its texture
//! (`TraceTexture`, `UTIL_TextureHit`). The checks: the purchase (the kills are with the rifle); the terrorist takes
//! damage and dies each round, and one bullet to the head kills with the headshot flag; both clients read each
//! `DeathMsg`; each round ends (`#CTs_Win`, the score) and the next respawns the target; every bone setup went
//! through the game; the engine recorded no failed world query; the adapter refused and lacked nothing.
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

/// One round of the scenario: when the target was placed and died, its health after each change, the presses.
#[derive(Debug, Default)]
struct Round {
    placed_at: u32,
    died_at: Option<u32>,
    respawned_at: Option<u32>,
    health: Vec<f32>,
    shots: u32,
}

#[test]
fn a_counter_terrorist_shoots_a_terrorist_dead_through_the_game_bones() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("combat");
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
    // Entity numbers of the two players (the order they connected).
    let (shooter, target) = (1usize, 2usize);
    // Round 0 aims at the target's origin (the body), round 1 at its head: one bullet must then kill with the
    // headshot flag, which needs the game's bones placed where the model, angles and origin say.
    let mut rounds: Vec<Round> = Vec::new();
    let mut floor_shot: Option<u32> = None;
    let mut commenced_at: Option<u32> = None;
    let (mut texture_calls_before, mut texture_after_floor) = (0u64, 0u64);
    for frame in 0..9000u32 {
        for (k, p) in probes.iter_mut().enumerate() {
            if p.active() && !joined[k] {
                p.queue_command(if k == 0 { "jointeam 2" } else { "jointeam 1" });
                p.queue_command("joinclass 1");
                joined[k] = true;
            }
        }
        let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
        // The scenario starts once the game has commenced: the second player's join restarts the game after 3 s
        // (`#Game_Commencing`), and a round before that does not count.
        if commenced_at.is_none() && user_messages(&probes[0]).iter().any(|(n, b)| n == "TextMsg" && b.windows(15).any(|w| w == b"#Game_Commencin")) {
            commenced_at = Some(frame);
        }
        if floor_shot.is_none() && commenced_at.is_some_and(|c| frame > c + 400) && alive(&e, shooter) && alive(&e, target) {
            floor_shot = Some(frame);
        }
        // A new round: after the floor shots, or once the previous round's target has respawned.
        let ready = match rounds.last() {
            None => floor_shot.is_some_and(|f| frame > f + 160),
            Some(r) => r.respawned_at.is_some_and(|t| frame > t + 60) && rounds.len() < 2,
        };
        if ready && alive(&e, shooter) && alive(&e, target) {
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
            eprintln!("combat: round {}: frame {frame}: shooter at {at:?}, target placed at {spot:?}", rounds.len());
            rounds.push(Round { placed_at: frame, ..Round::default() });
        }
        let mut cmds = [Command { msec: 10, ..Command::default() }, Command { msec: 10, ..Command::default() }];
        // Before the first round: a rifle bought, then shots straight down at the floor (the game asks the texture
        // it hit).
        if rounds.is_empty() && floor_shot.is_some() {
            if floor_shot.is_some_and(|f| frame == f + 5) {
                // In the buy zone at the spawn: the rifle the C reference session killed with.
                probes[0].queue_command("m4a1");
            }
            // A press every 25 frames for a second (the weapon is not ready at once after the purchase).
            let fire = floor_shot.is_some_and(|f| frame > f + 25 && frame <= f + 125 && (frame - f) % 25 == 0);
            cmds[0] = Command { msec: 10, viewangles: [89.0, 0.0, 0.0], buttons: if fire { IN_ATTACK } else { 0 }, ..Command::default() };
            if floor_shot == Some(frame) {
                texture_calls_before = report::snapshot().calls[36];
            }
            if floor_shot.is_some_and(|f| frame == f + 126) {
                texture_after_floor = report::snapshot().calls[36] - texture_calls_before;
            }
        }
        let head = rounds.len() == 2;
        if let Some(round) = rounds.last_mut().filter(|r| r.died_at.is_none()) {
            let (a, b) = (e.store().get(shooter).unwrap(), e.store().get(target).unwrap());
            let eye = [a.origin()[0] + a.view_ofs()[0], a.origin()[1] + a.view_ofs()[1], a.origin()[2] + a.view_ofs()[2]];
            // The head: 24 units above the origin. The game's bones put the head bone 20 units up on a standing
            // player (its feet 36.7 down, at the hull's bottom), and the head hitbox reaches above it; a line at eye
            // height (+17) passes under the head's centre and takes the chest.
            let aim = if head { [b.origin()[0], b.origin()[1], b.origin()[2] + 24.0] } else { b.origin() };
            let (dx, dy, dz) = (aim[0] - eye[0], aim[1] - eye[1], aim[2] - eye[2]);
            let yaw = dy.atan2(dx).to_degrees();
            let pitch = -dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees();
            // One press every 25 frames, after a moment to settle (the first shot of a burst is the accurate one).
            let fire = frame > round.placed_at + 50 && (frame - round.placed_at) % 25 == 0;
            if fire {
                round.shots += 1;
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
        if let Some(round) = rounds.last_mut() {
            if round.died_at.is_none() {
                let h = e.store().get(target).map_or(0.0, |r| r.health());
                if round.health.last() != Some(&h) {
                    round.health.push(h);
                }
                if e.store().get(target).is_some_and(|r| r.deadflag() != 0 || r.health() <= 0.0) {
                    round.died_at = Some(frame);
                }
            } else if round.respawned_at.is_none() && alive(&e, target) {
                // The round ends with the terrorists eliminated; the next round respawns the target.
                round.respawned_at = Some(frame);
            }
        }
        if rounds.len() == 2 && rounds[1].respawned_at.is_some_and(|t| frame > t + 50) {
            break;
        }
    }
    let r = report::snapshot();
    let refused: Vec<_> = r.refused.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    for (k, r) in rounds.iter().enumerate() {
        eprintln!("combat: round {k}: {r:?}");
    }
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
    assert_eq!(rounds.len(), 2, "two rounds: {rounds:?}");
    for (k, r) in rounds.iter().enumerate() {
        assert!(r.health.len() >= 2, "round {k}: the target never took damage: {r:?}");
        assert!(r.died_at.is_some(), "round {k}: the target did not die: {r:?}");
        assert!(r.respawned_at.is_some(), "round {k}: the next round never respawned the target: {r:?}");
    }
    assert!(r.bone_setups > 0, "no hitbox trace asked the game for bones");
    assert!(texture_after_floor > 0, "the floor shot asked no texture (TraceTexture)");
    // `Damage` (`player.cpp`, `MESSAGE_BEGIN(MSG_ONE, gmsgDamage)`): one per hit the target took.
    let hits: usize = rounds.iter().map(|r| r.health.len() - 1).sum();
    assert!(damage.len() >= hits, "{} Damage messages for {hits} health changes", damage.len());
    // DeathMsg: killer, victim, the headshot flag, the weapon name, then ReGameDLL's extended fields.
    assert_eq!(deaths.len(), 2, "{deaths:?}");
    for d in &deaths {
        assert_eq!((d.1[0], d.1[1]), (shooter as u8, target as u8), "DeathMsg {:?}", d.1);
        assert_eq!(&d.1[3..8], b"m4a1\0", "the kill was with the rifle bought: DeathMsg {:?}", d.1);
    }
    assert_eq!(deaths[0].1[2], 0, "round 0 aimed at the body: DeathMsg {:?}", deaths[0].1);
    assert_eq!(deaths[1].1[2], 1, "round 1 aimed at the head: no headshot flag in DeathMsg {:?}", deaths[1].1);
    assert_eq!(rounds[1].health.len(), 2, "one bullet to the head kills: {:?}", rounds[1]);
    assert!(text(0, "TextMsg").iter().filter(|t| t.contains("#CTs_Win")).count() == 2, "two #CTs_Win: {:?}", text(0, "TextMsg"));
    assert!(text(0, "TeamScore").iter().any(|t| t.starts_with("CT|") && t.as_bytes().get(3) == Some(&2)), "the CT score never became 2");
    assert!(names(1).iter().any(|n| n == "DeathMsg"), "the target read no DeathMsg");
    for p in &probes {
        assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
    }
}
