// SPDX-License-Identifier: GPL-3.0-or-later
//! A digest of `csrs-world`'s answers on one map, the same code built natively and for wasm32-unknown-unknown.
//! The map is loaded as the world; every inline model is placed as a brush entity, turned by random angles (so the
//! `sinf`/`cosf` and matrix paths run), plus a few studio entities with a synthetic model of three hitboxes on
//! bones a made-up `Bones` turns by the request's angles (half of them clients, half asking for hitbox traces);
//! then a fixed pseudo-random list of queries of every kind
//! (server traces on every hull, point contents, texture traces, movement traces for every `usehull`, position
//! tests, model traces) is asked. The digest is FNV-1a 64 over the `Debug` text of every answer, errors included.
use std::fmt::Write;

use csrs_bsp::{LoadOptions, PlayerHulls};
use csrs_world::vis::{Leafs, SetKind};
use csrs_world::consts::{flags, movetype, solid, Features};
use csrs_world::math::matrix_from_entity;
use csrs_world::pm::{PhysEnt, PlayerHulls as PmHulls, PmWorld};
use csrs_world::studio::{BoneMatrix, BoneRequest, Bones, Hitbox, Sequence, Studio, StudioModel, StudioRef, STUDIO_TRACE_HITBOX};
use csrs_world::{Bodies, Body, Error, Map, ModelRef, SvWorld};

/// Three bones stacked along the entity's turned z axis, each also turned by its blend and controller bytes.
struct Synth;
impl Bones for Synth {
    fn setup_bones(&self, q: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
        Ok((0..3)
            .map(|i| {
                let turn = [q.angles[0] + f32::from(q.blending[0]) * 0.25, q.angles[1] + f32::from(q.controller[i]) + q.frame, q.angles[2] + i as f32 * 10.0];
                let up = [0.0, 0.0, 20.0 * i as f32 - 20.0];
                let p = matrix_from_entity(q.angles, q.origin, 1.0);
                let o = csrs_world::math::matrix_transform(&p, up);
                let m = matrix_from_entity(turn, o, 1.0);
                [m[0], m[1], m[2]]
            })
            .collect())
    }
}

fn synth_model() -> StudioModel {
    let hb = |bone, group, s: f32| Hitbox { bone, group, bbmin: [-s, -s, -10.0], bbmax: [s, s, 10.0] };
    StudioModel {
        flags: 0,
        numbones: 3,
        body_variations: 1,
        hitboxes: vec![hb(0, 6, 6.0), hb(1, 2, 9.0), hb(2, 1, 5.0)],
        sequences: vec![Sequence { bbmin: [-16.0, -16.0, -36.0], bbmax: [16.0, 16.0, 36.0], blendstart: -90.0, blendend: 90.0 }],
    }
}

const HULLS: PlayerHulls = PlayerHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 32.0], [0.0; 3], [32.0, 32.0, 32.0]],
};
pub const QUERIES: u32 = 20_000;
/// Fat sets at random points, and random boxes linked and tested (S4 task 5c).
const VIS_QUERIES: u32 = 2_000;

/// FNV-1a state, text length, error answers, answers with a hitgroup (a studio hitbox hit), and where the
/// `Debug` writer is in `hitgroup`, `": "`, value (written in separate pieces).
struct Fnv(u64, u64, u64, u64, u8);
impl Write for Fnv {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        // `Debug` writes a variant's name in one piece: this counts the error answers.
        if s == "Err" {
            self.2 += 1;
        }
        self.4 = match (self.4, s) {
            (_, "hitgroup") => 1,
            (1, ": ") => 2,
            (2, v) => {
                self.3 += u64::from(v != "0");
                0
            }
            _ => 0,
        };
        for &b in s.as_bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
        self.1 += s.len() as u64;
        Ok(())
    }
}

/// SplitMix64, as in `csrs-spy`'s `wqr::Rng`.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    fn point(&mut self, lo: [f32; 3], hi: [f32; 3]) -> [f32; 3] {
        [self.range(lo[0], hi[0]), self.range(lo[1], hi[1]), self.range(lo[2], hi[2])]
    }
    fn below(&mut self, n: u32) -> u32 {
        (((self.next() >> 32) * u64::from(n)) >> 32) as u32
    }
}

/// (digest, length of the text hashed, error answers, answers with a hitgroup)
pub fn digest(file: &[u8]) -> (u64, u64, u64, u64) {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325, 0, 0, 0, 0);
    let bsp = match csrs_bsp::load(file, &LoadOptions { world: true, hulls: HULLS, entities: None }) {
        Ok(b) => b,
        Err(e) => {
            let _ = write!(h, "error {e:?}");
            return (h.0, h.1, h.2, h.3);
        }
    };
    let (lo, hi) = (bsp.models[0].mins, bsp.models[0].maxs);
    let nmodels = bsp.models.len();
    let mut w = SvWorld::new(Map::new(bsp));
    let mut ents = Bodies::default();
    w.clienttrace = 1.0;
    w.studio = Studio { models: vec![synth_model()], ..Studio::default() };
    ents.bones = Box::new(Synth);
    let mut r = Rng(1);
    ents.set(0, Some(Body { solid: solid::BSP, movetype: movetype::PUSH, model: Some(ModelRef::Brush(0)), ..Body::default() }));
    let mut pes = vec![PhysEnt { solid: solid::BSP, model: Some(ModelRef::Brush(0)), ..PhysEnt::default() }];
    let mut ent = 1u32;
    for m in 1..nmodels {
        let (mmin, mmax) = (w.map.bsp.models[m].mins, w.map.bsp.models[m].maxs);
        let origin = r.point([-64.0; 3], [64.0; 3]);
        let angles = if r.below(2) == 0 { [0.0; 3] } else { [r.range(-180.0, 180.0), r.range(-180.0, 180.0), r.range(-180.0, 180.0)] };
        // A box that holds the model whatever its angles (radius of the bounds).
        let rad = (0..3).map(|i| mmin[i].abs().max(mmax[i].abs())).fold(0.0f32, f32::max) * 1.8 + 1.0;
        let b = Body {
            origin,
            angles,
            mins: mmin,
            maxs: mmax,
            absmin: [origin[0] - rad, origin[1] - rad, origin[2] - rad],
            absmax: [origin[0] + rad, origin[1] + rad, origin[2] + rad],
            size: [mmax[0] - mmin[0], mmax[1] - mmin[1], mmax[2] - mmin[2]],
            solid: solid::BSP,
            movetype: movetype::PUSH,
            model: Some(ModelRef::Brush(m)),
            ..Body::default()
        };
        pes.push(PhysEnt { origin, angles, mins: mmin, maxs: mmax, solid: solid::BSP, model: Some(ModelRef::Brush(m)), ..PhysEnt::default() });
        ents.set(ent, Some(b));
        w.link(ent, ents.get(ent));
        ent += 1;
    }
    for k in 0..8u32 {
        let origin = r.point(lo, hi);
        let st = StudioRef { id: 0, flags: if k & 1 == 0 { STUDIO_TRACE_HITBOX } else { 0 } };
        let (angles, frame) = ([r.range(-30.0, 30.0), r.range(-180.0, 180.0), 0.0], r.range(0.0, 255.0));
        let b = Body {
            origin,
            angles,
            mins: [-16.0, -16.0, -36.0],
            maxs: [16.0, 16.0, 36.0],
            absmin: [origin[0] - 17.0, origin[1] - 17.0, origin[2] - 37.0],
            absmax: [origin[0] + 17.0, origin[1] + 17.0, origin[2] + 37.0],
            size: [32.0, 32.0, 72.0],
            solid: solid::SLIDEBOX,
            flags: if k & 2 == 0 { flags::CLIENT } else { 0 },
            model: Some(ModelRef::Studio(st)),
            frame,
            controller: [r.below(256) as u8, 0x7F, 3, 0],
            blending: [r.below(256) as u8, 0],
            gamestate: (k >> 2) as i32 & 1,
            ..Body::default()
        };
        pes.push(PhysEnt { origin, angles, mins: b.mins, maxs: b.maxs, solid: solid::SLIDEBOX, studio: Some(st), frame, controller: b.controller, blending: b.blending, ..PhysEnt::default() });
        ents.set(ent, Some(b));
        w.link(ent, ents.get(ent));
        ent += 1;
    }
    let hulls = PmHulls { mins: HULLS.mins, maxs: HULLS.maxs };
    for i in 0..QUERIES {
        let a = r.point(lo, hi);
        let b = if r.below(8) == 0 { a } else { r.point(lo, hi) };
        let k = r.below(9);
        let _ = write!(h, "{i} {k} ");
        let _ = match k {
            0 => write!(h, "{:?}", w.trace_line(&ents, a, b, r.below(2) as i32, None, 0)),
            1 => write!(h, "{:?}", w.trace_hull(&ents, a, b, r.below(2) as i32, r.below(4) as i32, None, 0)),
            2 => write!(h, "{:?}", w.point_contents(&ents, a)),
            3 => write!(h, "{:?}", w.trace_model(&ents, a, b, r.below(4) as i32, r.below(ent), 0)),
            4 => write!(h, "{:?}", w.trace_texture(&ents, r.below(ent.min(nmodels as u32)), a, b)),
            _ => {
                let pm = PmWorld { map: &w.map, hulls: &hulls, ents: &pes, usehull: [0, 1, 2, 3][r.below(4) as usize], features: Features::default(), studio: Some(&w.studio), bones: ents.bones.as_ref() };
                match k {
                    5 | 6 => write!(h, "{:?}", pm.player_trace(a, b, 0, -1)),
                    7 => write!(h, "{:?}", pm.test_player_position(a, a)),
                    _ => write!(h, "{:?}", pm.trace_model(r.below(pes.len() as u32) as usize, a, b)),
                }
            }
        };
    }
    // Visibility (S4 task 5c): the PAS built, fat sets at every cluster's leaf centre and at random points, random
    // boxes linked for their leafs (some past 48 leafs, so through the headnode), and visibility tests against sets.
    w.build_pas();
    let centres: Vec<[f32; 3]> = w.map.bsp.leafs.iter().filter(|l| l.cluster >= 0).map(|l| [(l.mins[0] + l.maxs[0]) * 0.5, (l.mins[1] + l.maxs[1]) * 0.5, (l.mins[2] + l.maxs[2]) * 0.5]).collect();
    let mut sets = Vec::new();
    for (i, &c) in centres.iter().enumerate() {
        let kind = if i % 2 == 0 { SetKind::Pvs } else { SetKind::Pas };
        let s = w.fat_set(c, kind, false);
        let _ = write!(h, "v{i} {s:?}");
        if let Ok(s) = s {
            if i % 16 == 0 {
                sets.push(s);
            }
        }
    }
    for i in 0..VIS_QUERIES {
        let p = r.point(lo, hi);
        let kind = if i % 2 == 0 { SetKind::Pvs } else { SetKind::Pas };
        let _ = write!(h, "f{i} {:?}", w.fat_set(p, kind, false));
    }
    let mut state = Leafs::default();
    for i in 0..VIS_QUERIES {
        let c = r.point(lo, hi);
        let half = if i % 4 == 0 { r.range(256.0, 4096.0) } else { r.range(0.0, 256.0) };
        let (amin, amax) = ([c[0] - half, c[1] - half, c[2] - half], [c[0] + half, c[1] + half, c[2] + half]);
        let _ = write!(h, "l{i} {:?} {state:?}", w.link_leafs(&mut state, amin, amax, true, None));
        if !sets.is_empty() {
            let s = &sets[r.below(sets.len() as u32) as usize];
            let _ = write!(h, "c{i} {:?} {state:?}", w.check_visibility(&mut state, Some(s)));
        }
    }
    (h.0, h.1, h.2, h.3)
}

/// For the wasm host: room for the file.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// For the wasm host: the digest of the `len` bytes at `ptr` (written by the host after `alloc`).
///
/// # Safety
/// `ptr` must come from `alloc(len)` and hold `len` initialised bytes.
#[no_mangle]
pub unsafe extern "C" fn digest_at(ptr: *const u8, len: usize) -> u64 {
    digest(std::slice::from_raw_parts(ptr, len)).0
}
