// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6c (M2): a client in ReGameDLL hosted by the Rust engine, and the movement path through the library's own
//! `PM_Move`. One client joins `de_dust2` directly (`ClientConnect`, `ClientPutInServer`: the library makes its
//! `CBasePlayer`, which its `PM_Move` dereferences), picks a team and a class through `ClientCommand` (`jointeam`,
//! `joinclass`), spawns at the "Game commencing" restart and sends commands. Every command runs `CmdStart`,
//! `PlayerPreThink`, `PM_Move`, `PlayerPostThink` and `CmdEnd` in the library; `PM_Move`'s callbacks are answered by
//! the engine's native movement world (`csrs-gamedll`'s `pmove` trampolines).
//!
//! The check is differential (`Config::compare_movement`): before each `PM_Move`, the Rust port of the same movement
//! code (`csrs_pmove`, bit-exact with ReGameDLL on the S2 corpus) runs on a copy of the state, with a copy of the
//! generator, on the same world. After the library returns, the two results must be equal field for field, with the
//! same random draws and the same sounds. Equal means the trampolines give the library exactly the answers the port
//! gets from the world it was verified against.
//!
//! The comparison is strict for the SSE2 build of the library (D14: the bit-for-bit reference,
//! `docs/float-determinism.md`). The x87 build rounds intermediates differently and is a diagnostic reference only:
//! with `CSRS_MOVE_REFERENCE=diagnostic` the differences are counted and printed, not failed.
//!
//! Inputs: `CSRS_GAMEDLL`, `GAME_DATA` (as M1), `CSRS_MOVE_REFERENCE` (`strict`, the default, or `diagnostic`).
//! i686 Linux only; its own process (one hosting per process).
#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::path::PathBuf;

use csrs_engine::{Engine, Settings};
use csrs_game::{ClientId, EntityStore, Record, UserCmd};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

fn clean(stage: &str) {
    let r = report::snapshot();
    assert!(r.panics.is_empty(), "{stage}: panics {:?}", r.panics);
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    assert!(unsupported.is_empty(), "{stage}: unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "{stage}: refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "{stage}: bad arguments {:?}", r.notes);
    assert!(r.notes.iter().all(|n| !n.contains("PM_Move")), "{stage}: {:?}", r.notes);
}

#[test]
fn a_client_moves_through_the_library_pm_move_as_the_rust_port_does() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("client_move");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    let res = DirResources::open(&data).expect("game data");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, 1 << 16).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config { compare_movement: true, ..Config::default() }).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, 7);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_resources(Box::new(res));
    e.init(&mut game);
    e.set_cvar("mp_freezetime", "0");
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");
    clean("load");

    // A few frames first: the command clock reads a `connecttime` of 0 as unset (`CmdClock::check`), and a real
    // host never connects at realtime 0.
    for _ in 0..10 {
        e.frame_with(&mut game, &[]);
    }
    let c = ClientId(0);
    e.connect(&mut game, c, "player").expect("the library accepts the client");
    e.begin(&mut game, c);
    clean("connect");

    let player = |e: &Engine<CEdictStore>| {
        let r = e.store().get(1).expect("the player record");
        format!("origin {:?} movetype {:?} iuser1 {} flags {:?}", r.origin(), r.movetype(), r.iuser()[0], r.flags())
    };
    eprintln!("client_move: joining {}", player(&e));
    // A new player is an observer until it picks a team and a class (the VGUI menu's commands). Its `PreThink`
    // (CS's joining state machine) runs only for commands it sends (`SV_RunCmd`), so idle commands come around the
    // menu commands, as from a real client; with one player, the spawn waits for the "Game commencing" restart.
    let idle = |e: &mut Engine<CEdictStore>, game: &mut _, n: u32| {
        for _ in 0..n {
            e.frame_with(game, &[(c, UserCmd { msec: 10, ..UserCmd::default() }, 0)]);
        }
    };
    idle(&mut e, &mut game, 50);
    e.client_command(&mut game, c, "jointeam 2");
    e.client_command(&mut game, c, "joinclass 1");
    let r = report::snapshot();
    eprintln!("client_move: after the commands Cmd_Argv {} {}", r.calls[83], player(&e));
    for k in 0..6 {
        idle(&mut e, &mut game, 100);
        eprintln!("client_move: second {k} time {:.2} {}", e.time(), player(&e));
    }
    clean("join");
    let walk = |e: &Engine<CEdictStore>| e.store().get(1).map(|r| r.movetype().0) == Some(3);
    eprintln!("client_move: before {}", player(&e));
    assert!(walk(&e), "the player walks (MOVETYPE_WALK) after joining");
    // Frames of commands: standing, forward, strafing while turning, jumping, crouching.
    let mut seed = 1u32;
    for k in 0..400u32 {
        let mut cmd = UserCmd { msec: 10, ..UserCmd::default() };
        match k / 80 {
            0 => {}
            1 => cmd.forwardmove = 250.0,
            2 => {
                cmd.sidemove = 250.0;
                cmd.viewangles = [0.0, (k % 80) as f32 * 4.5, 0.0];
            }
            3 => {
                cmd.forwardmove = 250.0;
                cmd.buttons = if k % 20 < 2 { 2 } else { 0 }; // IN_JUMP
            }
            _ => {
                cmd.forwardmove = -250.0;
                cmd.buttons = 4; // IN_DUCK
            }
        }
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        e.frame_with(&mut game, &[(c, cmd, seed)]);
    }
    clean("moves");
    eprintln!("client_move: after {}", player(&e));

    assert_eq!(e.clients()[0].cmd_clock.warns, 0, "no command refused by the speed-hack gate");
    let r = report::snapshot();
    eprintln!(
        "client_move: PM_Move applied {}, compared {}, differing {}: {:?}",
        r.movement_runs, r.movement_compared, r.movement_differing, r.movement_differences
    );
    assert!(r.movement_runs >= 400, "every command ran the library's PM_Move");
    assert_eq!(r.movement_compared, r.movement_runs);
    match std::env::var("CSRS_MOVE_REFERENCE").as_deref() {
        Ok("diagnostic") => eprintln!("client_move: diagnostic reference, {} of {} commands differ", r.movement_differing, r.movement_runs),
        Ok("strict") | Err(_) => assert_eq!(
            r.movement_differing, 0,
            "the library and the port differ (a strict comparison needs the SSE2 build, D14; CSRS_MOVE_REFERENCE=diagnostic for x87): {:?}",
            r.movement_differences
        ),
        Ok(other) => panic!("CSRS_MOVE_REFERENCE is strict or diagnostic, not {other}"),
    }
}
