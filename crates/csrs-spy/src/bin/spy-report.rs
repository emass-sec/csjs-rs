// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads a spy output folder and prints Markdown: the census summary, the golden payloads of the
//! slice's messages (distinct payloads, with the engine's wire bytes), and a `pmove.bin` summary.
//! Usage: spy-report <spy-out-dir> [--large-coord] [--names A,B,..] [--rows N] (distinct payloads shown per message, default 12)
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use csrs_spy::pmq::{self, kind, Dec, Query};
use csrs_spy::record::{pm, rec, payload, Arg, PM_MAGIC};

const SLICE: [&str; 8] = ["ResetHUD", "InitHUD", "Health", "CurWeapon", "WeaponList", "SetFOV", "TeamInfo", "ScoreInfo"];
const DEST: [&str; 10] = ["BROADCAST", "ONE", "ALL", "INIT", "PVS", "PAS", "PVS_R", "PAS_R", "ONE_UNRELIABLE", "SPEC"];

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let dir = Path::new(argv.get(1).expect("usage: spy-report <spy-out-dir> [--large-coord] [--names A,B]"));
    let large = argv.iter().any(|a| a == "--large-coord");
    let names: Vec<String> = match argv.iter().position(|a| a == "--names") {
        Some(i) => argv[i + 1].split(',').map(String::from).collect(),
        None => SLICE.iter().map(|s| s.to_string()).collect(),
    };

    let rows: usize = argv.iter().position(|a| a == "--rows").and_then(|i| argv.get(i + 1)?.parse().ok()).unwrap_or(12);
    let only_coverage = argv.iter().any(|a| a == "--coverage-only");
    let tsv = argv.iter().position(|a| a == "--coverage-tsv").and_then(|i| argv.get(i + 1)).map(Path::new);
    if !only_coverage {
        census(dir);
        messages(dir, &names, large, rows);
        pmove(dir);
        pmove_v2(dir);
    }
    coverage(dir, tsv);
}

/// Movement coverage (`csrs_spy::coverage`): code paths and behaviours per segment, callbacks used.
fn coverage(dir: &Path, tsv: Option<&Path>) {
    use csrs_spy::coverage::{analyse, fn_name, REFERENCED_BY_REGAMEDLL, TAGS};
    println!("## Movement coverage\n");
    let Ok(data) = fs::read(dir.join("pmove-v2.bin")) else {
        println!("no pmove-v2.bin\n");
        return;
    };
    if let Err(e) = pmq::validate(&data) {
        println!("**invalid stream**: {e}\n");
        return;
    }
    let cov = analyse(&data);
    println!("{} PM_Move calls classified. Tags are inferred from recorded state and queries (rules in `coverage.rs`).\n", cov.calls);
    println!("| tag | calls | rule |\n|---|---:|---|");
    for (tag, rule) in TAGS {
        let n = cov.tags.get(tag).copied().unwrap_or(0);
        println!("| `{tag}` | {} | {rule} |", if n == 0 { "-".to_string() } else { n.to_string() });
    }
    println!();
    if cov.segments.len() > 1 || cov.segments.first().is_some_and(|s| s.0 != "(before the first mark)") {
        println!("Segments (director marks): z range and top horizontal speed after the calls; msec summed over players.\n");
        println!("| segment | calls | players | game time (msec) | z min..max | top speed | tags (calls) |\n|---|---:|---:|---:|---|---:|---|");
        for ((label, n, tags), st) in cov.segments.iter().zip(&cov.seg_stats) {
            if *n == 0 {
                continue;
            }
            let list: Vec<String> = tags.iter().map(|(t, c)| format!("{t} {c}")).collect();
            println!("| {label} | {n} | {} | {} | {:.0}..{:.0} | {:.0} | {} |", st.4.len(), st.3, st.0, st.1, st.2, list.join(", "));
        }
        println!();
    }
    let unused: Vec<&str> = REFERENCED_BY_REGAMEDLL.iter().filter(|f| !cov.fns.contains_key(&(**f as u16))).map(|f| fn_name(*f as u16)).collect();
    println!("Callbacks ReGameDLL references but this session never called: {}\n", if unused.is_empty() { "none".into() } else { unused.join(", ") });
    let sounds: Vec<String> = cov.sounds.iter().map(|(s, n)| format!("{s} {n}")).collect();
    println!("Sounds: {}\n", if sounds.is_empty() { "none".into() } else { sounds.join(", ") });
    if let Some(path) = tsv {
        let mut out = String::from("tag\tcalls\n");
        out.push_str(&format!("calls\t{}\n", cov.calls));
        for (tag, _) in TAGS {
            out.push_str(&format!("{tag}\t{}\n", cov.tags.get(tag).copied().unwrap_or(0)));
        }
        for (id, n) in &cov.fns {
            out.push_str(&format!("fn:{}\t{n}\n", fn_name(*id)));
        }
        fs::write(path, out).expect("write the coverage TSV");
    }
}

fn pmove_v2(dir: &Path) {
    println!("## Movement with world queries (format v2)\n");
    let Ok(data) = fs::read(dir.join("pmove-v2.bin")) else {
        println!("no pmove-v2.bin\n");
        return;
    };
    let sum = match pmq::validate(&data) {
        Ok(s) => s,
        Err(e) => {
            println!("**invalid stream**: {e}\n");
            return;
        }
    };
    println!("{} bytes; structure valid: calls bracketed, sequence numbers consecutive, query ordinals 0..n in every call.\n", data.len());
    println!("| measure | value |\n|---|---:|");
    println!("| PM_Init calls | {} |", sum.calls_init);
    println!("| PM_Move calls | {} |", sum.calls_move);
    println!("| callback invocations (queries) | {} |", sum.queries);
    println!("| of which nested (engine calling the game's filter) | {} |", sum.nested);
    println!("| most queries in one call | {} |", sum.max_queries_in_call);
    println!("| entities recorded (phys / move / vis) | {} / {} / {} |", sum.entities[0], sum.entities[1], sum.entities[2]);
    println!("| game-state checkpoints | {} |", sum.game_state_chunks);
    println!("| client commands | {} |", sum.client_commands);
    println!();
    println!("| id | callback | class | calls |\n|---:|---|---|---:|");
    for (id, n) in &sum.per_fn {
        let (_, name, class, _) = pmq::fn_info(*id).unwrap();
        println!("| {id} | `{name}` | {class:?} | {n} |");
    }
    println!();
    // Files the movement code loaded (by name and hash) and distinct client commands.
    let mut files = BTreeMap::new();
    let mut commands: BTreeMap<String, u64> = BTreeMap::new();
    for (k, p) in pmq::chunks(&data) {
        if k == kind::QUERY {
            let Some(q) = Query::decode(p) else { continue };
            if q.fn_id == pmq::Fn::ComLoadFile as u16 {
                let mut a = Dec(&q.args);
                let name = a.str().flatten().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
                let mut r = Dec(&q.result);
                let _ptr = r.u32();
                let len = r.i32().unwrap_or(-1);
                let hash = match r.u8() {
                    Some(1) => r.take(32).map(|h| h.iter().map(|b| format!("{b:02x}")).collect::<String>()).unwrap_or_default(),
                    _ => "-".into(),
                };
                files.insert(name, (len, hash));
            }
        } else if k == kind::CLIENT_COMMAND {
            let mut d = Dec(p);
            let (_, _) = (d.i32(), d.f32());
            let line = d.str().flatten().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
            let word = line.split(' ').next().unwrap_or("").to_string();
            *commands.entry(word).or_insert(0) += 1;
        }
    }
    if !files.is_empty() {
        println!("Files loaded through the movement callbacks:\n\n| file | bytes | sha256 |\n|---|---:|---|");
        for (name, (len, hash)) in files {
            println!("| `{name}` | {len} | `{hash}` |");
        }
        println!();
    }
    if !commands.is_empty() {
        let list: Vec<String> = commands.iter().map(|(w, n)| format!("`{w}` {n}")).collect();
        println!("Client commands by first word: {}\n", list.join(", "));
    }
    cross_check(dir, &data);
    for line in sum.info.iter().filter(|l| l.starts_with("game_state") || l.starts_with("unterminated")) {
        println!("- {line}");
    }
    println!();
}

fn census(dir: &Path) {
    let text = fs::read_to_string(dir.join("census.tsv")).unwrap_or_default();
    println!("## Census\n");
    if let Some(summary) = text.lines().last() {
        println!("{}\n", summary.trim_start_matches("# "));
    }
    let mut used: Vec<(u64, String)> = text
        .lines()
        .skip(1)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<_> = l.split('\t').collect();
            let n: u64 = f.get(2)?.parse().ok()?;
            (n > 0).then(|| (n, format!("{} `{}`", f[0], f[1])))
        })
        .collect();
    used.sort_by_key(|u| core::cmp::Reverse(u.0));
    println!("| slot | calls |\n|---|---:|");
    for (n, name) in used {
        println!("| {name} | {n} |");
    }
    println!();
}

struct Seen {
    count: u64,
    first_t: f64,
    dest: i64,
    args: Vec<(String, serde_json::Value)>,
    bytes: Vec<u8>,
}

fn messages(dir: &Path, names: &[String], large: bool, limit: usize) {
    let text = fs::read_to_string(dir.join("messages.jsonl")).unwrap_or_default();
    let mut by_name: BTreeMap<String, (u64, BTreeMap<Vec<u8>, Seen>)> = BTreeMap::new();
    let mut ids: BTreeMap<String, i64> = BTreeMap::new();
    let sizes: BTreeMap<String, String> = fs::read_to_string(dir.join("usermsgs.tsv"))
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<_> = l.split('\t').collect();
            Some((f.get(1)?.to_string(), f.get(2)?.to_string()))
        })
        .collect();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let name = v["name"].as_str().unwrap_or("").to_string();
        if !names.contains(&name) {
            continue;
        }
        ids.insert(name.clone(), v["type"].as_i64().unwrap_or(-1));
        let pairs: Vec<(String, serde_json::Value)> = v["args"]
            .as_array()
            .map(|a| a.iter().map(|p| (p[0].as_str().unwrap_or("?").to_string(), p[1].clone())).collect())
            .unwrap_or_default();
        let args: Vec<Arg> = pairs.iter().filter_map(|(k, val)| Arg::from_json_pair(k, val)).collect();
        let bytes = payload(&args, large);
        let entry = by_name.entry(name).or_default();
        entry.0 += 1;
        let seen = entry.1.entry(bytes.clone()).or_insert_with(|| Seen {
            count: 0,
            first_t: v["t"].as_f64().unwrap_or(0.0),
            dest: v["dest"].as_i64().unwrap_or(-1),
            args: pairs,
            bytes,
        });
        seen.count += 1;
    }
    println!("## Messages\n");
    for name in names {
        let Some((total, distinct)) = by_name.get(name) else {
            println!("### {name}\n\nnot sent in this run\n");
            continue;
        };
        let size = match sizes.get(name).map(String::as_str) {
            Some("-1") => "variable size: 16-bit length before the payload".to_string(),
            Some(n) => format!("fixed size {n}: no length on the wire"),
            None => "size not registered".to_string(),
        };
        println!("### {name} (id {}, {size}; {total} recorded, {} distinct payloads)\n", ids[name], distinct.len());
        println!("| first t | dest | count | arguments | payload bytes |\n|---:|---|---:|---|---|");
        let mut rows: Vec<&Seen> = distinct.values().collect();
        rows.sort_by(|a, b| a.first_t.total_cmp(&b.first_t));
        for s in rows.iter().take(limit) {
            let args: Vec<String> = s.args.iter().map(|(k, v)| format!("{k} {v}")).collect();
            let hex: Vec<String> = s.bytes.iter().map(|b| format!("{b:02x}")).collect();
            let dest = DEST.get(s.dest as usize).copied().unwrap_or("?");
            println!("| {:.2} | {dest} | {} | {} | `{}` |", s.first_t, s.count, args.join(", ").replace('|', "\\|"), hex.join(" "));
        }
        if rows.len() > limit {
            println!("\n({} more distinct payloads not shown)", rows.len() - limit);
        }
        println!();
    }
}

fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn i32_at(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn pmove(dir: &Path) {
    println!("## PM_Move records\n");
    let Ok(data) = fs::read(dir.join("pmove.bin")) else {
        println!("no pmove.bin\n");
        return;
    };
    if data.len() < 12 || &data[..8] != PM_MAGIC {
        println!("pmove.bin has no CSRSPM01 header\n");
        return;
    }
    let size = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
    let body = &data[12..];
    let n = body.len() / size;
    let (mut players, mut moved, mut airborne, mut ducked, mut dead, mut buttons, mut msec_bad) =
        (BTreeMap::new(), 0u64, 0u64, 0u64, 0u64, 0u32, 0u64);
    let mut max_speed: f32 = 0.0;
    for r in body.chunks_exact(size) {
        let before = &r[rec::BEFORE_HEAD..rec::BEFORE_HEAD + pm::HEAD];
        let after = &r[rec::AFTER_HEAD..rec::AFTER_HEAD + pm::HEAD];
        let cmd = &r[rec::CMD..rec::CMD + pm::CMD_SIZE];
        *players.entry(i32_at(before, pm::H_PLAYER_INDEX)).or_insert(0u64) += 1;
        if (0..3).any(|k| f32_at(before, pm::H_ORIGIN + 4 * k) != f32_at(after, pm::H_ORIGIN + 4 * k)) {
            moved += 1;
        }
        if i32_at(after, pm::H_ONGROUND) == -1 {
            airborne += 1;
        }
        if i32_at(after, pm::H_USEHULL) == 1 {
            ducked += 1;
        }
        if i32_at(before, pm::H_DEAD) != 0 {
            dead += 1;
        }
        buttons |= u32::from(u16::from_le_bytes(cmd[pm::C_BUTTONS..pm::C_BUTTONS + 2].try_into().unwrap()));
        if cmd[pm::C_MSEC] == 0 {
            msec_bad += 1;
        }
        let v: f32 = (0..2).map(|k| f32_at(after, pm::H_VELOCITY + 4 * k).powi(2)).sum::<f32>().sqrt();
        max_speed = max_speed.max(v);
    }
    println!("record size {size} B, {n} records, {} trailing bytes\n", body.len() % size);
    println!("| measure | value |\n|---|---:|");
    for (k, v) in &players {
        println!("| records for player index {k} | {v} |");
    }
    println!("| origin changed by the call | {moved} |");
    println!("| airborne after the call (onground = -1) | {airborne} |");
    println!("| ducked hull after the call (usehull = 1) | {ducked} |");
    println!("| player dead before the call | {dead} |");
    println!("| commands with msec = 0 | {msec_bad} |");
    println!("| union of cmd.buttons | {buttons:#06x} |");
    println!("| highest horizontal speed after the call | {max_speed:.1} |");
    println!();
}

/// Checks v2 against v1 (written independently at the same moment) and trace entity indices against
/// the call's physents.
fn cross_check(dir: &Path, v2: &[u8]) {
    let v1 = fs::read(dir.join("pmove.bin")).unwrap_or_default();
    let size = if v1.len() >= 12 { u32::from_le_bytes(v1[8..12].try_into().unwrap()) as usize } else { 0 };
    let v1_records: Vec<&[u8]> = if size > 0 { v1[12..].chunks_exact(size).collect() } else { Vec::new() };
    let (mut moves, mut same, mut differ) = (0usize, 0u64, 0u64);
    let (mut traces, mut ent_ok, mut ent_bad) = (0u64, 0u64, 0u64);
    let mut before: Option<Vec<u8>> = None;
    let mut numphys = 0i32;
    let mut is_move = false;
    for (k, p) in pmq::chunks(v2) {
        match k {
            kind::CALL_BEGIN => {
                is_move = p.get(4) == Some(&1);
                before = None;
            }
            kind::STATE_BEFORE if is_move => {
                before = Some(p[..pm::HEAD + pm::CMD_SIZE].to_vec());
                numphys = i32::from_le_bytes(p[pm::HEAD - 4..pm::HEAD].try_into().unwrap());
            }
            kind::QUERY if is_move => {
                let Some(q) = Query::decode(p) else { continue };
                let trace = match q.fn_id {
                    12 => Some(&q.result[..]),
                    3 if q.result.len() >= 4 + 68 => Some(&q.result[4..]),
                    _ => None,
                };
                if let Some(t) = trace {
                    traces += 1;
                    let ent = i32::from_le_bytes(t[48..52].try_into().unwrap());
                    if ent == -1 || (0..numphys).contains(&ent) { ent_ok += 1 } else { ent_bad += 1 }
                }
            }
            kind::STATE_AFTER if is_move => {
                if let (Some(b), Some(r)) = (&before, v1_records.get(moves)) {
                    let v1_before = &r[rec::BEFORE_HEAD..rec::BEFORE_HEAD + pm::HEAD];
                    let v1_cmd = &r[rec::CMD..rec::CMD + pm::CMD_SIZE];
                    let v1_after = &r[rec::AFTER_HEAD..rec::AFTER_HEAD + pm::HEAD];
                    if &b[..pm::HEAD] == v1_before && &b[pm::HEAD..] == v1_cmd && &p[..pm::HEAD] == v1_after {
                        same += 1;
                    } else {
                        differ += 1;
                    }
                }
                moves += 1;
            }
            _ => {}
        }
    }
    println!("Cross-checks:\n");
    println!("- v2 vs v1: {moves} PM_Move calls in v2, {} records in v1; state before, command and state after identical in {same}, different in {differ}.", v1_records.len());
    println!("- trace results (PM_PlayerTrace, PM_TestPlayerPosition): {traces}; entity index -1 or inside the call's physents: {ent_ok}; outside: {ent_bad}.\n");
}
