// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 2b: reads an engine-call log (`calllog.jsonl`, format `csrs-calllog` 1, `docs/calllog-format.md`) and
//! prints a Markdown report: validation of the nesting, engine-function coverage against the spy's census, the
//! game functions the engine called, the map-load sequence, the shapes of frames and player commands, precache
//! order, and the entities the engine relinked during frames.
//!
//!   cargo run --example calllog_report -- <recording dir> [--census <other census.tsv>]...
//!   cargo run --example calllog_report -- --same <dir A> <dir B>
//!
//! `--census` adds a column per other session (for example a browser session's census), so slots that session
//! used and this log did not are visible. `--same` compares two recordings of one scenario: exact lines, lines
//! with the run-dependent values masked, and the call structure.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use csrs_spy::names::ENGINE_FUNCS;
use serde_json::Value;

fn load(dir: &Path) -> Result<Vec<Value>, String> {
    let path = dir.join(csrs_spy::calllog::FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines().enumerate().map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("{}:{}: {e}", path.display(), i + 1))).collect()
}

fn census(path: &Path) -> Result<Vec<u64>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut v = vec![0u64; ENGINE_FUNCS.len()];
    for l in text.lines().skip(1).filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = l.split('\t').collect();
        if let (Some(slot), Some(n)) = (f.first().and_then(|s| s.parse::<usize>().ok()), f.get(2).and_then(|s| s.parse::<u64>().ok())) {
            if slot < v.len() {
                v[slot] = n;
            }
        }
    }
    Ok(v)
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn is_call(v: &Value) -> bool {
    matches!(s(v, "k"), "call" | "enter")
}

fn eng_name(slot: usize) -> String {
    format!("eng.{}", ENGINE_FUNCS[slot].trim_start_matches("pfn"))
}

/// Run-length form of a name sequence: `a b×3 c`.
fn rle(names: &[String], exact: bool) -> String {
    let mut out: Vec<(String, usize)> = Vec::new();
    for n in names {
        match out.last_mut() {
            Some((last, c)) if last == n => *c += 1,
            _ => out.push((n.clone(), 1)),
        }
    }
    out.iter()
        .map(|(n, c)| match (c, exact) {
            (1, _) => n.clone(),
            (_, true) => format!("{n}×{c}"),
            (_, false) => format!("{n}+"),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Checks the nesting: depths, enter/exit pairs, the header. Returns (problems, frames).
fn validate(log: &[Value]) -> (Vec<String>, usize) {
    let mut problems = Vec::new();
    let head = log.first();
    if head.map(|h| s(h, "k") != "info" || s(h, "format") != csrs_spy::calllog::FORMAT || h["version"] != 1).unwrap_or(true) {
        problems.push("first line is not a csrs-calllog version 1 header".into());
    }
    let mut stack: Vec<String> = Vec::new();
    let mut frames = 0;
    for (i, v) in log.iter().enumerate().skip(1) {
        let d = v.get("d").and_then(Value::as_u64).map(|d| d as usize);
        match s(v, "k") {
            "call" | "enter" => {
                if d != Some(stack.len()) {
                    problems.push(format!("line {}: depth {d:?}, expected {}", i + 1, stack.len()));
                }
                if s(v, "k") == "enter" {
                    stack.push(s(v, "fn").to_string());
                }
            }
            "exit" => match stack.pop() {
                Some(f) if f == s(v, "fn") && d == Some(stack.len()) => {}
                other => problems.push(format!("line {}: exit {} does not match {other:?}", i + 1, s(v, "fn"))),
            },
            "frame" => frames += 1,
            "mark" => {}
            k => problems.push(format!("line {}: unknown kind {k}", i + 1)),
        }
        if problems.len() > 20 {
            problems.push("(more not shown)".into());
            break;
        }
    }
    if !stack.is_empty() {
        problems.push(format!("{} calls still open at the end: {stack:?}", stack.len()));
    }
    (problems, frames)
}

fn first_frame(log: &[Value]) -> usize {
    log.iter().position(|v| s(v, "k") == "frame").unwrap_or(log.len())
}

fn report(dir: &Path, others: &[(String, Vec<u64>)]) -> Result<String, String> {
    let log = load(dir)?;
    let own = census(&dir.join("census.tsv"))?;
    let head = &log[0];
    let mut o = String::new();
    let (problems, frames) = validate(&log);
    writeln!(o, "# Call log report: `{}`\n", dir.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()).unwrap();
    writeln!(o, "- reference `{}`, game library `{:.12}…`, engine `{:.12}…`", s(head, "reference"), s(head, "game_library_sha256"), s(head, "engine_sha256")).unwrap();
    let ft: Vec<f64> = log.iter().filter(|v| s(v, "k") == "frame").filter_map(|v| v["ft"].as_f64()).collect();
    let mut fth: BTreeMap<String, usize> = BTreeMap::new();
    for f in &ft {
        *fth.entry(format!("{f:.4}")).or_insert(0) += 1;
    }
    let mut fth: Vec<_> = fth.into_iter().collect();
    fth.sort_by_key(|a| std::cmp::Reverse(a.1));
    let top: Vec<String> = fth.iter().take(4).map(|(k, n)| format!("{k} s ×{n}")).collect();
    writeln!(o, "- {} lines, {frames} frames (frame times: {})", log.len(), top.join(", ")).unwrap();
    let max_depth = log.iter().filter_map(|v| v["d"].as_u64()).max().unwrap_or(0);
    writeln!(o, "- nesting: {}; deepest line at depth {max_depth}\n", if problems.is_empty() { "valid (every enter has its exit, depths consistent)".to_string() } else { format!("{} problems", problems.len()) }).unwrap();
    for p in &problems {
        writeln!(o, "  - {p}").unwrap();
    }

    // ---- engine functions against the census
    let mut logged: BTreeMap<String, u64> = BTreeMap::new();
    for v in log.iter().filter(|v| is_call(v)) {
        *logged.entry(s(v, "fn").to_string()).or_insert(0) += 1;
    }
    let class_of = |name: &str| -> &'static str {
        for (k, label) in [("typed", "typed"), ("counted", "counted"), ("message_writes", "in MessageEnd"), ("summarized", "summarized"), ("untyped", "untyped")] {
            if head[k].as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(name))) {
                return label;
            }
        }
        "?"
    };
    // Writes, from the MessageEnd arguments; summarized results, from calllog-summary.tsv.
    let mut writes = [0u64; 8];
    for v in log.iter().filter(|v| s(v, "fn") == "eng.MessageEnd") {
        for a in v["a"]["args"].as_array().into_iter().flatten() {
            let k = ["byte", "char", "short", "long", "angle", "coord", "string", "entity"].iter().position(|k| a[0].as_str() == Some(k));
            if let Some(k) = k {
                writes[k] += 1;
            }
        }
    }
    let summary = std::fs::read_to_string(dir.join("calllog-summary.tsv")).unwrap_or_default();
    let mut summarized: BTreeMap<String, (u64, Vec<String>)> = BTreeMap::new();
    for l in summary.lines().skip(1).filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() == 3 {
            let e = summarized.entry(f[0].to_string()).or_default();
            e.0 += f[2].parse::<u64>().unwrap_or(0);
            e.1.push(format!("{} ×{}", f[1], f[2]));
        }
    }
    writeln!(o, "## Engine functions (`enginefuncs_t`)\n").unwrap();
    write!(o, "| slot | function | class | census | in log |").unwrap();
    for (name, _) in others {
        write!(o, " {name} |").unwrap();
    }
    writeln!(o, " note |\n|---:|---|---|---:|---:|{}---|", "---:|".repeat(others.len())).unwrap();
    let (mut used, mut mismatches, mut unused_here) = (0, 0, Vec::new());
    for slot in 0..ENGINE_FUNCS.len() {
        let name = eng_name(slot);
        let class = class_of(&name);
        let in_log = match class {
            "in MessageEnd" => writes[slot - 48],
            "summarized" => summarized.get(&name).map_or(0, |e| e.0),
            "counted" => 0,
            _ => logged.get(&name).copied().unwrap_or(0),
        };
        let any_other = others.iter().any(|(_, c)| c[slot] > 0);
        if own[slot] == 0 && in_log == 0 {
            if any_other {
                unused_here.push(slot);
            } else {
                continue;
            }
        }
        if own[slot] > 0 {
            used += 1;
        }
        let mut note = String::new();
        if class != "counted" && in_log != own[slot] {
            mismatches += 1;
            note = "**log ≠ census**".into();
        }
        if class == "summarized" {
            note = summarized.get(&name).map(|e| format!("results: {}", e.1.join(", "))).unwrap_or_default();
        }
        if own[slot] == 0 && any_other {
            note = "not exercised here".into();
        }
        write!(o, "| {slot} | `{}` | {class} | {} | {} |", ENGINE_FUNCS[slot], own[slot], if class == "counted" { "-".into() } else { in_log.to_string() }).unwrap();
        for (_, c) in others {
            write!(o, " {} |", c[slot]).unwrap();
        }
        writeln!(o, " {note} |").unwrap();
    }
    writeln!(
        o,
        "\n{used} of {} slots called here; {mismatches} rows where the log and the census disagree; {} slots used by the other sessions but not here.\n",
        ENGINE_FUNCS.len(),
        unused_here.len()
    )
    .unwrap();

    // ---- game functions
    writeln!(o, "## Game functions (`DLL_FUNCTIONS`, `NEW_DLL_FUNCTIONS`)\n").unwrap();
    let game: Vec<(&String, &u64)> = logged.iter().filter(|(k, _)| k.starts_with("dll.") || k.starts_with("new.")).collect();
    let line: Vec<String> = game.iter().map(|(k, n)| format!("`{k}` {n}")).collect();
    writeln!(o, "Called: {}.\n", line.join(", ")).unwrap();
    let all: Vec<String> = csrs_spy::names::DLL_FUNCS.iter().map(|n| format!("dll.{}", n.trim_start_matches("pfn"))).chain(["OnFreeEntPrivateData", "GameShutdown", "ShouldCollide", "CvarValue", "CvarValue2"].iter().map(|n| format!("new.{n}"))).collect();
    let never: Vec<String> = all.iter().filter(|n| !logged.contains_key(*n)).map(|n| format!("`{n}`")).collect();
    writeln!(o, "Never called ({}): {}.\n", never.len(), never.join(", ")).unwrap();

    // ---- map load
    let ff = first_frame(&log);
    writeln!(o, "## Map load (before the first frame, {} lines)\n", ff).unwrap();
    let mut tokens: Vec<String> = Vec::new();
    let mut in_entity = false;
    for v in log[1..ff].iter().filter(|v| v["d"] == 0 && is_call(v)) {
        let f = s(v, "fn");
        if f == "dll.KeyValue" && s(&v["a"], "key") == "classname" {
            in_entity = true;
        }
        if in_entity {
            if f == "dll.Spawn" {
                tokens.push("[entity: KeyValue… Spawn]".into());
                in_entity = false;
            }
            continue;
        }
        tokens.push(f.to_string());
    }
    writeln!(o, "Top-level sequence: {}\n", rle(&tokens, true)).unwrap();
    let spawns: Vec<&Value> = log[1..ff].iter().filter(|v| s(v, "fn") == "dll.Spawn" && v["k"] != "exit").collect();
    let mut results: BTreeMap<String, usize> = BTreeMap::new();
    let mut classes: BTreeSet<String> = BTreeSet::new();
    for v in &spawns {
        classes.insert(s(&v["a"], "e").split(':').nth(1).unwrap_or("").to_string());
    }
    for v in log[1..ff].iter().filter(|v| s(v, "fn") == "dll.Spawn" && v["k"] != "enter") {
        *results.entry(v["r"]["r"].to_string()).or_insert(0) += 1;
    }
    let kv: Vec<&Value> = log[1..ff].iter().filter(|v| s(v, "fn") == "dll.KeyValue" && v["k"] != "exit").collect();
    let kv_results: Vec<&Value> = log[1..ff].iter().filter(|v| s(v, "fn") == "dll.KeyValue" && v["k"] != "enter").collect();
    let handled = kv_results.iter().filter(|v| v["r"]["handled"] == 1).count();
    writeln!(
        o,
        "- {} entities spawned from the entity lump ({} classes), `Spawn` results: {results:?}; {} key/values, {handled} handled by the game.",
        spawns.len(),
        classes.len(),
        kv.len()
    )
    .unwrap();
    let baselines = log[1..].iter().filter(|v| s(v, "fn") == "dll.CreateBaseline").count();
    writeln!(o, "- `CreateBaseline`: {baselines} calls (each line has the 340-byte `entity_state_t` the game filled).\n").unwrap();

    // ---- precache
    writeln!(o, "## Precache and registration order\n").unwrap();
    writeln!(o, "| function | calls | names | indices | same name → same index | first index | new names get the next index |\n|---|---:|---:|---:|---|---:|---|").unwrap();
    for f in ["eng.PrecacheModel", "eng.PrecacheSound", "eng.PrecacheGeneric", "eng.PrecacheEvent", "eng.ModelIndex", "eng.DecalIndex", "eng.RegUserMsg"] {
        let calls: Vec<&Value> = log.iter().filter(|v| s(v, "fn") == f && s(v, "k") == "call").collect();
        if calls.is_empty() {
            continue;
        }
        let mut by_name: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
        let mut order: Vec<i64> = Vec::new();
        for v in &calls {
            let n = v["a"]["name"].as_str().or(v["a"]["m"].as_str()).unwrap_or("").to_string();
            let r = v["r"]["r"].as_i64().unwrap_or(-1);
            let fresh = !by_name.contains_key(&n);
            by_name.entry(n).or_default().insert(r);
            if fresh {
                order.push(r);
            }
        }
        let consistent = by_name.values().all(|s| s.len() == 1);
        let idx: BTreeSet<i64> = by_name.values().flatten().copied().collect();
        let sequential = order.windows(2).all(|w| w[1] == w[0] + 1);
        writeln!(o, "| `{f}` | {} | {} | {} | {} | {} | {} |", calls.len(), by_name.len(), idx.len(), if consistent { "yes" } else { "**no**" }, order.first().copied().unwrap_or(-1), if sequential { "yes" } else { "no" }).unwrap();
    }

    // ---- frames
    writeln!(o, "\n## Frames\n").unwrap();
    let mut shapes: BTreeMap<String, usize> = BTreeMap::new();
    let mut cmd_shapes: BTreeMap<String, usize> = BTreeMap::new();
    let mut relinks: BTreeMap<String, usize> = BTreeMap::new();
    let mut cur: Option<Vec<String>> = None;
    let mut cmd: Option<Vec<String>> = None;
    for v in &log[ff..] {
        if s(v, "k") == "frame" {
            if let Some(f) = cur.take() {
                *shapes.entry(rle(&f, false)).or_insert(0) += 1;
            }
            cur = Some(Vec::new());
            continue;
        }
        let d = v["d"].as_u64();
        let f = s(v, "fn");
        if d == Some(0) && is_call(v) {
            if let Some(c) = cur.as_mut() {
                c.push(f.to_string());
            }
            if f == "dll.SetAbsBox" {
                let class = s(&v["a"], "e").split(':').nth(1).unwrap_or("?").to_string();
                *relinks.entry(class).or_insert(0) += 1;
            }
            if f == "spy.RunPlayerMove" {
                if v["k"] == "enter" {
                    cmd = Some(Vec::new());
                } else {
                    *cmd_shapes.entry("(no engine call: the command was not run)".into()).or_insert(0) += 1;
                }
            }
        } else if d == Some(1) && is_call(v) {
            if let Some(c) = cmd.as_mut() {
                c.push(f.to_string());
            }
        } else if d == Some(0) && v["k"] == "exit" && f == "spy.RunPlayerMove" {
            if let Some(c) = cmd.take() {
                *cmd_shapes.entry(rle(&c, false)).or_insert(0) += 1;
            }
        }
    }
    if let Some(f) = cur.take() {
        *shapes.entry(rle(&f, false)).or_insert(0) += 1;
    }
    let print_top = |o: &mut String, m: &BTreeMap<String, usize>, n: usize| {
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for (shape, c) in v.iter().take(n) {
            writeln!(o, "- ×{c}: {shape}").unwrap();
        }
        if v.len() > n {
            writeln!(o, "- ({} other shapes)", v.len() - n).unwrap();
        }
    };
    writeln!(o, "Top-level calls per frame (`+`: repeated), the most common shapes:\n").unwrap();
    print_top(&mut o, &shapes, 6);
    writeln!(o, "\nCalls inside one fake-player command (`spy.RunPlayerMove`, the engine's command execution):\n").unwrap();
    print_top(&mut o, &cmd_shapes, 6);
    let mut rl: Vec<_> = relinks.into_iter().collect();
    rl.sort_by_key(|a| std::cmp::Reverse(a.1));
    let rl: Vec<String> = rl.iter().map(|(c, n)| format!("`{c}` {n}")).collect();
    writeln!(o, "\nEntities the engine relinked outside player commands (`SetAbsBox` at depth 0, by class): {}.", rl.join(", ")).unwrap();
    Ok(o)
}

/// Run-dependent values masked: simulation time on depth-0 lines, the engine's random numbers, command seeds.
fn masked(v: &Value) -> Value {
    let mut v = v.clone();
    if let Some(m) = v.as_object_mut() {
        m.remove("t");
    }
    match s(&v, "fn") {
        "eng.RandomLong" | "eng.RandomFloat" | "eng.Time" => {
            if let Some(r) = v.get_mut("r").and_then(Value::as_object_mut) {
                r.remove("r");
            }
        }
        "dll.CmdStart" => {
            if let Some(a) = v.get_mut("a").and_then(Value::as_object_mut) {
                a.remove("seed");
            }
        }
        _ => {}
    }
    v
}

fn same(a: &Path, b: &Path) -> Result<String, String> {
    let (la, lb) = (load(a)?, load(b)?);
    let mut o = String::new();
    writeln!(o, "# Call logs compared: `{}` and `{}`\n", a.display(), b.display()).unwrap();
    writeln!(o, "- lines: {} and {}", la.len(), lb.len()).unwrap();
    let (fa, fb) = (first_frame(&la), first_frame(&lb));
    let first_diff = |x: &[Value], y: &[Value], f: &dyn Fn(&Value) -> Value| -> Option<usize> {
        (0..x.len().max(y.len())).find(|&i| x.get(i).map(f) != y.get(i).map(f))
    };
    let id = |v: &Value| v.clone();
    let shape = |v: &Value| serde_json::json!([v["k"], v["d"], v["fn"]]);
    for (label, x, y) in [("map load (header to the first frame)", &la[1..fa], &lb[1..fb]), ("whole log", &la[1..], &lb[1..])] {
        writeln!(o, "\n## {label}: {} and {} lines\n", x.len(), y.len()).unwrap();
        for (what, f) in [("exact", &id as &dyn Fn(&Value) -> Value), ("time, random numbers and command seeds masked", &masked), ("call structure only (kind, depth, function)", &shape)] {
            let equal = x.iter().zip(y.iter()).filter(|(p, q)| f(p) == f(q)).count();
            match first_diff(x, y, f) {
                None => writeln!(o, "- {what}: identical").unwrap(),
                Some(i) => {
                    let show = |l: Option<&Value>| l.map(|v| v.to_string().chars().take(160).collect::<String>()).unwrap_or_else(|| "(end)".into());
                    writeln!(o, "- {what}: {equal} of {} lines equal position by position; first difference at line {} of the section:\n  - `{}`\n  - `{}`", x.len().max(y.len()), i + 1, show(x.get(i)), show(y.get(i))).unwrap();
                }
            }
        }
    }
    Ok(o)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.as_slice() {
        [flag, a, b] if flag == "--same" => same(Path::new(a), Path::new(b)),
        [dir, rest @ ..] if rest.len() % 2 == 0 && rest.chunks(2).all(|c| c[0] == "--census") => {
            let others: Result<Vec<(String, Vec<u64>)>, String> = rest
                .chunks(2)
                .map(|c| {
                    let p = Path::new(&c[1]);
                    let label = p.parent().and_then(|d| d.parent()).and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| c[1].clone());
                    census(p).map(|v| (label, v))
                })
                .collect();
            others.and_then(|o| report(Path::new(dir), &o))
        }
        _ => Err("usage: calllog_report <dir> [--census <census.tsv>]... | --same <dir A> <dir B>".into()),
    };
    match r {
        Ok(text) => print!("{text}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
