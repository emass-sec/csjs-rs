// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 2a: what the collision oracle already holds. Reads `pmove-v2.bin` recordings and counts the world
//! queries the engine answered, by callback, hull, trace flags and what was hit, plus the entities that took
//! part. Prints Markdown. Nothing is replayed or compared; this only maps the oracle's coverage.
//!
//! Usage: `wq_inventory <out-dir>...` (each a spy output folder holding `pmove-v2.bin` and `reference.txt`).
//!
//! Raw structs in the stream are i386 layouts (`docs/pmove-format.md`), so the offsets below are the i386 ones
//! (`csrs_abi::pm::PhysEnt` measured on i686), not the host's.
use csrs_spy::pmq::{chunks, kind, Dec, Query};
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

fn read(dir: &Path) -> Inv {
    let stream = std::fs::read(dir.join("pmove-v2.bin")).expect("pmove-v2.bin");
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
    assert!(!dirs.is_empty(), "usage: wq_inventory <out-dir>...");
    for d in &dirs {
        let path = Path::new(d);
        let inv = read(path);
        let name = path.file_name().unwrap().to_string_lossy();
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

fn fmt_map<K, F: Fn(&K) -> String>(m: &BTreeMap<K, u64>, f: F) -> String {
    m.iter().map(|(k, v)| format!("{} {v}", f(k))).collect::<Vec<_>>().join(", ")
}
