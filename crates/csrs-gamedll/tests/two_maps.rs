// SPDX-License-Identifier: GPL-3.0-or-later
//! Task 6b-R: the real library through a map change and back (review C1, H3; D24 modification 5). ReGameDLL's
//! `cs_server.so`, hosted once, loads `de_dust2`, then a second map (`CSRS_SECOND_MAP`), then `de_dust2` again, each
//! map deactivated through the game before the next. Then the drop orders and a second hosting.
//!
//! **The second map is `de_dust2` again by default**, so the test makes two full map changes on one map. Every other
//! stock map reaches an engine slot the adapter does not implement yet, and the fail-stop of review M1 ends the
//! process there with the report line, as designed (measured in 6b-R): `de_inferno` and `de_dust` `pfnTraceLine`,
//! `de_aztec`, `de_train`, `de_nuke` and `de_vertigo` `pfnModelFrames`, `de_cbble` `pfnFindEntityByString`,
//! `cs_office` `pfnGetModelPtr`. A distinct second map waits for those slots (task 6c); set `CSRS_SECOND_MAP` then.
//!
//! What must hold:
//! - every map loads with no panic, unsupported slot, refused call, bad argument or unreadable string;
//! - each deactivation returns every private block through `OnFreeEntPrivateData`;
//! - the string arena is reused across maps (D24, modification 1): loading `de_dust2` again allocates no block beyond
//!   what the first two maps needed, and the strings of the current map read back;
//! - the loads after a map change make the same calls, call for call (names and depth). The first load makes more
//!   (ReGameDLL's one-time initialization); no C level-change log exists to compare that with (open item);
//! - dropping the engine (with its store) before the game, then the game, frees nothing the library has seen: the
//!   thread's edict region stays taken for good, and a second `dlopen` hosting in this process is refused (rule 6).
//!
//! Its own test binary, so its own process: the library is hosted once per process. i686 Linux only, run by
//! `scripts/gamedll-m1.sh` under `MALLOC_PERTURB_=255` and `MALLOC_PERTURB_=1`, with freed memory poisoned.
#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::path::PathBuf;

use csrs_engine::{Engine, Settings};
use csrs_game::{EntityStore, Record, StringStore};
use csrs_gamedll::library::SharedObject;
use csrs_gamedll::{report, CEdictStore, CGame, Config, OpenError, StoreError};
use csrs_host::files::DirResources;

/// The arena's first block: deliberately small (1 KiB; ReGameDLL allocates about 4 KB of strings for `de_dust2`), so
/// the arena must grow during the first load and the reuse on the next ones is visible.
const ARENA: usize = 1024;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The names and depths of a log slice, the `ForceCam` message aside: ReGameDLL compares three rules members its
/// constructor never sets (review 8.2), so whether a load sends it depends on what `malloc` returned; `force_cam` is
/// the `MessageBegin` argument that starts it (`2 <id>`).
fn shape(log: &[report::LogLine], force_cam: Option<&str>) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut skip = false;
    for l in log {
        if l.name == "eng.MessageBegin" && l.arg.as_deref().is_some() && l.arg.as_deref() == force_cam {
            skip = true;
            continue;
        }
        if skip && l.name == "eng.MessageEnd" {
            skip = false;
            continue;
        }
        if !skip {
            out.push((l.depth, l.name.clone()));
        }
    }
    out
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

#[test]
fn the_real_library_through_two_maps_and_back() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("two_maps");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    let second = std::env::var("CSRS_SECOND_MAP").unwrap_or_else(|_| "de_dust2".into());
    let res = DirResources::open(&data).expect("game data");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, ARENA).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config { call_log: true, ..Config::default() }).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, 7);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_resources(Box::new(res));
    e.init(&mut game);
    clean("init");

    let mut ranges = Vec::new();
    let mut arena = Vec::new();
    for map in ["de_dust2", second.as_str(), "de_dust2"] {
        let bsp = std::fs::read(data.join(format!("cstrike/maps/{map}.bsp"))).unwrap_or_else(|err| panic!("{map}: {err}"));
        let mark = report::snapshot().log.len();
        e.load_map(&mut game, map, &bsp).unwrap_or_else(|err| panic!("{map}: {err}"));
        clean(map);
        ranges.push((mark, report::snapshot().log.len()));
        let (used, allocated) = e.store().arena_usage();
        arena.push((map, used, allocated, e.store().arena_blocks()));
        // The world's strings read back after the map change.
        let world = e.store().get(0).unwrap();
        assert_eq!(e.store().string(world.classname()), "worldspawn", "{map}");
        assert_eq!(e.store().string(world.model()), format!("maps/{map}.bsp"), "{map}");
        let live = e.store().private_blocks();
        e.deactivate(&mut game);
        clean(map);
        assert_eq!(e.store().private_blocks(), 0, "{map}: every private block freed ({live} before)");
        eprintln!("two maps: {map}: arena {used} of {allocated} bytes in {} blocks, {live} private blocks freed", arena.last().unwrap().3);
    }
    let r = report::snapshot();
    // ReGameDLL registers its user messages during the first load, so the `ForceCam` id is known only now.
    let force_cam = r.log.iter().find(|l| l.name == "eng.RegUserMsg" && l.arg.as_deref() == Some("ForceCam")).and_then(|l| l.result.clone()).map(|id| format!("2 {id}"));
    let shapes: Vec<_> = ranges.iter().map(|&(a, b)| shape(&r.log[a..b], force_cam.as_deref())).collect();
    eprintln!("two maps: calls per load: {:?}", shapes.iter().map(Vec::len).collect::<Vec<_>>());
    eprintln!("two maps: strings: {} foreign (outside every known region), {} not UTF-8", r.foreign_strings, r.non_utf8_strings);

    // The arena: grown during the first load (its first block is small), never beyond what the first two maps needed.
    assert!(arena[0].3 > 1, "the arena grew during the first load: {arena:?}");
    assert_eq!(arena[2].2, arena[0].2.max(arena[1].2), "de_dust2 again allocates nothing new: {arena:?}");
    assert_eq!(arena[2].1, arena[0].1, "the same strings in use for the same map: {arena:?}");

    // The loads after a map change make the same calls, call for call. The first load makes more: ReGameDLL's
    // one-time initialization, guarded by statics that outlive a map in C as well (the 84 user messages, its server
    // commands, the bot profiles and their random draws). No C level-change recording exists to compare that part
    // with (open item); the differing counts are printed.
    let count = |v: &[(u32, String)]| {
        let mut m = std::collections::BTreeMap::<String, u32>::new();
        for (_, n) in v {
            *m.entry(n.clone()).or_default() += 1;
        }
        m
    };
    let (first, later) = (count(&shapes[0]), count(&shapes[1]));
    let names: std::collections::BTreeSet<&String> = first.keys().chain(later.keys()).collect();
    let one_time: Vec<String> = names
        .into_iter()
        .filter_map(|k| {
            let (a, b) = (first.get(k).copied().unwrap_or(0), later.get(k).copied().unwrap_or(0));
            (a != b).then(|| format!("{k} {a}/{b}"))
        })
        .collect();
    eprintln!("two maps: first load only (first/later calls): {}", one_time.join(", "));
    let (a, b) = (&shapes[1], &shapes[2]);
    if let Some(i) = a.iter().zip(b).position(|(x, y)| x != y).or((a.len() != b.len()).then_some(a.len().min(b.len()))) {
        let show = |v: &[(u32, String)]| v.iter().skip(i.saturating_sub(6)).take(12).map(|(d, n)| format!("{}{n}", "  ".repeat(*d as usize))).collect::<Vec<_>>().join("\n");
        panic!("the third load differs from the second at call {i} ({} vs {} calls):\n-- second\n{}\n-- third\n{}", a.len(), b.len(), show(a), show(b));
    }

    // Drop orders: the engine (and its store) first, then the game; under a real library nothing is freed.
    game.shutdown();
    clean("shutdown");
    drop(e);
    drop(game);
    assert_eq!(CEdictStore::new(16, 1024).unwrap_err(), StoreError::RegionInUse, "the hosted library's memory is kept for good");
    // A second hosting in this process is refused, before anything is loaded.
    assert!(matches!(SharedObject::open(&lib), Err(OpenError::AlreadyHosted)), "one hosting per process");
}
