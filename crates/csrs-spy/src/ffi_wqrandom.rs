// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: **random world queries** (`CSRS_SPY_WQRANDOM=<n>[,<seed>]`), the S4 collision oracle
//! (`BUILD-PLAN.md`, stage S4, task 2c).
//!
//! At the end of a scenario (the director's `end`), with the map loaded, its entities spawned and the
//! scenario's players in place, the spy asks the running engine generated questions and records the answers:
//! - through the **engine functions the game library uses** (`pfnTraceLine`, `pfnTraceHull`, `pfnTraceModel`,
//!   `pfnTraceTexture`, `pfnPointContents`): `sv-random.bin` (format `CSRSWQ01`, `wqr.rs`), with a snapshot
//!   of every entity in use;
//! - through the **pmove callbacks** (`PM_PlayerTrace`, `PM_PointContents`, `PM_TestPlayerPosition`), in the
//!   engine's `playermove_t` as the last live `PM_Move` left it: `pmove-random.bin`, a v2 stream (`pmq.rs`)
//!   whose calls have entry 2 (synthetic: no movement call, only the spy's queries).
//!
//! The questions: points drawn uniformly in the world's bounds (kept when not solid or sky, so traces start in
//! the open or in water),
//! traces from them in random directions with lengths from 1 to 4096 units (log-uniform), every hull, both
//! `no_monsters` settings; then near-surface questions around each hit, at the distances of
//! `wqr::NEAR_SURFACE`; then traces aimed at players and through brush entities. Each answer is recorded as
//! the engine gave it. Nothing is compared here: the Rust side reads the files and must give the same answers.
//!
//! The spy's own calls go to the engine's original functions, so they do not count in the census.

use core::ffi::{c_char, c_int, CStr};
use std::io::Write as _;
use std::path::Path;

use csrs_abi::types::{Edict, EntVars, GlobalVars};

use crate::ffi::{globals_ptr, orig};
use crate::pmq::{self, Enc};
use crate::record::pm;
use crate::wqr::{self, add, kind, AreaNodeRec, EdictRec, Rng, SvKind, SvQuery, NEAR_SURFACE, TRACE_RESULT_SIZE, TR_PHIT};

const E_TRACE_LINE: usize = 31;
const E_TRACE_HULL: usize = 34;
const E_TRACE_MODEL: usize = 35;
const E_TRACE_TEXTURE: usize = 36;
const E_POINT_CONTENTS: usize = 45;
const E_INDEX_OF_EDICT: usize = 71;
const E_PENTITY_OF_ENT_INDEX: usize = 72;

const CONTENTS_SOLID: c_int = -2;
const CONTENTS_SKY: c_int = -6;

/// A start point for traces: anything a player could be in (empty, water, slime, lava, ladder, currents),
/// not solid or sky.
fn open(contents: c_int) -> bool {
    contents != CONTENTS_SOLID && contents != CONTENTS_SKY
}
const SOLID_BSP: c_int = 4;
const FL_CLIENT: c_int = 1 << 3;

type TraceLineFn = unsafe extern "C" fn(*const f32, *const f32, c_int, *mut Edict, *mut u8);
type TraceHullFn = unsafe extern "C" fn(*const f32, *const f32, c_int, c_int, *mut Edict, *mut u8);
type TraceModelFn = unsafe extern "C" fn(*const f32, *const f32, c_int, *mut Edict, *mut u8);
type TraceTextureFn = unsafe extern "C" fn(*mut Edict, *const f32, *const f32) -> *const c_char;
type PointContentsFn = unsafe extern "C" fn(*const f32) -> c_int;

#[repr(C)]
#[derive(Clone, Copy)]
struct PmTrace([u32; 17]);

struct Asker {
    out: Vec<u8>,
    next: u32,
    per_kind: [u64; 6],
}

impl Asker {
    unsafe fn index(&self, e: *mut Edict) -> i32 {
        if e.is_null() {
            -1
        } else {
            orig::<unsafe extern "C" fn(*const Edict) -> c_int>(E_INDEX_OF_EDICT)(e)
        }
    }
    unsafe fn edict(&self, index: i32) -> *mut Edict {
        if index < 0 {
            core::ptr::null_mut()
        } else {
            orig::<unsafe extern "C" fn(c_int) -> *mut Edict>(E_PENTITY_OF_ENT_INDEX)(index)
        }
    }
    fn push(&mut self, kind: SvKind, args: Enc, result: Vec<u8>) {
        for b in crate::ffi_blend::take_pending() {
            pmq::chunk(&mut self.out, wqr::kind::STUDIO_BONES, &b.encode());
        }
        let q = SvQuery { ordinal: self.next, kind, args: args.0, result };
        pmq::chunk(&mut self.out, wqr::kind::SV_QUERY, &q.encode());
        self.next += 1;
        self.per_kind[kind as usize] += 1;
    }
    /// The result as recorded: the raw TraceResult with `pHit` replaced by the hit edict's index.
    unsafe fn trace_result(&self, tr: &mut [u8; TRACE_RESULT_SIZE]) -> (Vec<u8>, f32, [f32; 3], [f32; 3]) {
        let hit = core::ptr::read_unaligned(tr.as_ptr().add(TR_PHIT) as *const *mut Edict);
        let idx = self.index(hit);
        tr[TR_PHIT..TR_PHIT + 4].copy_from_slice(&idx.to_le_bytes());
        let f = |o: usize| f32::from_le_bytes(tr[o..o + 4].try_into().unwrap());
        (tr.to_vec(), f(16), [f(20), f(24), f(28)], [f(36), f(40), f(44)])
    }
    unsafe fn trace_line(&mut self, a: [f32; 3], b: [f32; 3], no_monsters: i32, skip: i32) -> (f32, [f32; 3], [f32; 3]) {
        let mut tr = [0u8; TRACE_RESULT_SIZE];
        orig::<TraceLineFn>(E_TRACE_LINE)(a.as_ptr(), b.as_ptr(), no_monsters, self.edict(skip), tr.as_mut_ptr());
        let (r, f, end, n) = self.trace_result(&mut tr);
        let mut e = Enc::default();
        e.vec3(a).vec3(b).i32(no_monsters).i32(skip);
        self.push(SvKind::TraceLine, e, r);
        (f, end, n)
    }
    unsafe fn trace_hull(&mut self, a: [f32; 3], b: [f32; 3], no_monsters: i32, hull: i32, skip: i32) {
        let mut tr = [0u8; TRACE_RESULT_SIZE];
        orig::<TraceHullFn>(E_TRACE_HULL)(a.as_ptr(), b.as_ptr(), no_monsters, hull, self.edict(skip), tr.as_mut_ptr());
        let (r, ..) = self.trace_result(&mut tr);
        let mut e = Enc::default();
        e.vec3(a).vec3(b).i32(no_monsters).i32(hull).i32(skip);
        self.push(SvKind::TraceHull, e, r);
    }
    unsafe fn trace_model(&mut self, a: [f32; 3], b: [f32; 3], hull: i32, ent: i32) {
        let mut tr = [0u8; TRACE_RESULT_SIZE];
        orig::<TraceModelFn>(E_TRACE_MODEL)(a.as_ptr(), b.as_ptr(), hull, self.edict(ent), tr.as_mut_ptr());
        let (r, ..) = self.trace_result(&mut tr);
        let mut e = Enc::default();
        e.vec3(a).vec3(b).i32(hull).i32(ent);
        self.push(SvKind::TraceModel, e, r);
    }
    unsafe fn trace_texture(&mut self, ent: i32, a: [f32; 3], b: [f32; 3]) {
        let r = orig::<TraceTextureFn>(E_TRACE_TEXTURE)(self.edict(ent), a.as_ptr(), b.as_ptr());
        let mut o = Enc::default();
        o.str((!r.is_null()).then(|| CStr::from_ptr(r).to_bytes()));
        let mut e = Enc::default();
        e.i32(ent).vec3(a).vec3(b);
        self.push(SvKind::TraceTexture, e, o.0);
    }
    unsafe fn point_contents(&mut self, p: [f32; 3]) -> c_int {
        let c = orig::<PointContentsFn>(E_POINT_CONTENTS)(p.as_ptr());
        let mut e = Enc::default();
        e.vec3(p);
        self.push(SvKind::PointContents, e, c.to_le_bytes().to_vec());
        c
    }
}

unsafe fn string(base: *const c_char, s: c_int) -> Option<Vec<u8>> {
    if base.is_null() || s == 0 {
        return None;
    }
    Some(CStr::from_ptr(base.offset(s as isize)).to_bytes().to_vec())
}

struct Ent {
    index: i32,
    solid: c_int,
    flags: c_int,
    origin: [f32; 3],
    mins: [f32; 3],
    maxs: [f32; 3],
    absmin: [f32; 3],
    absmax: [f32; 3],
    inline_model: bool,
}

/// Snapshot of every entity in use, written as EDICT chunks; returns the ones the generator aims at.
unsafe fn snapshot(a: &mut Asker, g: *const GlobalVars) -> Vec<Ent> {
    let base = (*g).pStringBase;
    let mut ents = Vec::new();
    for i in 0..(*g).maxEntities {
        let ed = a.edict(i);
        if ed.is_null() || (*ed).free != 0 {
            continue;
        }
        let v: &EntVars = &(*ed).v;
        let model = string(base, v.model);
        let raw = core::slice::from_raw_parts(core::ptr::addr_of!((*ed).v) as *const u8, core::mem::size_of::<EntVars>());
        let rec = EdictRec { index: i, serial: (*ed).serialnumber, classname: string(base, v.classname), model: model.clone(), entvars: raw.to_vec() };
        pmq::chunk(&mut a.out, kind::EDICT, &rec.encode());
        ents.push(Ent {
            index: i,
            solid: v.solid,
            flags: v.flags,
            origin: v.origin,
            mins: v.mins,
            maxs: v.maxs,
            absmin: v.absmin,
            absmax: v.absmax,
            inline_model: model.is_some_and(|m| m.first() == Some(&b'*')),
        });
    }
    ents
}

/// The engine's area tree with its link lists (`areanode_t`, `engine/physint.h:57-65`; `link_t` is two
/// pointers, `xash3d_types.h:58-61`; an entity's link is `edict_t::area` at offset 8). Each list is a ring
/// through its head; an entry maps back to its edict index by the edicts' array (`edict_t` is 804 bytes).
/// Every pointer is checked against the node array or the edict array before it is read; a walk stops at
/// 4096 steps. `None` without the physics API, or when anything does not check out.
unsafe fn area_links() -> Option<Vec<AreaNodeRec>> {
    const NODES: usize = 32;
    const NODE_SIZE: usize = 40;
    const AREA_OFS: usize = 8;
    let base = crate::ffi_mdump::headnode();
    let g = globals_ptr() as *const GlobalVars;
    if base == 0 || g.is_null() {
        return None;
    }
    let e0 = orig::<unsafe extern "C" fn(c_int) -> *mut Edict>(E_PENTITY_OF_ENT_INDEX)(0) as usize;
    let max = (*g).maxEntities as usize;
    let esize = core::mem::size_of::<Edict>();
    let rd = |a: usize| core::ptr::read_unaligned(a as *const usize);
    let node_index = |p: usize| -> Option<i32> {
        if p == 0 {
            return Some(-1);
        }
        let off = p.checked_sub(base)?;
        (off % NODE_SIZE == 0 && off / NODE_SIZE < NODES).then_some((off / NODE_SIZE) as i32)
    };
    let mut out = Vec::new();
    for i in 0..NODES {
        let a = base + i * NODE_SIZE;
        let axis = core::ptr::read_unaligned(a as *const i32);
        let dist = core::ptr::read_unaligned((a + 4) as *const f32);
        let mut n = AreaNodeRec { axis, dist, children: [node_index(rd(a + 8))?, node_index(rd(a + 12))?], ..Default::default() };
        for (k, list) in n.lists.iter_mut().enumerate() {
            let head = a + 16 + 8 * k;
            let mut l = rd(head + 4); // next
            let mut steps = 0;
            while l != head {
                // An unused node (the engine builds 31 of 32) has a zeroed head.
                if l == 0 {
                    break;
                }
                let off = (l.checked_sub(AREA_OFS)?).checked_sub(e0)?;
                if off % esize != 0 || off / esize >= max {
                    return None;
                }
                list.push((off / esize) as i32);
                l = rd(l + 4);
                steps += 1;
                if steps > 4096 {
                    return None;
                }
            }
        }
        out.push(n);
    }
    Some(out)
}

/// The world model's bounds. The world edict's own `mins`/`maxs` stay zero: `SV_SpawnEntities` sets only its
/// model, solid and movetype (`sv_game.c:5131-5135`). So the bounds come from the engine's `PM_GetModelBounds`
/// on the world model (physent 0 of the last live `PM_Move`), or, without a live call, from the union of the
/// entities' boxes, widened by 512 units.
unsafe fn world_bounds(ents: &[Ent]) -> ([f32; 3], [f32; 3], &'static str) {
    let p = crate::ffi_reask::last_pm();
    if !p.is_null() {
        let model = core::ptr::read_unaligned(p.add(crate::pmq::layout::PHYSENTS + crate::pmq::layout::PHYSENT_MODEL) as *const usize);
        let f = core::ptr::read_unaligned(p.add(pmq::FNS[17 - 1].3) as *const usize);
        if model != 0 && f != 0 {
            let (mut lo, mut hi) = ([0f32; 3], [0f32; 3]);
            core::mem::transmute::<usize, unsafe extern "C" fn(usize, *mut f32, *mut f32)>(f)(model, lo.as_mut_ptr(), hi.as_mut_ptr());
            if lo != hi {
                return (lo, hi, "PM_GetModelBounds(world model)");
            }
        }
    }
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for e in ents.iter().filter(|e| e.index != 0) {
        for k in 0..3 {
            lo[k] = lo[k].min(e.absmin[k] - 512.0);
            hi[k] = hi[k].max(e.absmax[k] + 512.0);
        }
    }
    (lo, hi, "union of entity boxes + 512")
}

fn in_box(r: &mut Rng, lo: [f32; 3], hi: [f32; 3]) -> [f32; 3] {
    [r.range(lo[0], hi[0]), r.range(lo[1], hi[1]), r.range(lo[2], hi[2])]
}

/// Runs if `CSRS_SPY_WQRANDOM` is set. Writes `sv-random.bin` and `pmove-random.bin` to `out`.
pub unsafe fn run(out: &Path) -> Option<String> {
    let spec = std::env::var("CSRS_SPY_WQRANDOM").ok()?;
    let mut it = spec.split(',');
    let n: u32 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(4000);
    let seed: u64 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(1);
    let g = globals_ptr() as *const GlobalVars;
    if g.is_null() {
        return Some("wq-random: no globals, nothing done".into());
    }
    let mut a = Asker { out: wqr::MAGIC.to_vec(), next: 0, per_kind: [0; 6] };
    let mapname = string((*g).pStringBase, (*g).mapname).map(|m| String::from_utf8_lossy(&m).into_owned()).unwrap_or_default();
    let label = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty() && !v.contains('\n')).unwrap_or_else(|| "unknown".into());
    let info = format!(
        "format=1\nmap={mapname}\nn={n}\nseed={seed}\nreference={}\ngame_library_sha256={}\nengine_sha256={}\nlayout=i386\nentvars_t={}\nedict_t={}\ntrace_result={TRACE_RESULT_SIZE}, pHit as edict index\ntime={}\n",
        label("CSRS_SPY_REFERENCE"),
        label("CSRS_SPY_GAMELIB_SHA256"),
        label("CSRS_SPY_ENGINE_SHA256"),
        core::mem::size_of::<EntVars>(),
        core::mem::size_of::<Edict>(),
        (*g).time
    );
    pmq::chunk(&mut a.out, kind::STREAM_INFO, info.as_bytes());
    let ents = snapshot(&mut a, g);
    crate::ffi_blend::set_recording(true, a.edict(0) as usize);
    let area_before = area_links();
    if let Some(nodes) = &area_before {
        pmq::chunk(&mut a.out, kind::AREA_LINKS, &wqr::encode_area(nodes));
    }
    let (lo, hi, bounds_from) = world_bounds(&ents);
    let bounds = format!("bounds={lo:?} {hi:?} from {bounds_from}\n");
    pmq::chunk(&mut a.out, kind::STREAM_INFO, bounds.as_bytes());
    let mut r = Rng::new(seed);

    // 1. Free points: uniform in the world's bounds, kept when the engine says they are open (`open`). Every probe is
    //    a recorded query, so the contents of the whole volume are sampled too.
    let mut free = Vec::with_capacity(n as usize);
    let mut probes = 0u32;
    while free.len() < n as usize && probes < 40 * n {
        let p = in_box(&mut r, lo, hi);
        probes += 1;
        if open(a.point_contents(p)) {
            free.push(p);
        }
    }

    // 2. Traces from each free point, every hull and both no_monsters settings; near-surface questions at hits.
    let mut hits: Vec<([f32; 3], [f32; 3])> = Vec::new();
    for (i, &p) in free.iter().enumerate() {
        let len = if i % 16 == 0 { 0.0 } else { r.length() };
        let e = add(p, r.direction(), len);
        let nm = (i % 2) as i32;
        let (f, end, normal) = a.trace_line(p, e, nm, -1);
        a.trace_hull(p, e, nm, (i % 4) as i32, -1);
        if i % 8 == 0 {
            a.trace_texture(-1, p, e);
        }
        if f < 1.0 {
            hits.push((end, normal));
            let eps = NEAR_SURFACE[r.below(NEAR_SURFACE.len() as u32) as usize];
            let sign = if r.below(2) == 0 { 1.0 } else { -1.0 };
            let q = add(end, normal, eps * sign);
            a.point_contents(q);
            let q2 = add(q, r.direction(), r.length().min(64.0));
            a.trace_hull(q, q2, 1, r.below(4) as i32, -1);
            a.trace_line(q, q2, 1, -1);
        }
    }

    // 3. Aimed at players (box or hitbox, as the engine decides), skipping nobody. The start is an open
    //    point 16 to 1024 units from the target (up to 8 recorded probes); the trace runs a quarter past the target.
    for pl in ents.iter().filter(|e| e.flags & FL_CLIENT != 0 && e.solid != 0) {
        for k in 0..(n / 20).max(1) {
            let target = add(pl.origin, [r.range(pl.mins[0], pl.maxs[0]), r.range(pl.mins[1], pl.maxs[1]), r.range(pl.mins[2], pl.maxs[2])], 1.0);
            let mut start = None;
            for _ in 0..8 {
                let s = add(target, r.direction(), r.range(16.0, 1024.0));
                if open(a.point_contents(s)) {
                    start = Some(s);
                    break;
                }
            }
            let Some(p) = start else { continue };
            let far = add(p, [target[0] - p[0], target[1] - p[1], target[2] - p[2]], 1.25);
            a.trace_line(p, far, 0, -1);
            a.trace_hull(p, far, 0, (k % 4) as i32, -1);
        }
    }

    // 4. Through brush entities: segments across their boxes, as the world sees them and as the model alone.
    for b in ents.iter().filter(|e| e.solid == SOLID_BSP && e.inline_model) {
        let lo = add(b.absmin, [-64.0; 3], 1.0);
        let hi = add(b.absmax, [64.0; 3], 1.0);
        for k in 0..(n / 50).max(4) {
            let (s, e) = (in_box(&mut r, lo, hi), in_box(&mut r, lo, hi));
            a.trace_model(s, e, (k % 4) as i32, b.index);
            a.trace_line(s, e, 1, -1);
            if k % 4 == 0 {
                a.trace_texture(b.index, s, e);
            }
        }
    }

    let area_after = area_links();
    if let Some(nodes) = &area_after {
        pmq::chunk(&mut a.out, kind::AREA_LINKS, &wqr::encode_area(nodes));
    }
    let area_msg = match (&area_before, &area_after) {
        (Some(b), Some(x)) if b == x => "area links recorded, unchanged by the queries",
        (Some(_), Some(_)) => "area links CHANGED during the queries",
        _ => "area links not recorded (no physics API or a check failed)",
    };
    let sv_path = out.join("sv-random.bin");
    if let Err(e) = std::fs::File::create(&sv_path).and_then(|mut f| f.write_all(&a.out)) {
        return Some(format!("wq-random: {}: {e}", sv_path.display()));
    }
    let pm_msg = pmove_queries(out, &free, &hits, &mut r, n);
    crate::ffi_blend::set_recording(false, 0);
    let k = a.per_kind;
    Some(format!(
        "wq-random: {} queries in sv-random.bin ({} entities; {} free points from {probes} probes): TraceLine {}, TraceHull {}, PointContents {}, TraceModel {}, TraceTexture {}; {area_msg}; {pm_msg}",
        a.next,
        ents.len(),
        free.len(),
        k[SvKind::TraceLine as usize],
        k[SvKind::TraceHull as usize],
        k[SvKind::PointContents as usize],
        k[SvKind::TraceModel as usize],
        k[SvKind::TraceTexture as usize],
    ))
}

/// The pmove side: synthetic calls (entry 2) in a v2 stream of their own, asked through the recording hooks,
/// so the queries are encoded exactly as in a live recording.
unsafe fn pmove_queries(out: &Path, free: &[[f32; 3]], hits: &[([f32; 3], [f32; 3])], r: &mut Rng, n: u32) -> String {
    let p = crate::ffi_reask::last_pm();
    if p.is_null() {
        return "pmove-random.bin: no live PM_Move call seen, skipped".into();
    }
    if let Err(e) = crate::ffi_pm::switch_stream(out, "pmove-random.bin") {
        return format!("pmove-random.bin: {e}");
    }
    let saved: Vec<u8> = core::slice::from_raw_parts(p, pm::SIZE).to_vec();
    let cb = |id: u16| core::ptr::read_unaligned(p.add(pmq::FNS[id as usize - 1].3) as *const usize);
    let set_hull = |h: i32| core::ptr::write_unaligned(p.add(pm::H_USEHULL) as *mut i32, h);
    let time = *(globals_ptr() as *const f32);
    let mut asked = 0u64;
    let batch = 500usize;
    let jobs: Vec<usize> = (0..free.len().min(n as usize)).collect();
    for chunk in jobs.chunks(batch) {
        crate::ffi_pm::record_call(p, 2, -1, time, || {
            let trace: unsafe extern "C" fn(*mut f32, *mut f32, c_int, c_int) -> PmTrace = core::mem::transmute(cb(12));
            let contents: unsafe extern "C" fn(*mut f32, *mut c_int) -> c_int = core::mem::transmute(cb(9));
            let test: unsafe extern "C" fn(*mut f32, *mut PmTrace) -> c_int = core::mem::transmute(cb(3));
            for &i in chunk {
                let mut s = free[i];
                let mut e = add(s, r.direction(), if i % 16 == 0 { 0.0 } else { r.length() });
                set_hull((i % 4) as i32);
                trace(s.as_mut_ptr(), e.as_mut_ptr(), 0, -1);
                let mut tc: c_int = 0;
                contents(s.as_mut_ptr(), if i % 2 == 0 { &mut tc } else { core::ptr::null_mut() });
                let mut t = PmTrace([0; 17]);
                test(s.as_mut_ptr(), if i % 2 == 0 { &mut t } else { core::ptr::null_mut() });
                asked += 3;
                if !hits.is_empty() {
                    let (end, normal) = hits[i % hits.len()];
                    let eps = NEAR_SURFACE[r.below(NEAR_SURFACE.len() as u32) as usize];
                    let mut q = add(end, normal, eps);
                    let mut q2 = add(q, r.direction(), r.length().min(64.0));
                    set_hull(r.below(4) as i32);
                    trace(q.as_mut_ptr(), q2.as_mut_ptr(), 0, -1);
                    test(q.as_mut_ptr(), core::ptr::null_mut());
                    asked += 2;
                }
            }
        });
    }
    core::ptr::copy_nonoverlapping(saved.as_ptr(), p, pm::SIZE);
    crate::ffi_pm::flush();
    format!("{asked} queries in pmove-random.bin")
}
