// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6c: level changes between **distinct** maps, compared with the C engine's own level changes. ReGameDLL's
//! `cs_server.so`, hosted once by the Rust engine, runs the session the reference recorded with the engine's own
//! `changelevel` (`e2e/s05/scenarios/calllog-levels.scn`): `de_dust2`, `de_inferno`, `de_aztec`, `de_cbble`,
//! `cs_office`, `de_inferno` again, `de_dust2` again. The maps come from the reference log itself.
//!
//! For every load, the calls are those of the C reference, as M1 compares them (`calllog::compare`): call for call
//! in order and depth, then edict, argument and answer, then every fact both logs record, the game's random draws
//! included. A load begins at the level change's `ServerDeactivate` (the first at the start of the log) and ends at
//! its `CreateBaseline`; the first is a `map` ([`Engine::load_map`]), the others `changelevel`
//! ([`Engine::change_level`]). Between loads, the frames the reference ran are replayed with its own frame lengths
//! (its `frame` records: C's follow the wall clock) and compared the same way, so the level change happens on the
//! same frame, at the same game time, with the generator in the same state. The engine is seeded with the reference
//! session's seed (`seed.txt` next to the log, recovered by `rng_oracle`; C seeds from the clock). Every fact only
//! the reference records must be on `calllog::JUSTIFIED`, with its reason.
//!
//! Memory the library has seen is kept for the process (rule 7, review C1), so what is retained must stay bounded:
//! - every private block comes back at each deactivation, and every lent file is returned;
//! - the string arena grows only while a map needs more than any map before it; a map loaded again allocates nothing
//!   new and uses what it used the first time;
//! - the studio data `GetModelPtr` hands out grows only for models not seen before: a map loaded again adds none.
//!
//! Inputs as for M1 (`scripts/gamedll-m1.sh`): `CSRS_GAMEDLL`, `GAME_DATA`, and `CSRS_LEVELS_LOG` (default
//! `e2e/s05/out/calllog-levels-v1/calllog.jsonl`, recorded with `e2e/s05/scenarios/calllog-levels.scn`) with its
//! `seed.txt`. i686 Linux only; its own process (one hosting per process).
#![cfg(all(target_os = "linux", target_arch = "x86"))]

mod calllog;

use std::path::{Path, PathBuf};

use csrs_engine::{Engine, Settings};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;

/// A small first arena block, so growth during the first loads and reuse on the later ones are visible.
const ARENA: usize = 1024;

/// As in M1: the reference server's command line (`e2e/s05/scenario.sh`).
const REFERENCE_COMMAND_LINE: &[(&str, &str)] =
    &[("mp_freezetime", "0"), ("mp_roundtime", "9"), ("mp_timelimit", "0"), ("mp_limitteams", "0"), ("mp_autoteambalance", "0"), ("sv_cheats", "0")];

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn clean(stage: &str) {
    let r = report::snapshot();
    assert!(r.panics.is_empty(), "{stage}: panics {:?}", r.panics);
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    assert!(unsupported.is_empty(), "{stage}: unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "{stage}: refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "{stage}: bad arguments {:?}", r.notes);
    assert_eq!(r.unresolved_strings + r.arena_full, 0, "{stage}: strings {:?}", r.notes);
}

/// What the hosting retains after one load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Retained {
    arena_used: usize,
    arena_allocated: usize,
    arena_blocks: usize,
    studio_blocks: usize,
    studio_bytes: usize,
}

#[test]
fn rust_hosted_level_changes_match_the_c_reference() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("level_changes");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    let log = env_path("CSRS_LEVELS_LOG").unwrap_or_else(|| root().join("e2e/s05/out/calllog-levels-v1/calllog.jsonl"));
    if !log.exists() {
        assert!(!required, "missing input: {}", log.display());
        csrs_gamedll::report::skipped(module_path!(), &format!("no level-change reference log at {}", log.display()));
        return;
    }
    calllog::assert_recorded_with(&calllog::read_pinned(&log).1, &lib);
    let loads = calllog::reference_loads(&log);
    let maps: Vec<&str> = loads.iter().map(|l| l.map.as_str()).collect();
    eprintln!("levels: the reference loads {maps:?}");
    // The acceptance asks for distinct maps and for returns to maps loaded before, not one map loaded again.
    let distinct: std::collections::BTreeSet<&str> = maps.iter().copied().collect();
    assert!(distinct.len() >= 5, "at least five distinct maps: {maps:?}");
    assert!(maps.windows(2).all(|w| w[0] != w[1]), "every level change goes to another map: {maps:?}");
    assert!(maps.iter().enumerate().any(|(i, m)| maps[..i].contains(m)), "a return to a map loaded before: {maps:?}");
    let out = root().join("target/gamedll-levels");
    std::fs::create_dir_all(&out).unwrap();

    let res = DirResources::open(&data).expect("game data");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, ARENA).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config { call_log: true, ..Config::default() }).expect("load the library");
    // The reference's own seed (task 6c), so the game's random draws are compared too.
    let seed = calllog::reference_seed(&log);
    assert!(seed.is_some() || !required, "no seed.txt next to the reference log (rng_oracle recovers it)");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, seed.unwrap_or(7));
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_resources(Box::new(res));
    e.init(&mut game);
    for (k, v) in REFERENCE_COMMAND_LINE {
        e.set_cvar(k, v);
    }
    clean("init");

    let mut ranges = Vec::new();
    let mut retained: Vec<Retained> = Vec::new();
    let mut frame_ranges = Vec::new();
    let mut live_before = Vec::new();
    for (k, load) in loads.iter().enumerate() {
        // The first load includes the library's `GameInit`, as the reference's first segment does (M1).
        let mut mark = 0;
        if k > 0 {
            // The frames the reference ran on the map before, replayed with its frame lengths (C's follow the wall
            // clock), so the game's time, timers and random draws stay in step; then compared like the loads.
            let fm = report::snapshot().log.len();
            for &(_, ft) in &loads[k - 1].frames {
                let ft = f64::from(ft);
                e.server_frame(&mut game, csrs_engine::time::HostFrame { realtime: e.realtime() + ft, frametime: ft }, &[]);
            }
            clean(&format!("{} frames", loads[k - 1].map));
            frame_ranges.push((fm, report::snapshot().log.len()));
            live_before.push(e.store().private_blocks());
            mark = report::snapshot().log.len();
        }
        let bsp = std::fs::read(data.join(format!("cstrike/maps/{}.bsp", load.map))).unwrap_or_else(|err| panic!("{}: {err}", load.map));
        if k == 0 {
            e.load_map(&mut game, &load.map, &bsp)
        } else {
            e.change_level(&mut game, &load.map, &bsp)
        }
        .unwrap_or_else(|err| panic!("{}: {err}", load.map));
        clean(&load.map);
        assert_eq!(e.store().lent_files(), 0, "{}: every lent file returned", load.map);
        ranges.push((mark, report::snapshot().log.len()));
        let (arena_used, arena_allocated) = e.store().arena_usage();
        let (studio_blocks, studio_bytes) = game.studio_usage();
        retained.push(Retained { arena_used, arena_allocated, arena_blocks: e.store().arena_blocks(), studio_blocks, studio_bytes });
        eprintln!("levels: load {k} {}: {:?}", load.map, retained[k]);
    }
    eprintln!("levels: frames replayed between loads: {:?}", loads.iter().map(|l| l.frames.len()).collect::<Vec<_>>());

    // Every load, compared with the reference's.
    let r = report::snapshot();
    let force_cam = loads[0].calls.iter().find(|c| c.name == "eng.RegUserMsg" && c.arg.as_deref() == Some("ForceCam")).and_then(|c| c.result.clone()).expect("ForceCam registered");
    let mut force_cam_dropped = Vec::new();
    let mut totals = (0u32, 0u32, 0u32);
    let mut only_ref: std::collections::BTreeMap<(String, String), u32> = Default::default();
    for (k, (load, &(a, b))) in loads.iter().zip(&ranges).enumerate() {
        let mut got = calllog::ours(&r.log[a..b]);
        // M1's named difference (`calllog::drop_force_cam`), at every load: each load makes a new rules object whose
        // camera members are never initialised, and here even the first may come from reused heap, because this
        // process has parsed the whole reference before loading the library (glibc's thread cache hands freed blocks
        // back without the `MALLOC_PERTURB_` fill [inferred]). M1 keeps the strict form for the first load.
        let dropped = calllog::drop_force_cam(&load.calls, &mut got, &force_cam);
        force_cam_dropped.push(dropped);
        if k > 0 {
            // The level change gave back every private block of the map before it.
            let freed = got.iter().take_while(|c| c.name != "dll.ResetGlobalState").filter(|c| c.name == "new.OnFreeEntPrivateData").count();
            assert_eq!(freed, live_before[k - 1], "{}: every private block freed at the level change", loads[k - 1].map);
        }
        let tag = format!("load{k}-{}-", load.map);
        calllog::dump(&out.join(format!("{tag}reference.txt")), &load.calls);
        calllog::dump(&out.join(format!("{tag}ours.txt")), &got);
        let s = calllog::compare(&load.calls, &got, &out, &tag, &format!("levels: load {k} {}", load.map));
        totals.0 += load.calls.len() as u32;
        totals.1 += s.facts.0;
        totals.2 += s.facts.1;
        for (key, n) in s.only_ref {
            *only_ref.entry(key).or_default() += n;
        }
        // The frames after it, up to the next level change.
        if let Some(&(fa, fb)) = frame_ranges.get(k) {
            let mut got = calllog::ours(&r.log[fa..fb]);
            let dropped = calllog::drop_force_cam(&load.frame_calls, &mut got, &force_cam);
            let tag = format!("frames{k}-{}-", load.map);
            calllog::dump(&out.join(format!("{tag}reference.txt")), &load.frame_calls);
            calllog::dump(&out.join(format!("{tag}ours.txt")), &got);
            let s = calllog::compare(&load.frame_calls, &got, &out, &tag, &format!("levels: frames after load {k} {} ({} frames)", load.map, load.frames.len()));
            totals.0 += load.frame_calls.len() as u32;
            totals.1 += s.facts.0;
            totals.2 += s.facts.1;
            for (key, n) in s.only_ref {
                *only_ref.entry(key).or_default() += n;
            }
            force_cam_dropped.push(dropped);
        }
    }
    eprintln!(
        "levels: {} loads, {} calls equal in order and depth; facts {}/{} equal; {} (function, key) pairs recorded only by the reference",
        loads.len(),
        totals.0,
        totals.1,
        totals.2,
        only_ref.len()
    );

    eprintln!("levels: ForceCam from uninitialised rules members taken out of our log, per load: {force_cam_dropped:?}");
    let mut table = String::from("function\tkey\tcalls (all loads and frames)\n");
    for ((f, k), n) in &only_ref {
        table.push_str(&format!("{f}\t{k}\t{n}\n"));
    }
    std::fs::write(out.join("only-reference.tsv"), table).unwrap();

    // Bounded retention.
    for (k, load) in loads.iter().enumerate() {
        let before = &retained[..k];
        let max_before = before.iter().map(|r| r.arena_allocated).max().unwrap_or(0);
        if let Some(first) = loads[..k].iter().position(|l| l.map == load.map) {
            assert_eq!(retained[k].arena_used, retained[first].arena_used, "{}: the same strings as on its first load", load.map);
            assert_eq!(retained[k].arena_allocated, max_before, "{}: loaded again, the arena allocates nothing new", load.map);
            assert_eq!(retained[k].studio_blocks, retained[k - 1].studio_blocks, "{}: loaded again, no new studio data", load.map);
        } else if retained[k].arena_allocated > max_before {
            assert!(retained[k].arena_used > before.iter().map(|r| r.arena_used).max().unwrap_or(0), "{}: grows only past the largest map before", load.map);
        }
    }

    // Teardown, then the hosting's memory is kept (rule 7).
    e.deactivate(&mut game);
    assert_eq!(e.store().private_blocks(), 0);
    game.shutdown();
    clean("shutdown");
}
