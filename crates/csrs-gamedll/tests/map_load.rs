// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6b, milestone M1 (`docs/game-interface.md` section 19): ReGameDLL's own `cs_server.so`, hosted by the
//! Rust engine through `csrs-gamedll`, loads `de_dust2`; the calls it makes and receives must be those of the C
//! reference run, in order and at the same nesting depth, with no unsupported slot, no refused call, no bad
//! argument and no panic. The slot coverage table ("N of 159") is written next to the logs.
//!
//! Task 6b-R (review M3): besides the edict, the main argument and the answer, every further value both logs record
//! is compared: the entity state after `Spawn`, `SetModel`, `SetSize` and `SetOrigin`, `SetAbsBox`'s box, origin
//! and velocity, `Spawn`'s result, `KeyValue`'s `handled`, `MakeVectors`' vectors, `CVarRegister`'s default, flags
//! and value, `CVarSetFloat`'s value, `ServerActivate`'s count, and the game's time at every top-level call. The
//! adapter reads its side back through the store's `Record` accessors, so this checks the C store's field
//! translation against C. The per-key table is `target/gamedll-m1/facts.tsv`.
//!
//! Run it with `scripts/gamedll-m1.sh`, which requires the inputs and runs it with `MALLOC_PERTURB_=255` (the
//! standard form: `malloc` returns zeroed blocks, as in the reference run, so the `ForceCam` difference does not
//! occur) and once with `MALLOC_PERTURB_=1` (a non-zero fill, as a poison check).
//!
//! i686 Linux only, and only with the inputs present (otherwise it says so and passes, unless
//! `CSRS_REQUIRE_INPUTS` is set, as the script sets it):
//! - `CSRS_GAMEDLL`: the library (`target/refs/regamedll-x87/cs_server.so`, built by `scripts/build-ref.sh`);
//! - `GAME_DATA`: the game data root (with `cstrike/` and `valve/`);
//! - `CSRS_CALLLOG` (optional): the reference log, by default `e2e/s05/out/calllog-dust2-v3/calllog.jsonl`, with the
//!   session's random seed in `seed.txt` beside it (task 6c: C seeds from the clock; `rng_oracle` recovers the
//!   seed from the log's own draws, and with it the game's draws are compared too).
//!
//! Output, for inspection: `target/gamedll-m1/` (our log, the reference sequence, the coverage table).
#![cfg(all(target_os = "linux", target_arch = "x86"))]

mod calllog;

use std::path::{Path, PathBuf};

use calllog::{dump, drop_uninitialized_force_cam, ours, reference};

use csrs_engine::{Engine, Settings};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;

/// The string arena (`pStringBase`): ReGameDLL allocates a few hundred strings per map.
const ARENA: usize = 1 << 20;

/// The cvars on the reference server's command line (`e2e/s05/scenario.sh`; `maxplayers` and `sys_ticrate` are
/// settings here).
const REFERENCE_COMMAND_LINE: &[(&str, &str)] =
    &[("mp_freezetime", "0"), ("mp_roundtime", "9"), ("mp_timelimit", "0"), ("mp_limitteams", "0"), ("mp_autoteambalance", "0"), ("sv_cheats", "0")];

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn rust_hosted_map_load_matches_the_c_call_log() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("map_load");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    let reference_log = env_path("CSRS_CALLLOG").unwrap_or_else(|| root().join("e2e/s05/out/calllog-dust2-v3/calllog.jsonl"));
    for p in [&lib, &data, &reference_log] {
        assert!(p.exists(), "missing input: {}", p.display());
    }
    calllog::assert_recorded_with(&calllog::read_pinned(&reference_log).1, &lib);
    // `MALLOC_PERTURB_=255`: glibc's `malloc` returns zeroed blocks, as the reference run's did (review 8.2).
    let zeroed_malloc = std::env::var("MALLOC_PERTURB_").is_ok_and(|v| v == "255");
    let out = root().join("target/gamedll-m1");
    std::fs::create_dir_all(&out).unwrap();

    let res = DirResources::open(&data).expect("game data");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, ARENA).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config { call_log: true, trace: std::env::var_os("CSRS_GAMEDLL_TRACE").is_some(), ..Config::default() }).expect("load the library");
    // Four clients, as the reference server (`ServerActivate(…, 93, 4)`).
    // The reference's own seed (task 6c), so the game's random draws are compared too.
    let seed = calllog::reference_seed(&reference_log);
    assert!(seed.is_some() || !required, "no seed.txt next to the reference log (rng_oracle recovers it)");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, seed.unwrap_or(7));
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_resources(Box::new(res));
    e.init(&mut game);
    // The reference server's command line (`e2e/s05/scenario.sh`), run by Xash after `GameInit` registered the
    // game's cvars and before the map.
    for (k, v) in REFERENCE_COMMAND_LINE {
        e.set_cvar(k, v);
    }
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).unwrap();
    e.load_map(&mut game, "de_dust2", &bsp).expect("map load");

    let r = report::snapshot();
    std::fs::write(out.join("coverage.tsv"), game.coverage()).unwrap();
    std::fs::write(out.join("notes.txt"), r.notes.join("\n")).unwrap();
    std::fs::write(out.join("engine-messages.txt"), e.messages().join("\n")).unwrap();
    let want = reference(&reference_log);
    let mut got = ours(&r.log);
    let force_cam = drop_uninitialized_force_cam(&want, &mut got);
    eprintln!("M1: ForceCam from uninitialized rules members taken out of our log: {force_cam} (MALLOC_PERTURB_=255: {zeroed_malloc})");
    if zeroed_malloc {
        assert_eq!(force_cam, 0, "with zeroed malloc blocks, as in the reference run, no ForceCam difference is expected");
    }
    dump(&out.join("reference.txt"), &want);
    dump(&out.join("ours.txt"), &got);

    let implemented = report::implemented_slots();
    eprintln!(
        "M1: {} calls compared (reference {}), {} of 159 slots implemented, {} called; partial {:?}",
        got.len().min(want.len()),
        want.len(),
        implemented,
        r.slots_called(),
        r.partial.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect::<Vec<_>>()
    );

    assert!(r.panics.is_empty(), "panics: {:?}", r.panics);
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    assert!(unsupported.is_empty(), "unsupported slots called: {unsupported:?}");
    assert_eq!(r.refused_total, 0, "refused calls: {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments: {:?}", r.notes);
    assert_eq!(r.unresolved_strings + r.arena_full, 0, "strings: {:?}", r.notes);
    assert_eq!(r.refused_poisoned, 0);
    eprintln!("M1 strings: {} foreign (outside every known region), {} not UTF-8", r.foreign_strings, r.non_utf8_strings);

    calllog::compare(&want, &got, &out, "", "M1");

    // Teardown as C does it: `ServerDeactivate`, every slot freed through `OnFreeEntPrivateData`, then
    // `GameShutdown`; every private block the game asked for comes back.
    let live = e.store().private_blocks();
    let mark = report::snapshot().log.len();
    e.deactivate(&mut game);
    game.shutdown();
    let r = report::snapshot();
    let tail = &r.log[mark..];
    let freed = tail.iter().filter(|l| l.name == "new.OnFreeEntPrivateData").count();
    eprintln!("M1 teardown: {live} private blocks before, {} after; {freed} OnFreeEntPrivateData; calls: {:?}", e.store().private_blocks(), {
        let mut names: Vec<&str> = tail.iter().map(|l| l.name.as_str()).collect();
        names.dedup();
        names
    });
    assert_eq!(tail.first().map(|l| l.name.as_str()), Some("dll.ServerDeactivate"));
    assert_eq!(tail.last().map(|l| l.name.as_str()), Some("new.GameShutdown"));
    assert_eq!(e.store().private_blocks(), 0, "every private block freed");
    assert!(r.panics.is_empty() && r.refused_total == 0 && r.bad_args.iter().sum::<u64>() == 0, "{:?}", r.notes);
}
