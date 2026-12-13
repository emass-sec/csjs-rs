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
//! - `CSRS_CALLLOG` (optional): the reference log, by default `e2e/s05/out/calllog-dust2-v3/calllog.jsonl`.
//!
//! Output, for inspection: `target/gamedll-m1/` (our log, the reference sequence, the coverage table).
#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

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

/// One call of a log: depth, name (`dll.KeyValue`, `eng.PrecacheModel`, …), and what both logs can record about it:
/// the edict as `index.serial`, the main argument and the answer, written the same way on both sides; and the further
/// values (facts, review M3), flattened as `t`, `a.<key>`, `r.<key>`, `r.st.<key>`.
#[derive(Clone, Debug, Default)]
struct Call {
    depth: u32,
    name: String,
    entity: Option<String>,
    arg: Option<String>,
    result: Option<String>,
    facts: std::collections::BTreeMap<String, String>,
}

/// The argument keys the columns above already cover, not repeated as facts.
const COVERED: &[&str] = &["a.e", "a.name", "a.key", "a.val", "a.cls", "a.s", "a.m", "a.text"];

/// A reference value written as the adapter writes facts: numbers in the shortest `f32` form (integers as
/// integers), vectors as numbers separated by spaces, strings as they are. Arrays of anything else are not facts.
fn fact_text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Number(_) => Some(num(v)),
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Null => Some("null".into()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Array(a) if a.iter().all(|x| x.is_number()) => Some(a.iter().map(num).collect::<Vec<_>>().join(" ")),
        _ => None,
    }
}

/// `prefix.<key>` for every key of the object `v`, objects flattened.
fn flatten(prefix: &str, v: &serde_json::Value, out: &mut std::collections::BTreeMap<String, String>) {
    let Some(o) = v.as_object() else { return };
    for (k, x) in o {
        let key = format!("{prefix}.{k}");
        if x.is_object() {
            flatten(&key, x, out);
        } else if let Some(t) = fact_text(x) {
            if !COVERED.contains(&key.as_str()) {
                out.insert(key, t);
            }
        }
    }
}

/// A number as `csrs-gamedll` logs it: the shortest form of the `f32`.
fn num(v: &serde_json::Value) -> String {
    match v.as_i64() {
        Some(i) if v.is_i64() || v.is_u64() => i.to_string(),
        _ => format!("{}", v.as_f64().unwrap_or(f64::NAN) as f32),
    }
}

fn s(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

/// The edict of a reference record: `index.serial:classname` → `index.serial`.
fn edict(v: &serde_json::Value) -> Option<String> {
    v.as_str().map(|e| e.split(':').next().unwrap_or(e).to_owned())
}

/// The main argument, written as `csrs-gamedll` logs it.
fn c_arg(name: &str, a: &serde_json::Value) -> Option<String> {
    Some(match name {
        "dll.KeyValue" => format!("{}={}", a["key"].as_str()?, a["val"].as_str()?),
        "eng.AllocString" | "eng.ServerPrint" | "eng.ServerCommand" => s(&a["s"])?,
        "eng.CreateNamedEntity" => s(&a["cls"])?,
        "eng.SetModel" => s(&a["m"])?,
        "eng.AlertMessage" => s(&a["text"])?,
        "eng.LightStyle" => format!("{} {}", num(&a["style"]), a["val"].as_str()?),
        "eng.MessageBegin" => format!("{} {}", num(&a["dest"]), num(&a["type"])),
        "eng.MessageEnd" => a["args"]
            .as_array()?
            .iter()
            .map(|p| {
                let v = &p[1];
                format!("{}:{}", p[0].as_str().unwrap_or("?"), v.as_str().map_or_else(|| num(v), str::to_owned))
            })
            .collect::<Vec<_>>()
            .join(" "),
        "eng.RandomLong" | "eng.RandomFloat" => format!("{} {}", num(&a["lo"]), num(&a["hi"])),
        "eng.PvAllocEntPrivateData" => num(&a["size"]),
        "eng.SetKeyValue" => s(&a["key"])?,
        _ => s(&a["name"])?,
    })
}

/// The answer, written as `csrs-gamedll` logs it, for the calls whose answer it records.
fn c_result(name: &str, r: &serde_json::Value) -> Option<String> {
    Some(match name {
        "eng.PrecacheModel" | "eng.PrecacheSound" | "eng.PrecacheGeneric" | "eng.PrecacheEvent" | "eng.RegUserMsg" | "eng.DecalIndex" | "eng.CheckParm" | "eng.CVarGetFloat" => num(&r["r"]),
        "eng.CVarGetString" => s(&r["r"])?,
        "eng.CVarGetPointer" => if r["value"].is_null() { "null".into() } else { num(&r["value"]) },
        "eng.CreateNamedEntity" => edict(&r["r"]).unwrap_or_else(|| "null".into()),
        "eng.LoadFileForMe" => if r["len"].is_null() { "null".into() } else { num(&r["len"]) },
        _ => return None,
    })
}

/// The reference sequence: every `call` and `enter` record of the map load (through `ServerActivate` and the eight
/// settle frames, up to the first `CreateBaseline`), an `enter`'s answer and result facts taken from its `exit`.
/// Known difference, allowed and named: the reference calls `ResetGlobalState` twice in a row before the map, because
/// Xash's `map` command shuts the game down once itself and its frame loop's shutdown state does it again
/// (independent review 8.1: `host_state.c:88`, `:169-170`, `:222-223`; `sv_init.c:761-764`); ReGameDLL's function is
/// idempotent (`dlls/saverestore.cpp:1101-1107`); the adapter calls it once, so repeats are folded.
fn reference(path: &Path) -> Vec<Call> {
    let text = std::fs::read_to_string(path).expect("reference call log");
    let mut out: Vec<Call> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect("JSON line");
        let k = v["k"].as_str().unwrap_or("");
        let name = v["fn"].as_str().unwrap_or("").to_owned();
        if k == "exit" {
            if let Some(i) = open.pop() {
                if out[i].result.is_none() {
                    out[i].result = c_result(&name, &v["r"]);
                }
                flatten("r", &v["r"], &mut out[i].facts);
            }
            continue;
        }
        if k != "call" && k != "enter" {
            continue;
        }
        // The baselines are the engine's own here (task 6c moves them to the game).
        if name == "dll.CreateBaseline" {
            break;
        }
        let depth = v["d"].as_u64().unwrap_or(0) as u32;
        if name == "dll.ResetGlobalState" && out.last().is_some_and(|l| l.name == name && l.depth == depth) {
            continue;
        }
        let a = &v["a"];
        // An `enter`'s answer is on its `exit`.
        let result = if k == "enter" { None } else { c_result(&name, &v["r"]) };
        let mut facts = std::collections::BTreeMap::new();
        if let Some(t) = v.get("t").and_then(fact_text) {
            facts.insert("t".to_owned(), t);
        }
        flatten("a", a, &mut facts);
        if k == "call" {
            flatten("r", &v["r"], &mut facts);
        }
        let call = Call { depth, entity: edict(&a["e"]), arg: c_arg(&name, a), result, name, facts };
        if k == "enter" {
            open.push(out.len());
        }
        out.push(call);
    }
    out
}

/// Our sequence: the adapter's whole log of the map load.
fn ours(log: &[report::LogLine]) -> Vec<Call> {
    let mut out = Vec::new();
    for l in log {
        out.push(Call {
            depth: l.depth,
            name: l.name.clone(),
            entity: l.entity.map(|(i, s)| format!("{i}.{s}")),
            arg: l.arg.clone(),
            result: l.result.clone(),
            facts: l.facts.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        });
    }
    out
}

/// Known difference, allowed and named: ReGameDLL's rules compare three members the constructor never sets
/// (`m_flForceCameraValue`, `m_flForceChaseCamValue`, `m_flFadeToBlackValue`: `gamerules.h:826-828`, compared at
/// `multiplay_gamerules.cpp:2415-2417`, constructor at `:366`, plain `operator new`) with the camera cvars, and send
/// `ForceCam` to everyone when they differ. Whether the first `Think` sends it depends on what `malloc` returned for
/// the rules object: zeroed memory in the C reference run, reused heap here. Our run may hold that one message
/// (`MSG_ALL`, three bytes) in the first `StartFrame` where the reference has none; it is taken out before comparing.
/// Returns how many were taken out.
fn drop_uninitialized_force_cam(want: &[Call], got: &mut Vec<Call>) -> usize {
    let id = got.iter().find(|c| c.name == "eng.RegUserMsg" && c.arg.as_deref() == Some("ForceCam")).and_then(|c| c.result.clone());
    let Some(id) = id else { return 0 };
    let begin = format!("2 {id}");
    let first_frame = |v: &[Call]| v.iter().position(|c| c.name == "dll.StartFrame");
    let (Some(w), Some(g)) = (first_frame(want), first_frame(got)) else { return 0 };
    let nested = |v: &[Call], at: usize| v[at + 1..].iter().take_while(|c| c.depth > v[at].depth).count();
    let has = |v: &[Call], at: usize| v[at + 1..at + 1 + nested(v, at)].iter().position(|c| c.name == "eng.MessageBegin" && c.arg.as_deref() == Some(begin.as_str()));
    match (has(want, w), has(got, g)) {
        (None, Some(i)) if got.get(g + 2 + i).is_some_and(|c| c.name == "eng.MessageEnd") => {
            got.drain(g + 1 + i..g + 3 + i);
            1
        }
        _ => 0,
    }
}

fn line(c: &Call) -> String {
    let f = |o: &Option<String>| o.as_deref().map_or(String::new(), |s| s.escape_debug().to_string());
    format!("{}{} e={} a={} r={}", "  ".repeat(c.depth as usize), c.name, f(&c.entity), f(&c.arg), f(&c.result))
}

fn dump(path: &Path, calls: &[Call]) {
    let mut s = String::new();
    for c in calls {
        let _ = writeln!(s, "{}", line(c));
    }
    std::fs::write(path, s).expect("write");
}

/// Per function: (compared, equal, recorded only by the reference) for edict, argument and answer.
#[derive(Default)]
struct Tally {
    calls: u32,
    field: [(u32, u32, u32); 3],
}

#[test]
fn rust_hosted_map_load_matches_the_c_call_log() {
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        eprintln!("CSRS_GAMEDLL or GAME_DATA not set: skipped");
        return;
    };
    let reference_log = env_path("CSRS_CALLLOG").unwrap_or_else(|| root().join("e2e/s05/out/calllog-dust2-v3/calllog.jsonl"));
    for p in [&lib, &data, &reference_log] {
        assert!(p.exists(), "missing input: {}", p.display());
    }
    // `MALLOC_PERTURB_=255`: glibc's `malloc` returns zeroed blocks, as the reference run's did (review 8.2).
    let zeroed_malloc = std::env::var("MALLOC_PERTURB_").is_ok_and(|v| v == "255");
    let out = root().join("target/gamedll-m1");
    std::fs::create_dir_all(&out).unwrap();

    let res = DirResources::open(&data).expect("game data");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, ARENA).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config { call_log: true, trace: std::env::var_os("CSRS_GAMEDLL_TRACE").is_some(), ..Config::default() }).expect("load the library");
    // Four clients, as the reference server (`ServerActivate(…, 93, 4)`).
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, 7);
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

    // The sequence, call for call.
    let first_diff = want.iter().zip(&got).position(|(a, b)| a.depth != b.depth || a.name != b.name);
    if let Some(i) = first_diff.or((want.len() != got.len()).then_some(want.len().min(got.len()))) {
        let show = |v: &[Call]| v.iter().enumerate().skip(i.saturating_sub(8)).take(16).map(|(n, c)| format!("{n:6} {}", line(c))).collect::<Vec<_>>().join("\n");
        panic!("call logs differ at {i} (reference {} calls, ours {}):\n-- reference\n{}\n-- ours\n{}", want.len(), got.len(), show(&want), show(&got));
    }

    // What each call was about and what it answered, wherever both logs record it.
    let mut tally: std::collections::BTreeMap<&str, Tally> = Default::default();
    let mut diffs: Vec<String> = Vec::new();
    for (n, (c, o)) in want.iter().zip(&got).enumerate() {
        let t = tally.entry(c.name.as_str()).or_default();
        t.calls += 1;
        for (k, (w, g)) in [(&c.entity, &o.entity), (&c.arg, &o.arg), (&c.result, &o.result)].into_iter().enumerate() {
            match (w, g) {
                (Some(w), Some(g)) => {
                    t.field[k].0 += 1;
                    if w == g {
                        t.field[k].1 += 1;
                    } else if diffs.len() < 40 {
                        diffs.push(format!("{n}: {} {}: reference {w:?}, ours {g:?}", c.name, ["edict", "argument", "answer"][k]));
                    }
                }
                (Some(_), None) => t.field[k].2 += 1,
                _ => {}
            }
        }
    }
    let mut table = String::from("function\tcalls\tedict equal/compared\targument equal/compared\tanswer equal/compared\tnot recorded by us (edict, argument, answer)\n");
    let mut sums = [(0, 0, 0); 3];
    for (f, t) in &tally {
        let [e, a, r] = t.field;
        let _ = writeln!(table, "{f}\t{}\t{}/{}\t{}/{}\t{}/{}\t{} {} {}", t.calls, e.1, e.0, a.1, a.0, r.1, r.0, e.2, a.2, r.2);
        for k in 0..3 {
            sums[k].0 += t.field[k].0;
            sums[k].1 += t.field[k].1;
            sums[k].2 += t.field[k].2;
        }
    }
    std::fs::write(out.join("fields.tsv"), &table).unwrap();
    eprintln!(
        "M1 fields: edicts {}/{} equal, arguments {}/{}, answers {}/{} (not recorded by us: {} edicts, {} arguments, {} answers; table in target/gamedll-m1/fields.tsv)",
        sums[0].1, sums[0].0, sums[1].1, sums[1].0, sums[2].1, sums[2].0, sums[0].2, sums[1].2, sums[2].2
    );
    assert!(diffs.is_empty(), "{} differences, first ones:\n{}", diffs.len(), diffs.join("\n"));

    // The facts (review M3): every key both logs record for a call, compared; the keys only the reference records
    // counted per function, so what stays uncompared is visible.
    let mut per_key: std::collections::BTreeMap<(String, String), (u32, u32)> = Default::default();
    let mut only_ref: std::collections::BTreeMap<(String, String), u32> = Default::default();
    let mut fact_diffs: Vec<String> = Vec::new();
    for (n, (c, o)) in want.iter().zip(&got).enumerate() {
        for (k, w) in &c.facts {
            match o.facts.get(k) {
                Some(g) => {
                    let t = per_key.entry((c.name.clone(), k.clone())).or_default();
                    t.0 += 1;
                    if w == g {
                        t.1 += 1;
                    } else if fact_diffs.len() < 40 {
                        fact_diffs.push(format!("{n}: {} {} {k}: reference {w:?}, ours {g:?}", c.name, c.entity.as_deref().unwrap_or("")));
                    }
                }
                None => *only_ref.entry((c.name.clone(), k.clone())).or_default() += 1,
            }
        }
    }
    let mut table = String::from("function\tkey\tequal/compared\n");
    let (mut compared, mut equal) = (0, 0);
    for ((f, k), (c, e)) in &per_key {
        let _ = writeln!(table, "{f}\t{k}\t{e}/{c}");
        compared += c;
        equal += e;
    }
    table.push_str("\nrecorded only by the reference\nfunction\tkey\tcalls\n");
    for ((f, k), n) in &only_ref {
        let _ = writeln!(table, "{f}\t{k}\t{n}");
    }
    std::fs::write(out.join("facts.tsv"), &table).unwrap();
    eprintln!(
        "M3 facts: {equal}/{compared} equal over {} (function, key) pairs; {} pairs recorded only by the reference (target/gamedll-m1/facts.tsv)",
        per_key.len(),
        only_ref.len()
    );
    assert!(fact_diffs.is_empty(), "{} fact differences, first ones:\n{}", fact_diffs.len(), fact_diffs.join("\n"));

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
