// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6c (M2): S3's headless client (`csrs-probe`, the client-side code the browser verifiers use) joins
//! ReGameDLL hosted by the Rust engine, over the engine's in-memory transport, with the game data's own
//! `delta.lst` and the native port of ReGameDLL's delta encoders (`csrs_delta::encoders::ReGame`).
//!
//! Everything a frame carries now comes from the library: the baselines (`CreateBaseline`), the visibility
//! (`SetupVisibility` with `SetFatPVS`/`SetFatPAS`), each entity (`AddToFullPack` with `CheckVisibility`), the client
//! data (`UpdateClientData`) and the predicted weapons (`GetWeaponData`, the probe sends `cl_lw 1`). These run with
//! the engine's read-only query lent: an engine slot that would change the simulation is refused, and the check
//! below requires that none was.
//!
//! The probe signs on (handshake, resources, `spawn`, `begin`), picks a team and a class through string commands,
//! spawns, then walks. It must decode every message and apply every delta frame, and every entity, the player
//! included, must decode to the server's own origin at the wire's precision. The player must be seen moving in its
//! packet entities and in the client data. (Its origin is in its own packet entities because, as in C, the map
//! spawn unlinked ReGameDLL's delta encoders, `Player_Encode` among them: `Engine::set_delta`.)
//!
//! Inputs: `CSRS_GAMEDLL`, `GAME_DATA` (as M1). i686 Linux only; its own process (one hosting per process).
#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::path::PathBuf;

use csrs_delta::encoders::ReGame;
use csrs_delta::table::Tables;
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_engine::{Engine, Settings};
use csrs_engine::Resources;
use csrs_game::{EntityStore, Record};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;
use csrs_msg::svc::Svc;
use csrs_probe::{Command, Probe};

const IN_FORWARD: u16 = 1 << 3;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

fn clean(stage: &str) {
    let r = report::snapshot();
    let refused: Vec<_> = r.refused.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    eprintln!("client_net: {stage}: refused by slot {refused:?}");
    assert!(r.panics.is_empty(), "{stage}: panics {:?}", r.panics);
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    assert!(unsupported.is_empty(), "{stage}: unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "{stage}: refused calls (a network event asked for more than a query?) {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "{stage}: bad arguments {:?}", r.notes);
}

#[test]
fn the_headless_client_joins_the_library_and_walks_with_every_frame_applied() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("client_net");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    let res = DirResources::open(&data).expect("game data");
    let tables = Tables::from_delta_lst(&res.load("delta.lst").expect("delta.lst")).expect("delta.lst parses");
    let files = DirResources::open(&data).expect("game data");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, 1 << 16).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config::default()).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, 7);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_resources(Box::new(res));
    e.set_delta(tables.clone(), Box::new(ReGame::new(-1)));
    e.init(&mut game);
    e.set_cvar("mp_freezetime", "0");
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");
    clean("load");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 };
    let mut clock = ManualClock(50.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut p = Probe::new("\\name\\probe\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1", tables, 77);
    p.set_files(Box::new(move |path| files.load(path)));
    for d in p.start() {
        tr.inbox.push_back((peer, d));
    }

    let mut joined_at = None;
    let mut moving_since = None;
    let mut client_origins = Vec::new();
    let mut worst = 0.0f32;
    let mut worst_cd = 0.0f32;
    let mut player_positions = Vec::new();
    // Host frame time before and after the player walks: (total, frames, slowest).
    let mut frame_time = [(0.0f64, 0u32, 0.0f64); 2];
    let frames: u32 = std::env::var("CSRS_NET_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
    for frame in 0..frames {
        if p.active() && joined_at.is_none() {
            p.queue_command("jointeam 2");
            p.queue_command("joinclass 1");
            joined_at = Some(frame);
        }
        // Walk once the restart has spawned the player (it walks: MOVETYPE_WALK).
        let walking = e.store().get(1).is_some_and(|r| r.movetype().0 == 3);
        if walking && moving_since.is_none() {
            moving_since = Some(frame);
        }
        if p.active() {
            let fwd = moving_since.is_some_and(|m| (frame - m) % 200 < 120);
            p.set_command(Command { msec: 10, forwardmove: if fwd { 250.0 } else { 0.0 }, buttons: if fwd { IN_FORWARD } else { 0 }, ..Command::default() });
        }
        if let Some(d) = p.tick() {
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            let t0 = std::time::Instant::now();
            net.frame(&mut e, &mut game, &mut tr, f);
            let dt = t0.elapsed().as_secs_f64();
            let k = usize::from(moving_since.is_some());
            frame_time[k].0 += dt;
            frame_time[k].1 += 1;
            frame_time[k].2 = frame_time[k].2.max(dt);
        }
        let before = p.log.len();
        for (_, d) in std::mem::take(&mut tr.outbox) {
            for reply in p.receive(&d) {
                tr.inbox.push_back((peer, reply));
            }
        }
        let fresh = p.log[before..].iter().any(|r| matches!(r.msg, Svc::PacketEntities(_)));
        if fresh && moving_since.is_some() {
            for x in p.entities() {
                let Some(r) = e.store().get(x.number as usize) else { continue };
                if x.number == 1 {
                    player_positions.push(x.origin);
                }
                for (a, b) in r.origin().iter().zip(x.origin) {
                    worst = worst.max((a - b).abs());
                }
            }
            if let (Some(o), Some(r)) = (p.clientdata_origin(), e.store().get(1)) {
                for (a, b) in r.origin().iter().zip(o) {
                    worst_cd = worst_cd.max((a - b).abs());
                }
                client_origins.push(o);
            }
        }
    }
    clean("session");
    for (k, (t, n, m)) in frame_time.iter().enumerate() {
        eprintln!("client_net: frames {}: {n}, mean {:.3} ms, slowest {:.3} ms", ["before walking", "walking"][k], t * 1e3 / f64::from((*n).max(1)), m * 1e3);
    }

    let r = report::snapshot();
    let calls = |name: &str| r.game_calls.get(name).copied().unwrap_or(0);
    eprintln!(
        "client_net: sent {:?}; joined at frame {joined_at:?}, walking from {moving_since:?}; CreateBaseline {}, SetupVisibility {}, AddToFullPack {}, CheckVisibility {}, UpdateClientData {}, GetWeaponData {}",
        &p.sent_commands[..p.sent_commands.len().min(8)],
        calls("dll.CreateBaseline"),
        calls("dll.SetupVisibility"),
        calls("dll.AddToFullPack"),
        r.calls[126],
        calls("dll.UpdateClientData"),
        calls("dll.GetWeaponData"),
    );
    // GetModelPtr (every PostThink, through SetAnimation) reads each model's file once (a read per call made a
    // walking frame 100 times slower).
    let (studio_blocks, _) = game.studio_usage();
    assert!(r.studio_reads as usize <= studio_blocks.max(1), "{} model reads for {studio_blocks} models", r.studio_reads);
    // The game's cvar_t mirrors are copied only when a variable changed or one was linked: each sync has a cause in
    // the engine's change counter or the linked count (copied before every call, they were 40% of a frame's work).
    let causes = e.cvars().generation() + r.cvars_linked as u64 + 1;
    let all_calls: u64 = r.game_calls.values().sum();
    eprintln!("client_net: cvar syncs {} for {all_calls} calls (generation {}, {} linked)", r.cvar_syncs, e.cvars().generation(), r.cvars_linked);
    assert!(r.cvar_syncs >= 1 && r.cvar_syncs <= causes, "{} cvar syncs, at most {causes} changes", r.cvar_syncs);
    assert!(calls("dll.PlayerPostThink") > 400, "PostThink {}", calls("dll.PlayerPostThink"));
    assert!(p.active(), "state {:?}; sent {:?}", p.state(), p.sent_commands);
    // With the game files, the probe also answers the library's consistency list (`ForceUnmodified`) before `spawn`.
    assert_eq!(&p.sent_commands[..5], ["new", "sendres 1", "fileconsistency 63", "spawn 1", "begin"]);
    assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
    assert_eq!(p.refused, 0);
    assert_eq!(net.dropped_packets, 0);
    let (mut full, mut delta) = (0, 0);
    for m in &p.log {
        if let Svc::PacketEntities(pe) = &m.msg {
            assert!(pe.applied, "a frame the client could not apply at sequence {}", m.sequence);
            if pe.delta_from.is_some() {
                delta += 1;
            } else {
                full += 1;
            }
        }
    }
    eprintln!("client_net: packet entities {full} full, {delta} delta; worst origin difference: entities {worst}, client data {worst_cd}");
    assert!(full >= 1 && delta > 100, "full {full}, delta {delta}");
    assert!(moving_since.is_some(), "the player never spawned walking");
    assert_eq!(e.encoders_unlinked(), ["Entity_Encode", "Custom_Encode", "Player_Encode"], "the spawn unlinked the game's encoders");
    let spawn = player_positions.first().copied().expect("the player is in its own frames");
    assert!(player_positions.iter().any(|o| o != &spawn), "the player is never seen moving in its packet entities");
    let first = client_origins.first().copied().expect("client data with an origin");
    assert!(client_origins.iter().any(|o| o != &first), "the client data never shows the player moving");
    assert!(worst <= 0.125, "decoded origins differ from the server's by up to {worst}");
    assert!(worst_cd <= 0.125, "the decoded client data origin differs from the server's by up to {worst_cd}");
}
