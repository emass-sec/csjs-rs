// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: **random visibility queries** (`CSRS_SPY_VISRANDOM=<n>[,<seed>]`), the S4 task 5c oracle for
//! PVS/PAS. At the director's `end`, with the map loaded and the scenario's players in place, the spy records
//! (format `CSRSVQ01`, `vqr.rs`, file `vis-random.bin`):
//! 1. every entity in use with the PVS leafs and headnode the engine stored when it last linked it;
//! 2. fat sets from `pfnSetFatPVS` and `pfnSetFatPAS`: the centre and a random point of every leaf in
//!    a cluster (so every PVS and PHS row is reached); points at `vqr::PLANE_OFFSETS` from node planes (leaf
//!    boundaries, and the fat radius of 8); points anywhere in the world's box, solid included;
//! 3. `pfnCheckVisibility` for every entity against a sample of those sets and a null set, with the entity (and a
//!    beam's owner) as the call left it, since the headnode path writes into the edict;
//! 4. a probe entity the spy creates and links through `pfnSetSize`/`pfnSetOrigin` at generated boxes: random,
//!    huge (more than 48 leafs, so the engine falls back to the headnode), with a face exactly on an axial node
//!    plane, zero-sized on a plane, and `MOVETYPE_FOLLOW` (which copies the aiment's leafs); each link is checked
//!    with `pfnCheckVisibility` too. The probe is `SOLID_NOT`, so it never enters the area lists or touches anything,
//!    and is removed at the end.
//!
//! The map's leafs, nodes and planes for placing points come from the map file through `csrs-bsp` (the spy only
//! chooses points with it; every answer recorded is the engine's). Nothing is compared here.

use core::ffi::c_int;
use std::io::Write as _;
use std::path::Path;

use csrs_abi::types::{Edict, GlobalVars};

use crate::ffi::{globals_ptr, orig};
use crate::pmq;
use crate::vqr::{self, kind, CheckVis, EntLeafs, FatSet, Leafs, Probe, PLANE_OFFSETS};
use crate::wqr::Rng;

const E_SET_SIZE: usize = 5;
const E_CREATE_ENTITY: usize = 21;
const E_REMOVE_ENTITY: usize = 22;
const E_SET_ORIGIN: usize = 28;
const E_CVAR_GET_FLOAT: usize = 57;
const E_INDEX_OF_EDICT: usize = 71;
const E_PENTITY_OF_ENT_INDEX: usize = 72;
const E_SET_FAT_PVS: usize = 124;
const E_SET_FAT_PAS: usize = 125;
const E_CHECK_VISIBILITY: usize = 126;

const MOVETYPE_NONE: c_int = 0;
const MOVETYPE_FOLLOW: c_int = 12;
const FL_CLIENT: c_int = 1 << 3;
const FL_CUSTOMENTITY: c_int = 1 << 29;

struct Asker {
    out: Vec<u8>,
    visbytes: usize,
    sets: u32,
    checks: u32,
    probes: u32,
    results: [u32; 3],
}

unsafe fn index(e: *const Edict) -> i32 {
    if e.is_null() {
        -1
    } else {
        orig::<unsafe extern "C" fn(*const Edict) -> c_int>(E_INDEX_OF_EDICT)(e)
    }
}

unsafe fn edict(i: i32) -> *mut Edict {
    orig::<unsafe extern "C" fn(c_int) -> *mut Edict>(E_PENTITY_OF_ENT_INDEX)(i)
}

unsafe fn ent_leafs(e: *const Edict) -> EntLeafs {
    let v = &(*e).v;
    EntLeafs {
        index: index(e),
        serial: (*e).serialnumber,
        modelindex: v.modelindex,
        movetype: v.movetype,
        flags: v.flags,
        aiment: index(v.aiment),
        owner: index(v.owner),
        absmin: v.absmin,
        absmax: v.absmax,
        leafs: Leafs { headnode: (*e).headnode, num_leafs: (*e).num_leafs, leafnums: (*e).leafnums },
    }
}

impl Asker {
    /// One fat set; returns its ordinal.
    unsafe fn fat(&mut self, phs: bool, org: Option<[f32; 3]>) -> u32 {
        let f: unsafe extern "C" fn(*const f32) -> *mut u8 = orig(if phs { E_SET_FAT_PAS } else { E_SET_FAT_PVS });
        let p = f(org.as_ref().map_or(core::ptr::null(), |o| o.as_ptr()));
        let bytes = if p.is_null() { Vec::new() } else { core::slice::from_raw_parts(p, self.visbytes).to_vec() };
        let ordinal = self.sets;
        pmq::chunk(&mut self.out, kind::FAT_SET, &FatSet { ordinal, phs, org, bytes }.encode());
        self.sets += 1;
        ordinal
    }
    /// `pfnCheckVisibility(e, set)` with the set asked again first (the engine's buffer is shared, so the set the
    /// call sees is the one just written); `set` is an ordinal or -1.
    unsafe fn check(&mut self, e: *mut Edict, set: i32, sets: &[(bool, Option<[f32; 3]>)]) {
        let pset = if set < 0 {
            core::ptr::null_mut()
        } else {
            let (phs, org) = sets[set as usize];
            let f: unsafe extern "C" fn(*const f32) -> *mut u8 = orig(if phs { E_SET_FAT_PAS } else { E_SET_FAT_PVS });
            f(org.as_ref().map_or(core::ptr::null(), |o| o.as_ptr()))
        };
        let r = orig::<unsafe extern "C" fn(*const Edict, *mut u8) -> c_int>(E_CHECK_VISIBILITY)(e, pset);
        let owner = (*e).v.owner;
        let owner_after = (!owner.is_null()).then(|| ent_leafs(owner));
        let rec = CheckVis { ordinal: self.checks, ent: index(e), set, result: r, after: ent_leafs(e), owner_after };
        pmq::chunk(&mut self.out, kind::CHECK_VIS, &rec.encode());
        self.checks += 1;
        if let Some(c) = self.results.get_mut(r as usize) {
            *c += 1;
        }
    }
    unsafe fn link(&mut self, e: *mut Edict, origin: [f32; 3], mins: [f32; 3], maxs: [f32; 3]) {
        // `pfnSetSize` links too: with the origin set first, both links see the same box, so the record of the second
        // one holds everything the slot's leaf state went through.
        (*e).v.origin = origin;
        orig::<unsafe extern "C" fn(*mut Edict, *const f32, *const f32)>(E_SET_SIZE)(e, mins.as_ptr(), maxs.as_ptr());
        orig::<unsafe extern "C" fn(*mut Edict, *const f32)>(E_SET_ORIGIN)(e, origin.as_ptr());
        let rec = Probe { ordinal: self.probes, origin, mins, maxs, ent: ent_leafs(e) };
        pmq::chunk(&mut self.out, kind::PROBE, &rec.encode());
        self.probes += 1;
    }
}

fn map_file(mapname: &str) -> Option<Vec<u8>> {
    let data = std::env::var("CSRS_SPY_DATA").unwrap_or_else(|_| "/data".into());
    ["cstrike", "valve"].iter().find_map(|g| std::fs::read(format!("{data}/{g}/maps/{mapname}.bsp")).ok())
}

fn in_box(r: &mut Rng, lo: [f32; 3], hi: [f32; 3]) -> [f32; 3] {
    [r.range(lo[0], hi[0]), r.range(lo[1], hi[1]), r.range(lo[2], hi[2])]
}

/// A point at `offset` from the plane of `node`, inside the node's box (for an axial plane the coordinate is set
/// exactly, so the offset is exact).
fn plane_point(bsp: &csrs_bsp::Bsp, node: usize, r: &mut Rng, offset: f32) -> [f32; 3] {
    let n = &bsp.nodes[node];
    let pl = &bsp.planes[n.plane.index()];
    let mut p = in_box(r, n.mins, n.maxs);
    if pl.kind < 3 {
        p[pl.kind as usize] = pl.dist + offset;
    } else {
        let d = pl.normal[0] * p[0] + pl.normal[1] * p[1] + pl.normal[2] * p[2] - pl.dist;
        for k in 0..3 {
            p[k] += pl.normal[k] * (offset - d);
        }
    }
    p
}

fn log_size(r: &mut Rng, lo: f32, hi: f32) -> f32 {
    r.range(lo.max(1.0).log2(), hi.log2()).exp2()
}

/// Runs if `CSRS_SPY_VISRANDOM` is set. Writes `vis-random.bin` to `out`.
pub unsafe fn run(out: &Path) -> Option<String> {
    let spec = std::env::var("CSRS_SPY_VISRANDOM").ok()?;
    let mut it = spec.split(',');
    let n: u32 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(2000);
    let seed: u64 = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(1);
    let g = globals_ptr() as *const GlobalVars;
    if g.is_null() {
        return Some("vis-random: no globals, nothing done".into());
    }
    let base = (*g).pStringBase;
    let mapname = if base.is_null() || (*g).mapname == 0 {
        String::new()
    } else {
        core::ffi::CStr::from_ptr(base.offset((*g).mapname as isize)).to_string_lossy().into_owned()
    };
    let Some(bytes) = map_file(&mapname) else {
        return Some(format!("vis-random: map file for {mapname:?} not found under the game data, nothing done"));
    };
    let opt = csrs_bsp::LoadOptions { world: true, hulls: csrs_bsp::PlayerHulls { mins: [[0.0; 3]; 4], maxs: [[0.0; 3]; 4] }, entities: None };
    let bsp = match csrs_bsp::load(&bytes, &opt) {
        Ok(b) => b,
        Err(e) => return Some(format!("vis-random: csrs-bsp could not read {mapname}: {e}")),
    };
    let visleafs = bsp.submodels.first().map_or(0, |m| m.visleafs.max(0) as usize);
    let visbytes = (visleafs + 7) >> 3;
    let novis = orig::<unsafe extern "C" fn(*const core::ffi::c_char) -> f32>(E_CVAR_GET_FLOAT)(c"sv_novis".as_ptr());
    let label = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty() && !v.contains('\n')).unwrap_or_else(|| "unknown".into());
    let mut a = Asker { out: vqr::MAGIC.to_vec(), visbytes, sets: 0, checks: 0, probes: 0, results: [0; 3] };
    let info = format!(
        "format=1\nmap={mapname}\nn={n}\nseed={seed}\nreference={}\ngame_library_sha256={}\nengine_sha256={}\nvisleafs={visleafs}\nvisbytes={visbytes}\nsv_novis={novis}\nmaxclients={}\ntime={}\n",
        label("CSRS_SPY_REFERENCE"),
        label("CSRS_SPY_GAMELIB_SHA256"),
        label("CSRS_SPY_ENGINE_SHA256"),
        (*g).maxClients,
        (*g).time
    );
    pmq::chunk(&mut a.out, kind::STREAM_INFO, info.as_bytes());

    // 1. Every entity in use, as linked.
    let mut ents: Vec<i32> = Vec::new();
    let mut clients: Vec<i32> = Vec::new();
    for i in 0..(*g).maxEntities {
        let e = edict(i);
        if e.is_null() || (*e).free != 0 {
            continue;
        }
        pmq::chunk(&mut a.out, kind::ENT, &ent_leafs(e).encode());
        ents.push(i);
        if (*e).v.flags & FL_CLIENT != 0 {
            clients.push(i);
        }
    }

    // 2. Fat sets. `sets` remembers how to ask each one again.
    let mut r = Rng::new(seed);
    let mut sets: Vec<(bool, Option<[f32; 3]>)> = Vec::new();
    let mut ask = |a: &mut Asker, phs: bool, org: Option<[f32; 3]>| {
        a.fat(phs, org);
        sets.push((phs, org));
    };
    // No null point: the engine's null check only sets `fullvis`, and `Mod_FatPVS` reads the point before it looks at
    // that (`mod_bmodel.c:1207`, `Mod_PointInLeaf`), so `pfnSetFatPVS(NULL)` crashes the engine (found 2026-12-11).
    for leaf in bsp.leafs.iter().filter(|l| l.cluster >= 0) {
        let c = [(leaf.mins[0] + leaf.maxs[0]) * 0.5, (leaf.mins[1] + leaf.maxs[1]) * 0.5, (leaf.mins[2] + leaf.maxs[2]) * 0.5];
        let p = in_box(&mut r, leaf.mins, leaf.maxs);
        for q in [c, p] {
            ask(&mut a, false, Some(q));
            ask(&mut a, true, Some(q));
        }
    }
    let nodes = bsp.nodes.len();
    let (wlo, whi) = bsp.models.first().map_or(([-4096.0; 3], [4096.0; 3]), |m| (m.mins, m.maxs));
    if nodes > 0 {
        for k in 0..n as usize {
            let node = r.below(nodes as u32) as usize;
            let p = plane_point(&bsp, node, &mut r, PLANE_OFFSETS[k % PLANE_OFFSETS.len()]);
            ask(&mut a, k % 2 == 1, Some(p));
        }
    }
    for k in 0..n {
        let p = in_box(&mut r, [wlo[0] - 64.0, wlo[1] - 64.0, wlo[2] - 64.0], [whi[0] + 64.0, whi[1] + 64.0, whi[2] + 64.0]);
        ask(&mut a, k % 2 == 1, Some(p));
    }

    // 3. CheckVisibility for every entity in use, against 16 sets and a null one.
    let mut chosen: Vec<i32> = (0..16).map(|_| r.below(sets.len() as u32) as i32).collect();
    chosen.push(-1);
    for &i in &ents {
        let e = edict(i);
        for &s in &chosen {
            a.check(e, s, &sets);
        }
    }

    // 4. The probe.
    let create: unsafe extern "C" fn() -> *mut Edict = orig(E_CREATE_ENTITY);
    let p = create();
    let mut probe_msg = String::from("no probe (CreateEntity failed)");
    if !p.is_null() {
        (*p).v.modelindex = 1;
        (*p).v.solid = 0;
        (*p).v.skin = 0;
        let axial: Vec<usize> = (0..nodes).filter(|&i| bsp.planes[bsp.nodes[i].plane.index()].kind < 3).collect();
        for k in 0..(n / 4).max(10) {
            (*p).v.movetype = MOVETYPE_NONE;
            (*p).v.aiment = core::ptr::null_mut();
            match k % 5 {
                0 => {
                    let half = [log_size(&mut r, 1.0, 512.0), log_size(&mut r, 1.0, 512.0), log_size(&mut r, 1.0, 512.0)];
                    a.link(p, in_box(&mut r, wlo, whi), [-half[0], -half[1], -half[2]], half);
                }
                1 => {
                    let half = [log_size(&mut r, 256.0, 4096.0), log_size(&mut r, 256.0, 4096.0), log_size(&mut r, 64.0, 2048.0)];
                    a.link(p, in_box(&mut r, wlo, whi), [-half[0], -half[1], -half[2]], half);
                }
                2 if !axial.is_empty() => {
                    // A face exactly on an axial plane: link once, then shift by what the game's abs box added.
                    let node = axial[r.below(axial.len() as u32) as usize];
                    let pl = &bsp.planes[bsp.nodes[node].plane.index()];
                    let ax = pl.kind as usize;
                    let half = [r.range(1.0, 64.0).floor(), r.range(1.0, 64.0).floor(), r.range(1.0, 64.0).floor()];
                    let mut o = plane_point(&bsp, node, &mut r, 0.0).map(|x| x.floor());
                    a.link(p, o, [-half[0], -half[1], -half[2]], half);
                    let low = r.below(2) == 0;
                    let face = if low { (*p).v.absmin[ax] } else { (*p).v.absmax[ax] };
                    o[ax] += pl.dist - face;
                    a.link(p, o, [-half[0], -half[1], -half[2]], half);
                }
                3 if nodes > 0 => {
                    let node = r.below(nodes as u32) as usize;
                    let o = plane_point(&bsp, node, &mut r, PLANE_OFFSETS[(k as usize / 5) % PLANE_OFFSETS.len()]);
                    a.link(p, o, [0.0; 3], [0.0; 3]);
                }
                _ => {
                    let target = edict(ents[r.below(ents.len() as u32) as usize]);
                    (*p).v.movetype = MOVETYPE_FOLLOW;
                    (*p).v.aiment = target;
                    a.link(p, (*target).v.origin, [-1.0; 3], [1.0; 3]);
                }
            }
            if k % 7 == 6 && !clients.is_empty() {
                (*p).v.flags |= FL_CUSTOMENTITY;
                (*p).v.owner = edict(clients[r.below(clients.len() as u32) as usize]);
            }
            for _ in 0..2 {
                let s = r.below(sets.len() as u32) as i32;
                a.check(p, s, &sets);
            }
            (*p).v.flags &= !FL_CUSTOMENTITY;
            (*p).v.owner = core::ptr::null_mut();
        }
        (*p).v.movetype = MOVETYPE_NONE;
        (*p).v.aiment = core::ptr::null_mut();
        orig::<unsafe extern "C" fn(*mut Edict)>(E_REMOVE_ENTITY)(p);
        probe_msg = format!("{} probe links", a.probes);
    }

    let path = out.join("vis-random.bin");
    if let Err(e) = std::fs::File::create(&path).and_then(|mut f| f.write_all(&a.out)) {
        return Some(format!("vis-random: {}: {e}", path.display()));
    }
    Some(format!(
        "vis-random: {} entities, {} fat sets ({visbytes} bytes each), {} CheckVisibility calls (results 0/1/2: {}/{}/{}), {probe_msg}",
        ents.len(),
        a.sets,
        a.checks,
        a.results[0],
        a.results[1],
        a.results[2]
    ))
}
