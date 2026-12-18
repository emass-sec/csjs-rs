// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 2a: what the collision oracle already holds. Reads `pmove-v2.bin` recordings and counts the world
//! queries the engine answered, by callback, hull, trace flags and what was hit, plus the entities that took
//! part. Prints Markdown. Nothing is replayed or compared; this only maps the oracle's coverage.
//!
//! Usage: `wq_inventory <out-dir>...` (each a spy output folder holding `pmove-v2.bin` and `reference.txt`).
//! A folder from wq-random mode (task 2c) also holds `pmove-random.bin` and `sv-random.bin`: both are checked
//! structurally and summarized the same way.
//!
//! Raw structs in the stream are i386 layouts (`docs/pmove-format.md`), so the offsets below are the i386 ones
//! (`csrs_abi::pm::PhysEnt` measured on i686), not the host's.
use csrs_spy::pmq::{chunks, kind, validate, Dec, Query};
use csrs_spy::wqr::{self, SvKind, TR_PHIT};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

// physent_t (224 bytes on i386).
const PE_SIZE: usize = 224;
const PE_PLAYER: usize = 32;
const PE_SOLID: usize = 96;
// pmtrace_t (68 bytes).
const TR_ALLSOLID: usize = 0;
const TR_STARTSOLID: usize = 4;
const TR_FRACTION: usize = 16;
const TR_ENT: usize = 48;

// Function ids (`docs/pmove-format.md`, "Functions").
const F_TEST_POS: u16 = 3;
const F_POINT_CONTENTS: u16 = 9;
const F_HULL_POINT_CONTENTS: u16 = 11;
const F_PLAYER_TRACE: u16 = 12;
const F_TRACE_MODEL: u16 = 19;
const F_TRACE_TEXTURE: u16 = 25;

fn i32_at(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

#[derive(Clone)]
struct Ent {
    player: bool,
    solid: i32,
    model: String,
    model_type: i32,
}

impl Ent {
    /// world (physents[0]), player, brush entity (inline `*n` model), or other.
    fn class(&self, index: usize) -> &'static str {
        if index == 0 {
            "world"
        } else if self.player {
            "player"
        } else if self.model.starts_with('*') {
            "brush entity"
        } else {
            "other"
        }
    }
}

#[derive(Default)]
struct Inv {
    reference: String,
    calls: u64,
    per_fn_hull: BTreeMap<(u16, i32), u64>,
    trace_flags: BTreeMap<i32, u64>,
    trace_hit: BTreeMap<&'static str, u64>,
    trace_allsolid: u64,
    trace_startsolid: u64,
    trace_partial: u64,
    testpos_result: BTreeMap<&'static str, u64>,
    contents: BTreeMap<i32, u64>,
    physents_per_call: BTreeMap<String, u64>,
    brush_models: BTreeSet<String>,
    max_physents: usize,
}

fn classify_hit(ents: &[Ent], ent: i32) -> &'static str {
    if ent < 0 {
        return "none";
    }
    match ents.get(ent as usize) {
        Some(e) => e.class(ent as usize),
        None => "out of list",
    }
}

fn read(dir: &Path, file: &str) -> Inv {
    let stream = std::fs::read(dir.join(file)).expect(file);
    let v = validate(&stream).unwrap_or_else(|e| panic!("{file}: {e}"));
    println!("`{file}`: valid; {} PM_Move, {} synthetic calls, {} queries\n", v.calls_move, v.calls_synthetic, v.queries);
    let mut inv = Inv {
        reference: std::fs::read_to_string(dir.join("reference.txt"))
            .ok()
            .and_then(|s| s.split_whitespace().next().map(str::to_owned))
            .unwrap_or_default(),
        ..Inv::default()
    };
    let mut physents: Vec<Ent> = Vec::new();
    for (k, p) in chunks(&stream) {
        match k {
            kind::CALL_BEGIN => {
                inv.calls += 1;
                physents.clear();
            }
            kind::ENTITIES => {
                let mut d = Dec(p);
                let list = d.u8().unwrap();
                let n = d.u32().unwrap() as usize;
                let mut ents = Vec::with_capacity(n);
                for _ in 0..n {
                    let raw = d.take(PE_SIZE).unwrap();
                    let model = d.str().unwrap().map(|m| String::from_utf8_lossy(m).into_owned()).unwrap_or_default();
                    let model_type = d.i32().unwrap();
                    ents.push(Ent { player: i32_at(raw, PE_PLAYER) != 0, solid: i32_at(raw, PE_SOLID), model, model_type });
                }
                if list == 0 {
                    let mut players = 0;
                    let mut brush = 0;
                    let mut other = 0;
                    for (i, e) in ents.iter().enumerate() {
                        match e.class(i) {
                            "player" => players += 1,
                            "brush entity" => {
                                brush += 1;
                                inv.brush_models.insert(format!("{} (solid {}, type {})", e.model, e.solid, e.model_type));
                            }
                            "other" => other += 1,
                            _ => {}
                        }
                    }
                    let key = format!("world + {players} players + {brush} brush + {other} other");
                    *inv.physents_per_call.entry(key).or_default() += 1;
                    inv.max_physents = inv.max_physents.max(ents.len());
                    physents = ents;
                }
            }
            kind::QUERY => {
                let q = Query::decode(p).unwrap();
                if q.depth != 0 {
                    continue;
                }
                let watched = matches!(
                    q.fn_id,
                    F_TEST_POS | F_POINT_CONTENTS | F_HULL_POINT_CONTENTS | F_PLAYER_TRACE | F_TRACE_MODEL | F_TRACE_TEXTURE
                );
                if !watched {
                    continue;
                }
                *inv.per_fn_hull.entry((q.fn_id, q.usehull)).or_default() += 1;
                match q.fn_id {
                    F_PLAYER_TRACE => {
                        // args: vec3 start, vec3 end, i32 flags, i32 ignore_pe; result: pmtrace.
                        let flags = i32_at(&q.args, 24);
                        *inv.trace_flags.entry(flags).or_default() += 1;
                        let r = &q.result;
                        if i32_at(r, TR_ALLSOLID) != 0 {
                            inv.trace_allsolid += 1;
                        }
                        if i32_at(r, TR_STARTSOLID) != 0 {
                            inv.trace_startsolid += 1;
                        }
                        let fraction = f32_at(r, TR_FRACTION);
                        if fraction > 0.0 && fraction < 1.0 {
                            inv.trace_partial += 1;
                        }
                        let hit = if fraction >= 1.0 { "clear (fraction 1)" } else { classify_hit(&physents, i32_at(r, TR_ENT)) };
                        *inv.trace_hit.entry(hit).or_default() += 1;
                    }
                    F_TEST_POS => {
                        // result: i32 blocking physent index (-1 = free), then a trace if asked for.
                        let idx = i32_at(&q.result, 0);
                        let what = if idx < 0 { "free" } else { classify_hit(&physents, idx) };
                        *inv.testpos_result.entry(what).or_default() += 1;
                    }
                    F_POINT_CONTENTS => {
                        *inv.contents.entry(i32_at(&q.result, 0)).or_default() += 1;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    inv
}

fn fn_name(id: u16) -> &'static str {
    match id {
        F_TEST_POS => "PM_TestPlayerPosition",
        F_POINT_CONTENTS => "PM_PointContents",
        F_HULL_POINT_CONTENTS => "PM_HullPointContents",
        F_PLAYER_TRACE => "PM_PlayerTrace",
        F_TRACE_MODEL => "PM_TraceModel",
        F_TRACE_TEXTURE => "PM_TraceTexture",
        _ => "?",
    }
}

fn contents_name(c: i32) -> String {
    let n = match c {
        -1 => "EMPTY",
        -2 => "SOLID",
        -3 => "WATER",
        -4 => "SLIME",
        -5 => "LAVA",
        -6 => "SKY",
        -16 => "LADDER",
        _ => "",
    };
    format!("{c} {n}").trim().to_owned()
}

fn main() {
    let dirs: Vec<String> = std::env::args().skip(1).collect();
    assert!(!dirs.is_empty(), "usage: wq_inventory <out-dir>... | wq_inventory --same <out-dir> <out-dir>");
    if dirs[0] == "--same" {
        return same(Path::new(&dirs[1]), Path::new(&dirs[2]));
    }
    for d in &dirs {
        let path = Path::new(d);
        let mut files = vec!["pmove-v2.bin"];
        if path.join("pmove-random.bin").exists() {
            files.push("pmove-random.bin");
        }
        for file in files {
            report(path, file);
        }
        if path.join("sv-random.bin").exists() {
            sv_report(path);
        }
    }
}

fn report(path: &Path, file: &str) {
    {
        let inv = read(path, file);
        let name = format!("{}/{file}", path.file_name().unwrap().to_string_lossy());
        println!("### `{name}` (reference `{}`)\n", inv.reference);
        println!("Calls: {}. Largest physent list: {}.\n", inv.calls, inv.max_physents);
        println!("| callback | usehull | queries |\n|---|---:|---:|");
        for ((f, h), n) in &inv.per_fn_hull {
            println!("| `{}` | {h} | {n} |", fn_name(*f));
        }
        println!("\n`PM_PlayerTrace` flags: {}", fmt_map(&inv.trace_flags, |k| format!("{k:#x}")));
        println!(
            "\n`PM_PlayerTrace` outcome: {}; partial fraction {}, startsolid {}, allsolid {}",
            fmt_map(&inv.trace_hit, |k| k.to_string()),
            inv.trace_partial,
            inv.trace_startsolid,
            inv.trace_allsolid
        );
        println!("\n`PM_TestPlayerPosition` result: {}", fmt_map(&inv.testpos_result, |k| k.to_string()));
        println!("\n`PM_PointContents` result: {}", fmt_map(&inv.contents, |k| contents_name(*k)));
        println!("\nPhysent lists per call: {}", fmt_map(&inv.physents_per_call, |k| k.clone()));
        let brush: Vec<&String> = inv.brush_models.iter().collect();
        println!("\nBrush entities seen ({}): {}\n", brush.len(), brush.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "));
    }
}

/// Reproducibility: two wq-random runs with the same map and seed must ask the same questions and get the same
/// answers. Entity snapshots and STREAM_INFO are not compared (they hold process pointers and times).
fn same(a: &Path, b: &Path) {
    let sv = |d: &Path| wqr::read(&std::fs::read(d.join("sv-random.bin")).unwrap()).unwrap().queries;
    let (qa, qb) = (sv(a), sv(b));
    let diff = qa.iter().zip(&qb).filter(|(x, y)| x != y).count();
    println!("sv-random.bin: {} and {} queries, {} differ", qa.len(), qb.len(), diff + qa.len().abs_diff(qb.len()));
    let pmq_queries = |d: &Path| -> Vec<Query> {
        let bytes = std::fs::read(d.join("pmove-random.bin")).unwrap();
        chunks(&bytes).filter(|(k, _)| *k == kind::QUERY).map(|(_, p)| Query::decode(p).unwrap()).collect()
    };
    let (pa, pb) = (pmq_queries(a), pmq_queries(b));
    let diff = pa.iter().zip(&pb).filter(|(x, y)| x != y).count();
    println!("pmove-random.bin: {} and {} queries, {} differ", pa.len(), pb.len(), diff + pa.len().abs_diff(pb.len()));
}

fn sv_report(path: &Path) {
    let bytes = std::fs::read(path.join("sv-random.bin")).expect("sv-random.bin");
    let c = wqr::read(&bytes).unwrap_or_else(|e| panic!("sv-random.bin: {e}"));
    let class: BTreeMap<i32, String> = c
        .edicts
        .iter()
        .map(|e| (e.index, e.classname.as_deref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()))
        .collect();
    let mut per: BTreeMap<String, u64> = BTreeMap::new();
    let mut hit: BTreeMap<String, u64> = BTreeMap::new();
    let mut contents: BTreeMap<i32, u64> = BTreeMap::new();
    let (mut startsolid, mut partial, mut textures) = (0u64, 0u64, BTreeSet::new());
    for q in &c.queries {
        let mut d = Dec(&q.args);
        let label = match q.kind {
            SvKind::TraceHull => {
                for _ in 0..6 {
                    d.f32();
                }
                let _nm = d.i32();
                format!("{} hull {}", q.kind.name(), d.i32().unwrap())
            }
            SvKind::TraceLine => {
                for _ in 0..6 {
                    d.f32();
                }
                format!("{} no_monsters {}", q.kind.name(), d.i32().unwrap())
            }
            k => k.name().to_string(),
        };
        *per.entry(label).or_default() += 1;
        match q.kind {
            SvKind::PointContents => *contents.entry(i32::from_le_bytes(q.result[..4].try_into().unwrap())).or_default() += 1,
            SvKind::TraceTexture => {
                if let Some(Some(t)) = Dec(&q.result).str() {
                    textures.insert(String::from_utf8_lossy(t).into_owned());
                }
            }
            _ => {
                let r = &q.result;
                let f = f32_at(r, TR_FRACTION);
                if i32_at(r, TR_STARTSOLID) != 0 {
                    startsolid += 1;
                }
                if f > 0.0 && f < 1.0 {
                    partial += 1;
                }
                let idx = i32_at(r, TR_PHIT);
                let what = if f >= 1.0 && idx <= 0 {
                    "clear".to_string()
                } else {
                    class.get(&idx).cloned().unwrap_or_else(|| format!("index {idx}"))
                };
                *hit.entry(format!("{}: {what}", q.kind.name())).or_default() += 1;
            }
        }
    }
    println!("### `{}/sv-random.bin`\n", path.file_name().unwrap().to_string_lossy());
    println!("Valid; {} queries, {} entities. {}\n", c.queries.len(), c.edicts.len(), c.info.iter().filter(|l| l.starts_with("map=") || l.starts_with("seed=") || l.starts_with("bounds=")).cloned().collect::<Vec<_>>().join("; "));
    println!("| query | count |\n|---|---:|");
    for (k, v) in &per {
        println!("| `{k}` | {v} |");
    }
    println!("\nTrace outcomes (by the hit entity's class): {}", fmt_map(&hit, |k| k.clone()));
    println!("\nTraces: startsolid {startsolid}, partial fraction {partial}");
    println!("\n`pfnPointContents` results: {}", fmt_map(&contents, |k| contents_name(*k)));
    println!("\nTexture names returned: {}\n", textures.len());
}

fn fmt_map<K, F: Fn(&K) -> String>(m: &BTreeMap<K, u64>, f: F) -> String {
    m.iter().map(|(k, v)| format!("{} {v}", f(k))).collect::<Vec<_>>().join(", ")
}
