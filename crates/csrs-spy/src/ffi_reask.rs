// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: **re-ask** mode (`CSRS_SPY_REASK=<pmove-v2.bin>`), for comparing engine builds.
//!
//! At the end of a scenario (the director's `end`), every recorded `PM_Move` call of the given stream
//! is set up in the engine's own `playermove_t` (state, entity lists, hulls, move variables), and
//! each recorded **world query** is asked again through the engine's callbacks. The answers are
//! compared with the recorded ones (`compare.rs`). Run with the engine build that made the
//! recording, every answer must be identical (a check of the method); run with another engine
//! build, every difference comes from that build's arithmetic. The engine's struct is restored
//! afterwards.
//!
//! Recorded pointers belong to the recording process. Brush models are found again by name and
//! studio models by entity number, from the entity lists of this process's live calls (the same
//! scenario visits the same places with the same players). A call that needs a model this process
//! has not seen is skipped and counted.

use core::ffi::{c_char, c_int};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

use crate::compare::{self, CallReport, Stats};
use crate::pmq::{self, layout as L, Dec, Enc, Fn};
use crate::record::pm;
use crate::stream::{self, Event, RecCall};

const PHYSENT_STUDIOMODEL: usize = 52; // offsetof(physent_t, studiomodel), layout/head-fields.c
const PHYSENT_INFO: usize = 80; // offsetof(physent_t, info), same check

/// The engine's playermove_t (the same struct for the whole process) and the models seen in it.
static mut LAST_PM: *mut u8 = core::ptr::null_mut();
static mut MODELS: Option<HashMap<Vec<u8>, usize>> = None;
static mut STUDIO: Option<HashMap<i32, usize>> = None;

unsafe fn rd_i32(p: *const u8, off: usize) -> i32 {
    core::ptr::read_unaligned(p.add(off) as *const i32)
}
unsafe fn rd_ptr(p: *const u8, off: usize) -> usize {
    core::ptr::read_unaligned(p.add(off) as *const usize)
}
unsafe fn wr(p: *mut u8, off: usize, b: &[u8]) {
    core::ptr::copy_nonoverlapping(b.as_ptr(), p.add(off), b.len());
}
unsafe fn wr_ptr(p: *mut u8, off: usize, v: usize) {
    core::ptr::write_unaligned(p.add(off) as *mut usize, v);
}

/// Called after every live `PM_Move` (from `ffi_pm::record_call`): notes the struct and the models
/// in its three entity lists (physents, moveents, visents: a brush model can appear only in visents). Cheap: a few dozen entities per call.
#[allow(static_mut_refs)]
pub unsafe fn note_live_call(p: *mut u8) {
    if std::env::var_os("CSRS_SPY_REASK").is_none() && std::env::var_os("CSRS_SPY_WQRANDOM").is_none() {
        return;
    }
    LAST_PM = p;
    let models = MODELS.get_or_insert_with(HashMap::new);
    let studio = STUDIO.get_or_insert_with(HashMap::new);
    for (count_off, base, max) in [(pm::HEAD - 4, L::PHYSENTS, L::MAX_PHYSENTS), (pm::NUMMOVEENT, L::MOVEENTS, L::MAX_MOVEENTS), (pm::NUMVISENT, L::VISENTS, L::MAX_PHYSENTS)] {
        let n = (rd_i32(p, count_off).max(0) as usize).min(max);
        for i in 0..n {
            let pe = p.add(base + i * L::PHYSENT_SIZE);
            let m = rd_ptr(pe, L::PHYSENT_MODEL);
            if m != 0 {
                let name = core::slice::from_raw_parts((m + L::MODEL_NAME) as *const u8, L::MODEL_NAME_LEN);
                let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                models.entry(name[..end].to_vec()).or_insert(m);
            }
            let s = rd_ptr(pe, PHYSENT_STUDIOMODEL);
            if s != 0 {
                studio.insert(rd_i32(pe, PHYSENT_INFO), s);
            }
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PmTrace([u32; 17]);

fn trace_bytes(t: &PmTrace) -> &[u8] {
    unsafe { core::slice::from_raw_parts(t.0.as_ptr() as *const u8, 68) }
}

const ASKED: [Fn; 11] = [
    Fn::TestPlayerPosition,
    Fn::PointContents,
    Fn::TruePointContents,
    Fn::HullPointContents,
    Fn::PlayerTrace,
    Fn::TraceLine,
    Fn::GetModelType,
    Fn::GetModelBounds,
    Fn::HullForBsp,
    Fn::TraceModel,
    Fn::TraceTexture,
];

#[derive(Default)]
struct Totals {
    calls: u64,
    skipped: BTreeCount,
    per_fn: std::collections::BTreeMap<&'static str, (u64, u64)>,
}
type BTreeCount = std::collections::BTreeMap<String, u64>;

/// Sets up one recorded call in the engine's struct. Err: why the call cannot be set up here.
#[allow(static_mut_refs)]
unsafe fn setup(p: *mut u8, movevars: *mut u8, c: &RecCall) -> Result<(), String> {
    let (models, studio) = (MODELS.as_ref().ok_or("no live call seen")?, STUDIO.as_ref().ok_or("no live call seen")?);
    let b = &c.before;
    wr(p, 0, &b.head);
    for (list, base, count_off) in [(0usize, L::PHYSENTS, None), (1, L::MOVEENTS, Some(pm::NUMMOVEENT)), (2, L::VISENTS, Some(pm::NUMVISENT))] {
        for (i, e) in c.ents[list].iter().enumerate() {
            let at = base + i * L::PHYSENT_SIZE;
            wr(p, at, &e.raw);
            let m = u32::from_le_bytes(e.raw[L::PHYSENT_MODEL..L::PHYSENT_MODEL + 4].try_into().unwrap());
            if m != 0 {
                let name = e.model_name.clone().unwrap_or_default();
                let live = models.get(&name).ok_or_else(|| format!("model {} not seen live", String::from_utf8_lossy(&name)))?;
                wr_ptr(p, at + L::PHYSENT_MODEL, *live);
            }
            let s = u32::from_le_bytes(e.raw[PHYSENT_STUDIOMODEL..PHYSENT_STUDIOMODEL + 4].try_into().unwrap());
            if s != 0 {
                let info = i32::from_le_bytes(e.raw[PHYSENT_INFO..PHYSENT_INFO + 4].try_into().unwrap());
                let live = studio.get(&info).ok_or_else(|| format!("studio model of entity {info} not seen live"))?;
                wr_ptr(p, at + PHYSENT_STUDIOMODEL, *live);
            }
        }
        if let Some(off) = count_off {
            wr(p, off, &(if list == 1 { b.nummoveent } else { b.numvisent }).to_le_bytes());
        }
    }
    wr(p, pm::CMD, &b.cmd);
    wr(p, pm::NUMTOUCH, &0i32.to_le_bytes());
    wr(p, pm::PHYSINFO, &b.physinfo);
    wr(movevars, 0, &b.movevars);
    wr_ptr(p, pm::MOVEVARS_PTR, movevars as usize);
    wr(p, pm::PLAYER_MINS, &b.hulls);
    Ok(())
}

fn v3(d: &mut Dec) -> Option<[f32; 3]> {
    Some([d.f32()?, d.f32()?, d.f32()?])
}

/// Asks one recorded query again. Returns the engine's answer, encoded as the spy encodes results,
/// with process-specific pointers replaced by the recorded values. None: not a world query, or its
/// arguments refer to something this call cannot provide.
unsafe fn ask(p: *mut u8, q: &pmq::Query, hulls: &mut HashMap<i32, usize>) -> Option<Vec<u8>> {
    let f = pmq::fn_info(q.fn_id)?.0;
    let cb = rd_ptr(p, pmq::FNS[q.fn_id as usize - 1].3);
    if cb == 0 {
        return None;
    }
    wr(p, pm::H_USEHULL, &q.usehull.to_le_bytes());
    let mut d = Dec(&q.args);
    let mut o = Enc::default();
    let physent = |d: &mut Dec| -> Option<*mut u8> {
        let (list, idx) = (d.u8()?, d.u32()? as usize);
        let base = match list {
            0 => L::PHYSENTS,
            1 => L::MOVEENTS,
            2 => L::VISENTS,
            _ => return None,
        };
        Some(p.add(base + idx * L::PHYSENT_SIZE))
    };
    #[allow(static_mut_refs)]
    let model = |d: &mut Dec| -> Option<usize> {
        let _raw = d.u32()?;
        let name = d.str()?;
        let _ty = d.i32()?;
        MODELS.as_ref()?.get(name?).copied()
    };
    match f {
        Fn::TestPlayerPosition => {
            let (mut pos, want) = (v3(&mut d)?, d.u8()?);
            let mut t = PmTrace([0; 17]);
            let tp = if want == 1 { &mut t as *mut PmTrace } else { core::ptr::null_mut() };
            let r = core::mem::transmute::<usize, unsafe extern "C" fn(*mut f32, *mut PmTrace) -> c_int>(cb)(pos.as_mut_ptr(), tp);
            o.i32(r);
            if want == 1 {
                o.bytes(trace_bytes(&t));
            }
        }
        Fn::PointContents => {
            let (mut pt, want) = (v3(&mut d)?, d.u8()?);
            let mut tc: c_int = 0;
            let r = core::mem::transmute::<usize, unsafe extern "C" fn(*mut f32, *mut c_int) -> c_int>(cb)(pt.as_mut_ptr(), if want == 1 { &mut tc } else { core::ptr::null_mut() });
            o.i32(r);
            if want == 1 {
                o.i32(tc);
            }
        }
        Fn::TruePointContents => {
            let mut pt = v3(&mut d)?;
            o.i32(core::mem::transmute::<usize, unsafe extern "C" fn(*mut f32) -> c_int>(cb)(pt.as_mut_ptr()));
        }
        Fn::HullPointContents => {
            let (_raw, handle, present) = (d.u32()?, d.i32()?, d.u8()?);
            if present == 1 {
                d.take(L::HULL_DATA.len())?;
            }
            let (num, mut pt) = (d.i32()?, v3(&mut d)?);
            let hull = *hulls.get(&handle)?;
            o.i32(core::mem::transmute::<usize, unsafe extern "C" fn(usize, c_int, *mut f32) -> c_int>(cb)(hull, num, pt.as_mut_ptr()));
        }
        Fn::PlayerTrace => {
            let (mut s, mut e, flags, ign) = (v3(&mut d)?, v3(&mut d)?, d.i32()?, d.i32()?);
            let t = core::mem::transmute::<usize, unsafe extern "C" fn(*mut f32, *mut f32, c_int, c_int) -> PmTrace>(cb)(s.as_mut_ptr(), e.as_mut_ptr(), flags, ign);
            o.bytes(trace_bytes(&t));
        }
        Fn::TraceLine => {
            let (mut s, mut e, flags, uh, ign) = (v3(&mut d)?, v3(&mut d)?, d.i32()?, d.i32()?, d.i32()?);
            let t = core::mem::transmute::<usize, unsafe extern "C" fn(*mut f32, *mut f32, c_int, c_int, c_int) -> *const PmTrace>(cb)(s.as_mut_ptr(), e.as_mut_ptr(), flags, uh, ign);
            o.u8(!t.is_null() as u8);
            if !t.is_null() {
                o.bytes(trace_bytes(&*t));
            }
        }
        Fn::GetModelType => {
            let m = model(&mut d)?;
            o.i32(core::mem::transmute::<usize, unsafe extern "C" fn(usize) -> c_int>(cb)(m));
        }
        Fn::GetModelBounds => {
            let m = model(&mut d)?;
            let (mut mins, mut maxs) = ([0f32; 3], [0f32; 3]);
            core::mem::transmute::<usize, unsafe extern "C" fn(usize, *mut f32, *mut f32)>(cb)(m, mins.as_mut_ptr(), maxs.as_mut_ptr());
            o.opt_vec3(Some(mins)).opt_vec3(Some(maxs));
        }
        Fn::HullForBsp => {
            let pe = physent(&mut d)?;
            let mut off = [0f32; 3];
            let h = core::mem::transmute::<usize, unsafe extern "C" fn(*mut u8, *mut f32) -> usize>(cb)(pe, off.as_mut_ptr());
            // The recorded result: hullref(raw pointer, own ordinal, present, hull_t[8..40]), offset.
            let raw = Dec(&q.result).u32().unwrap_or(0);
            o.u32(raw).i32(q.ordinal as i32);
            if h == 0 {
                o.u8(0);
            } else {
                o.u8(1).bytes(core::slice::from_raw_parts((h + L::HULL_DATA.start) as *const u8, L::HULL_DATA.len()));
                hulls.insert(q.ordinal as i32, h);
            }
            o.opt_vec3(Some(off));
        }
        Fn::TraceModel => {
            let pe = physent(&mut d)?;
            let (mut s, mut e, want) = (v3(&mut d)?, v3(&mut d)?, d.u8()?);
            let mut t = [0u8; 56];
            let r = core::mem::transmute::<usize, unsafe extern "C" fn(*mut u8, *mut f32, *mut f32, *mut u8) -> f32>(cb)(pe, s.as_mut_ptr(), e.as_mut_ptr(), if want == 1 { t.as_mut_ptr() } else { core::ptr::null_mut() });
            o.f32(r);
            if want == 1 {
                // trace_t.ent is an engine pointer: take the recorded value.
                let rec = &q.result;
                if rec.len() >= 4 + 56 {
                    t[48..52].copy_from_slice(&rec[4 + 48..4 + 52]);
                }
                o.bytes(&t);
            }
        }
        Fn::TraceTexture => {
            let (ground, mut s, mut e) = (d.i32()?, v3(&mut d)?, v3(&mut d)?);
            let r = core::mem::transmute::<usize, unsafe extern "C" fn(c_int, *mut f32, *mut f32) -> *const c_char>(cb)(ground, s.as_mut_ptr(), e.as_mut_ptr());
            o.str((!r.is_null()).then(|| core::ffi::CStr::from_ptr(r).to_bytes()));
        }
        _ => return None,
    }
    Some(o.0)
}

/// The engine's `playermove_t` as the last live `PM_Move` left it (null before the first call). Noted only
/// when re-ask or wq-random mode is on.
pub unsafe fn last_pm() -> *mut u8 {
    LAST_PM
}

/// Runs re-ask mode if `CSRS_SPY_REASK` is set; writes `reask.md` and `reask.tsv` to `out`.
#[allow(static_mut_refs)]
pub unsafe fn run(out: &Path) -> Option<String> {
    let path = std::env::var("CSRS_SPY_REASK").ok()?;
    let p = LAST_PM;
    if p.is_null() {
        return Some("re-ask: no live PM_Move call seen, nothing done".into());
    }
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => return Some(format!("re-ask: {path}: {e}")),
    };
    let saved: Vec<u8> = core::slice::from_raw_parts(p, pm::SIZE).to_vec();
    let mut movevars = vec![0u8; pm::MOVEVARS_SIZE];
    let mut stats = Stats::new(30);
    let mut tot = Totals::default();
    let mut segment = String::from("(before the first mark)");
    let mut tsv = String::from("seq\tsegment\tasked\tdiffering\tfirst\n");
    for ev in stream::events(&data) {
        let c = match ev {
            Event::Mark(_, l) => {
                segment = l;
                continue;
            }
            Event::Call(c) if c.entry == 1 => c,
            _ => continue,
        };
        tot.calls += 1;
        if let Err(why) = setup(p, movevars.as_mut_ptr(), &c) {
            *tot.skipped.entry(why).or_default() += 1;
            continue;
        }
        let mut hulls = HashMap::new();
        let mut r = CallReport { seq: c.seq, ..Default::default() };
        let mut asked = 0u32;
        for q in c.queries.iter().filter(|q| q.depth == 0) {
            let Some((f, name, ..)) = pmq::fn_info(q.fn_id) else { continue };
            if !ASKED.contains(&f) {
                continue;
            }
            let Some(answer) = ask(p, q, &mut hulls) else {
                *tot.skipped.entry(format!("{name}: arguments not reproducible here")).or_default() += 1;
                continue;
            };
            asked += 1;
            let e = tot.per_fn.entry(name).or_default();
            e.0 += 1;
            if answer != q.result {
                e.1 += 1;
                let place = format!("query {} {name}", q.ordinal);
                match (compare::decode_result(q.fn_id, &q.result), compare::decode_result(q.fn_id, &answer)) {
                    (Some(a), Some(b)) => r.diffs.extend(compare::diff(&a, &b).into_iter().map(|d| (place.clone(), d))),
                    _ => r.logic.push(format!("undecodable result: {place}")),
                }
            }
        }
        let first = r.logic.first().cloned().or_else(|| r.diffs.first().map(|d| format!("{}: {}", d.0, d.1.name))).unwrap_or_default();
        let _ = writeln!(tsv, "{}\t{segment}\t{asked}\t{}\t{first}", c.seq, r.diffs.len() + r.logic.len());
        stats.add(&r, &segment);
    }
    wr(p, 0, &saved);

    let mut md = String::from("# Re-ask report\n\n");
    let _ = writeln!(md, "- recorded stream: `{path}` (mounted copy)");
    let _ = writeln!(md, "- engine of this run: `{}`", std::env::var("CSRS_SPY_ENGINE_SHA256").unwrap_or_else(|_| "unknown".into()));
    let _ = writeln!(md, "- `PM_Move` calls in the stream: {}; skipped: {}", tot.calls, tot.skipped.values().sum::<u64>());
    for (why, n) in &tot.skipped {
        let _ = writeln!(md, "  - {why}: {n}");
    }
    let _ = writeln!(md, "\n| Query | Asked | Different answer |\n|---|---:|---:|");
    for (name, (a, d)) in &tot.per_fn {
        let _ = writeln!(md, "| {name} | {a} | {d} |");
    }
    if !stats.fields.is_empty() || !stats.logic_kinds.is_empty() {
        let _ = writeln!(md, "\n## Differences per field\n\n| Field | Times | Max ULP | Max abs error | Histogram ({}) |\n|---|---:|---:|---:|---|", compare::BUCKETS.join(", "));
        for (k, s) in &stats.fields {
            let _ = writeln!(md, "| `{k}` | {} | {} | {:.3e} | {:?} |", s.count, s.max_ulp, s.max_abs, s.hist);
        }
        for (k, n) in &stats.logic_kinds {
            let _ = writeln!(md, "| `{k}` (not a float) | {n} | | | |");
        }
        let _ = writeln!(md, "\n## First calls with a non-float difference\n");
        for (seq, seg, lines) in &stats.first_logic {
            let _ = writeln!(md, "- seq {seq}, \"{seg}\": {}", lines.iter().take(6).cloned().collect::<Vec<_>>().join("; "));
        }
    }
    let _ = std::fs::write(out.join("reask.md"), &md);
    let _ = std::fs::write(out.join("reask.tsv"), &tsv);
    let asked: u64 = tot.per_fn.values().map(|x| x.0).sum();
    let differing: u64 = tot.per_fn.values().map(|x| x.1).sum();
    Some(format!("re-ask: {asked} world queries asked again, {differing} with a different answer, {} calls skipped (reask.md)", tot.skipped.values().sum::<u64>()))
}
