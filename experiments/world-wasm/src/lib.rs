// SPDX-License-Identifier: GPL-3.0-or-later
//! A digest of `csrs-world`'s answers on one map, the same code built natively and for wasm32-unknown-unknown.
//! The map is loaded as the world; every inline model is placed as a brush entity, turned by random angles (so the
//! `sinf`/`cosf` and matrix paths run), plus a few boxes; then a fixed pseudo-random list of queries of every kind
//! (server traces on every hull, point contents, texture traces, movement traces for every `usehull`, position
//! tests, model traces) is asked. The digest is FNV-1a 64 over the `Debug` text of every answer, errors included.
use std::fmt::Write;

use csrs_bsp::{LoadOptions, PlayerHulls};
use csrs_world::consts::{movetype, solid, Features};
use csrs_world::pm::{PhysEnt, PlayerHulls as PmHulls, PmWorld};
use csrs_world::{Body, Map, ModelRef, SvWorld};

const HULLS: PlayerHulls = PlayerHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 32.0], [0.0; 3], [32.0, 32.0, 32.0]],
};
pub const QUERIES: u32 = 20_000;

struct Fnv(u64, u64, u64);
impl Write for Fnv {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        // `Debug` writes a variant's name in one piece: this counts the error answers.
        if s == "Err" {
            self.2 += 1;
        }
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

/// (digest, length of the text hashed, error answers)
pub fn digest(file: &[u8]) -> (u64, u64, u64) {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325, 0, 0);
    let bsp = match csrs_bsp::load(file, &LoadOptions { world: true, hulls: HULLS, entities: None }) {
        Ok(b) => b,
        Err(e) => {
            let _ = write!(h, "error {e:?}");
            return (h.0, h.1, h.2);
        }
    };
    let (lo, hi) = (bsp.models[0].mins, bsp.models[0].maxs);
    let nmodels = bsp.models.len();
    let mut w = SvWorld::new(Map::new(bsp));
    let mut r = Rng(1);
    w.set_body(0, Some(Body { solid: solid::BSP, movetype: movetype::PUSH, model: Some(ModelRef::Brush(0)), ..Body::default() }));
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
        w.set_body(ent, Some(b));
        w.link(ent);
        ent += 1;
    }
    for _ in 0..8 {
        let origin = r.point(lo, hi);
        let b = Body {
            origin,
            mins: [-16.0, -16.0, -36.0],
            maxs: [16.0, 16.0, 36.0],
            absmin: [origin[0] - 17.0, origin[1] - 17.0, origin[2] - 37.0],
            absmax: [origin[0] + 17.0, origin[1] + 17.0, origin[2] + 37.0],
            size: [32.0, 32.0, 72.0],
            solid: solid::SLIDEBOX,
            ..Body::default()
        };
        pes.push(PhysEnt { origin, mins: b.mins, maxs: b.maxs, solid: solid::SLIDEBOX, ..PhysEnt::default() });
        w.set_body(ent, Some(b));
        w.link(ent);
        ent += 1;
    }
    let hulls = PmHulls { mins: HULLS.mins, maxs: HULLS.maxs };
    for i in 0..QUERIES {
        let a = r.point(lo, hi);
        let b = if r.below(8) == 0 { a } else { r.point(lo, hi) };
        let k = r.below(9);
        let _ = write!(h, "{i} {k} ");
        let _ = match k {
            0 => write!(h, "{:?}", w.trace_line(a, b, r.below(2) as i32, None, 0)),
            1 => write!(h, "{:?}", w.trace_hull(a, b, r.below(2) as i32, r.below(4) as i32, None, 0)),
            2 => write!(h, "{:?}", w.point_contents(a)),
            3 => write!(h, "{:?}", w.trace_model(a, b, r.below(4) as i32, r.below(ent), 0)),
            4 => write!(h, "{:?}", w.trace_texture(r.below(ent.min(nmodels as u32)), a, b)),
            _ => {
                let pm = PmWorld { map: &w.map, hulls: &hulls, ents: &pes, usehull: [0, 1, 3][r.below(3) as usize], features: Features::default() };
                match k {
                    5 | 6 => write!(h, "{:?}", pm.player_trace(a, b, 0, -1)),
                    7 => write!(h, "{:?}", pm.test_player_position(a, a)),
                    _ => write!(h, "{:?}", pm.trace_model(r.below(pes.len() as u32) as usize, a, b)),
                }
            }
        };
    }
    (h.0, h.1, h.2)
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
