// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 2d: what the engine derives from a map, checked from outside against the map file. Inputs are the
//! oracles that already exist: an engine-call log (task 2b, `calllog.jsonl`), optionally the `svc_serverdata` and
//! `svc_resourcelist` contents of an S3 capture (`csrs-msg` example `verify_capture --resources`), and optionally
//! the map CRC the engine printed. The map file is read in place and nothing from it is written.
//!
//!   cargo run --example map_facts -- <recording dir> --bsp <maps/x.bsp> [--resources <resources.tsv>] [--engine-crc <n>]
//!       [--game-data <dir holding valve/ and cstrike/>]
//!
//! Checks, each printed as counts (no map content, no values, only key names):
//! 1. the map CRC (`csrs_signon::map_crc`, S3) against the engine's and the capture's;
//! 2. the entity lump against the key/values the engine passed to the game, entity by entity, in order;
//! 3. the inline models' bounds in the BSP against what `pfnSetModel("*n")` set on the entity;
//! 4. the model precache layout: world and inline models first, then the game's models;
//! 5. the capture's resource lists against the call log's precache order (same index, same name), and every entry the
//!    game did not precache explained (the map, its inline models, the WADs it uses);
//! 6. the player hull sizes the game reported (`GetHullBounds`) against those in `svc_serverdata`.
use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

fn rd_i32(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn rd_f32(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn lump(bsp: &[u8], i: usize) -> &[u8] {
    let (ofs, len) = (rd_i32(bsp, 4 + i * 8) as usize, rd_i32(bsp, 8 + i * 8) as usize);
    &bsp[ofs.min(bsp.len())..(ofs + len).min(bsp.len())]
}

/// The entity lump as written: `{ "key" "value" ... }` blocks, keys and values in file order.
fn entities(text: &[u8]) -> Vec<Vec<(String, String)>> {
    let text = String::from_utf8_lossy(text);
    let mut out = Vec::new();
    let mut cur: Option<Vec<(String, String)>> = None;
    let mut pending: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' => cur = Some(Vec::new()),
            '}' => {
                if let Some(e) = cur.take() {
                    out.push(e);
                }
            }
            '"' => {
                let s: String = chars.by_ref().take_while(|&c| c != '"').collect();
                match pending.take() {
                    None => pending = Some(s),
                    Some(k) => {
                        if let Some(e) = cur.as_mut() {
                            e.push((k, s));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Every call as (function, arguments, results), enter and exit lines paired.
fn calls(log: &[Value]) -> Vec<(String, Value, Value, bool)> {
    let mut out = Vec::new();
    let mut stack: Vec<(String, Value, bool)> = Vec::new();
    let mut in_frames = false;
    for v in log {
        let f = v["fn"].as_str().unwrap_or("").to_string();
        match v["k"].as_str() {
            Some("frame") => in_frames = true,
            Some("call") => out.push((f, v["a"].clone(), v["r"].clone(), in_frames)),
            Some("enter") => stack.push((f, v["a"].clone(), in_frames)),
            Some("exit") => {
                if let Some((f, a, fr)) = stack.pop() {
                    out.push((f, a, v["r"].clone(), fr));
                }
            }
            _ => {}
        }
    }
    out
}

fn v3(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32])
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned());
    let (Some(dir), Some(bsp_path)) = (args.first(), opt("--bsp")) else {
        eprintln!("usage: map_facts <recording dir> --bsp <map.bsp> [--resources <resources.tsv>] [--engine-crc <n>] [--game-data <dir>]");
        std::process::exit(2);
    };
    let bsp = std::fs::read(&bsp_path).expect("read the map");
    let map = Path::new(&bsp_path).file_stem().unwrap().to_string_lossy().into_owned();
    let text = std::fs::read_to_string(Path::new(dir).join(csrs_spy::calllog::FILE)).expect("read calllog.jsonl");
    let log: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).expect("calllog line")).collect();
    let all = calls(&log);
    let load: Vec<&(String, Value, Value, bool)> = all.iter().filter(|c| !c.3).collect();
    let mut bad = 0;
    println!("# Map facts: {map}\n");
    println!("- BSP version {}, {} bytes", rd_i32(&bsp, 0), bsp.len());

    // 1. map CRC
    let crc = csrs_signon::map_crc::map_crc(&bsp).ok();
    let mut line = format!("- map CRC (csrs-signon): {crc:?}");
    if let Some(e) = opt("--engine-crc").and_then(|s| s.parse::<u32>().ok()) {
        let ok = crc == Some(e);
        bad += usize::from(!ok);
        line += &format!("; engine log {e}: {}", if ok { "equal" } else { "**DIFFERENT**" });
    }
    let resources = opt("--resources").map(|p| std::fs::read_to_string(p).expect("read resources"));
    let rlines: Vec<Vec<&str>> = resources.as_deref().unwrap_or("").lines().map(|l| l.split('\t').collect()).collect();
    let serverdata: Vec<&Vec<&str>> = rlines.iter().filter(|f| f[0] == "serverdata" && f.get(2) == Some(&map.as_str())).collect();
    if !serverdata.is_empty() {
        let same = serverdata.iter().all(|f| f[3].parse::<u32>().ok() == crc);
        bad += usize::from(!same);
        line += &format!("; capture svc_serverdata ({}): {}", serverdata.len(), if same { "equal" } else { "**DIFFERENT**" });
    }
    println!("{line}");

    // 2. entity lump against the KeyValue sequence
    let lump_ents = entities(lump(&bsp, 0));
    let mut blocks: Vec<Vec<(String, String)>> = Vec::new();
    let mut spawned = 0;
    for (f, a, _, _) in &load {
        match f.as_str() {
            "dll.KeyValue" => {
                let k = a["key"].as_str().unwrap_or("").to_string();
                if k == "classname" {
                    blocks.push(Vec::new());
                }
                if let Some(b) = blocks.last_mut() {
                    b.push((k, a["val"].as_str().unwrap_or("").to_string()));
                }
            }
            "dll.Spawn" => spawned += 1,
            _ => {}
        }
    }
    println!("- entity lump: {} entities; the engine passed {} key/value blocks to the game and spawned {spawned}", lump_ents.len(), blocks.len());
    // The engine's rewrites (`SV_ParseEdict`, `sv_game.c:4862-5040`): empty keys or values and `wad` are skipped; the
    // first `classname` is passed at once and later ones dropped; trailing spaces are cut from other keys; `angle`
    // becomes `angles` "x yaw z" (x and z are the entity's angles so far, so a game key such as `pitch` can set x).
    let (mut identical, mut rewritten, mut differ, mut angle) = (0, 0, 0, (0, 0));
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    for (e, b) in lump_ents.iter().zip(blocks.iter()) {
        if e == b {
            identical += 1;
            continue;
        }
        let mut class: Option<(String, String)> = None;
        let mut rest: Vec<(String, String)> = Vec::new();
        for (k, v) in e {
            if k.is_empty() || v.is_empty() || k == "wad" {
                *skipped.entry(if k.is_empty() || v.is_empty() { "(empty)".into() } else { k.clone() }).or_insert(0) += 1;
            } else if k == "classname" {
                if class.is_none() {
                    class = Some((k.clone(), v.clone()));
                } else {
                    *skipped.entry("second classname".into()).or_insert(0) += 1;
                }
            } else {
                rest.push((k.trim_end_matches(' ').to_string(), v.clone()));
            }
        }
        let want: Vec<(String, String)> = class.into_iter().chain(rest).collect();
        let same = want.len() == b.len()
            && want.iter().zip(b.iter()).all(|((wk, wv), (bk, bv))| {
                if wk != "angle" {
                    return wk == bk && wv == bv;
                }
                let yaw: f32 = wv.trim().parse().unwrap_or(f32::NAN);
                let parts: Vec<f32> = bv.split(' ').filter_map(|x| x.parse().ok()).collect();
                let ok = bk == "angles"
                    && if yaw >= 0.0 {
                        parts.len() == 3 && parts[1] == yaw
                    } else if yaw == -1.0 {
                        bv == "-90 0 0"
                    } else if yaw == -2.0 {
                        bv == "90 0 0"
                    } else {
                        bv == "0 0 0"
                    };
                if ok {
                    if parts.len() == 3 && (parts[0] != 0.0 || parts[2] != 0.0) {
                        angle.1 += 1;
                    } else {
                        angle.0 += 1;
                    }
                }
                ok
            });
        if same {
            rewritten += 1;
        } else {
            differ += 1;
        }
    }
    println!(
        "  - passed exactly as written: {identical}; equal after the engine's rewrites: {rewritten}; other differences: {differ}"
    );
    println!(
        "  - pairs skipped: {skipped:?}; `angle` passed as `angles`: {} (x and z zero) + {} (x or z already set by an earlier key)",
        angle.0, angle.1
    );
    if lump_ents.len() != blocks.len() || differ > 0 {
        bad += 1;
        println!("  - **the key/values passed are not the file's**");
    }

    // 3. inline model bounds
    let models = lump(&bsp, 14);
    let nummodels = models.len() / 64;
    let (mut eq, mut off_by, mut other, mut n_inline) = (0, BTreeMap::new(), 0, 0);
    for (f, a, r, _) in &all {
        if f != "eng.SetModel" {
            continue;
        }
        let Some(n) = a["m"].as_str().and_then(|m| m.strip_prefix('*')).and_then(|n| n.parse::<usize>().ok()) else { continue };
        if n >= nummodels {
            continue;
        }
        n_inline += 1;
        let m = &models[n * 64..n * 64 + 64];
        let file_min = [rd_f32(m, 0), rd_f32(m, 4), rd_f32(m, 8)];
        let file_max = [rd_f32(m, 12), rd_f32(m, 16), rd_f32(m, 20)];
        let (Some(mins), Some(maxs)) = (v3(&r["mins"]), v3(&r["maxs"])) else { continue };
        if mins == file_min && maxs == file_max {
            eq += 1;
            continue;
        }
        let d: Vec<f32> = (0..3).map(|i| file_min[i] - mins[i]).chain((0..3).map(|i| maxs[i] - file_max[i])).collect();
        if d.iter().all(|&x| x == d[0]) {
            *off_by.entry(format!("{}", d[0])).or_insert(0) += 1;
        } else {
            other += 1;
        }
    }
    println!("- inline models: {} in the file (model 0 is the world); {n_inline} `SetModel(\"*n\")` calls: bounds equal to the file {eq}, widened on every side by {off_by:?}, other {other}", nummodels);

    // 4. model precache layout
    let first_model = load.iter().find(|c| c.0 == "eng.PrecacheModel").and_then(|c| c.2["r"].as_i64());
    let expect = nummodels as i64 + 1;
    let ok = first_model == Some(expect);
    bad += usize::from(!ok);
    println!("- first model the game precached got index {first_model:?}: world = 1 and inline models 2..={nummodels} come first, so {expect} was expected: {}", if ok { "yes" } else { "**no**" });

    // 5. resource lists against the precache order
    let lists: Vec<&str> = {
        let mut v: Vec<&str> = rlines.iter().filter(|f| f[0] == "resource").map(|f| f[1]).collect();
        v.dedup();
        v
    };
    if !lists.is_empty() {
        let mut first: BTreeMap<&str, BTreeMap<String, i64>> = BTreeMap::new();
        for (f, a, r, _) in &all {
            let kind = match f.as_str() {
                "eng.PrecacheModel" => "2",
                "eng.PrecacheSound" => "0",
                "eng.PrecacheGeneric" => "4",
                "eng.PrecacheEvent" => "5",
                "eng.DecalIndex" => "3",
                _ => continue,
            };
            let (Some(name), Some(i)) = (a["name"].as_str(), r["r"].as_i64()) else { continue };
            first.entry(kind).or_default().entry(name.to_string()).or_insert(i);
        }
        // What the engine adds itself, without the game asking: the map as model 1 and its inline models `*n` at
        // n + 1 (`SV_SpawnServer`, `sv_init.c:1025-1027`, `:1038-1042`), the sentence marker `!` (`sv_init.c:398-404`), and after
        // `ServerActivate` the generic resources of `SV_CreateGenericResources` (`sv_init.c:350-367`): the map's
        // `.res` list, `reslist.txt`, and every WAD the map's textures use. The WADs used come from A0
        // (`csrs_assets::deps`) when `--game-data` is given, else from the worldspawn `wad` key.
        let wads: Vec<String> = match opt("--game-data") {
            Some(root) => {
                let index = csrs_assets::scan::index(Path::new(&root)).expect("index the game data");
                csrs_assets::deps::deps(&index, &map).expect("A0 dependencies").stats.wads_used.into_iter().collect()
            }
            None => lump_ents
                .first()
                .and_then(|w| w.iter().find(|(k, _)| k == "wad"))
                .map(|(_, v)| v.split(';').filter_map(|w| w.rsplit(['/', '\\']).next()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect())
                .unwrap_or_default(),
        };
        let wad_source = if opt("--game-data").is_some() { "the WADs A0 finds in use" } else { "the worldspawn `wad` key" };
        let engine_own = |kind: &str, index: i64, name: &str| -> bool {
            match kind {
                "2" => (index == 1 && name == format!("maps/{map}.bsp")) || name.strip_prefix('*').and_then(|n| n.parse::<i64>().ok()).is_some_and(|n| n >= 1 && (n as usize) < nummodels && index == n + 1),
                "0" => name == "!",
                "4" => name.ends_with(".wad") && wads.iter().any(|w| w.eq_ignore_ascii_case(name)),
                _ => false,
            }
        };
        println!("- resource lists in the capture: {} (one per sign-on); engine-added generics checked against {wad_source}", lists.len());
        for list in &lists {
            // (entries, same index as the call log, added by the engine as expected, other index, unexplained)
            let mut per: BTreeMap<&str, (usize, usize, usize, usize, usize)> = BTreeMap::new();
            for f in rlines.iter().filter(|f| f[0] == "resource" && f[1] == *list) {
                let (kind, index, name) = (f[2], f[3].parse::<i64>().unwrap_or(-1), f[6]);
                let e = per.entry(kind).or_default();
                e.0 += 1;
                match first.get(kind).and_then(|m| m.get(name)) {
                    Some(&i) if i == index => e.1 += 1,
                    Some(_) => e.3 += 1,
                    None if engine_own(kind, index, name) => e.2 += 1,
                    None => e.4 += 1,
                }
            }
            let kinds = ["sound", "skin", "model", "decal", "generic", "event"];
            let mut s: Vec<String> = Vec::new();
            for (k, (n, m, own, x, u)) in &per {
                let name = k.parse::<usize>().ok().and_then(|i| kinds.get(i)).copied().unwrap_or(k);
                let game = first.get(k).map_or(0, |m| m.len());
                let mut t = format!("{name} {n}: {m} at the call log's index (the game precached {game} names), {own} added by the engine");
                if *x > 0 {
                    t += &format!(", **{x} at another index**");
                }
                if *u > 0 {
                    t += &format!(", **{u} unexplained**");
                }
                bad += x + u + usize::from(*m != game);
                s.push(t);
            }
            println!("  - list {list}: {}", s.join("; "));
        }
    }

    // 6. hull sizes
    // A hull the game declines (returns 0) keeps the engine's value, which the logged output parameters show
    // (`SV_InitClientMove`, `sv_pmove.c:437-455`).
    let hulls: Vec<(i64, [f32; 3], [f32; 3])> = load
        .iter()
        .filter(|c| c.0 == "dll.GetHullBounds")
        .filter_map(|c| Some((c.1["hull"].as_i64()?, v3(&c.2["mins"])?, v3(&c.2["maxs"])?)))
        .collect();
    let desc: Vec<String> = load
        .iter()
        .filter(|c| c.0 == "dll.GetHullBounds")
        .map(|c| format!("{}: {}..{} (returned {})", c.1["hull"], c.2["mins"], c.2["maxs"], c.2["r"]))
        .collect();
    println!("- player hulls after `GetHullBounds`: {}", desc.join(", "));
    if let Some(sd) = serverdata.first() {
        let bytes: Vec<i8> = sd[5].as_bytes().chunks(2).map(|c| std::str::from_utf8(c).ok().and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0) as i8).collect();
        let mut same = true;
        for (h, mins, maxs) in &hulls {
            for k in 0..3 {
                let i = *h as usize * 3 + k;
                same &= bytes[i * 2] == mins[k] as i8 && bytes[i * 2 + 1] == maxs[k] as i8;
            }
        }
        bad += usize::from(!same);
        println!("  - `svc_serverdata` sends them as chars, interleaved (`sv_client.c:1507-1511`): {}", if same { "equal" } else { "**different**" });
    }
    println!("\n{}", if bad == 0 { "all checks passed".to_string() } else { format!("**{bad} checks failed**") });
    if bad > 0 {
        std::process::exit(1);
    }
}
