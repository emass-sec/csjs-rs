// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 4: the world queries (`csrs_world`) on hostile maps and entities. Every query must return,
//! never panic and never loop: an error is the answer for what the engine would crash or `Host_Error` on.
//! The first byte picks the map: odd, the rest is a whole BSP file; even, the testkit's minimal map with its
//! node and clip-node links, planes and model heads overwritten from the input (which reaches the walkers
//! far more often than random files that the loader rejects). The tail drives entities and queries: entities may
//! carry a studio model built from the input (hitboxes, sequences, and bones the input gives, NaN included); the
//! input also goes through `StudioModel::parse` as a whole file.
#![no_main]
use csrs_bsp::testkit::{Builder, CS_HULLS};
use csrs_bsp::LoadOptions;

use csrs_world::consts::{movetype, solid, Features};
use csrs_world::pm::{PhysEnt, PlayerHulls, PmWorld};
use csrs_world::studio::{BoneMatrix, BoneRequest, Bones, Hitbox, Sequence, Studio, StudioModel, StudioRef};
use csrs_world::{Bodies, Body, Error, Map, ModelRef, SvWorld};

/// Bones from the input, the same for every request; sometimes too few.
struct Given(Vec<BoneMatrix>);
impl Bones for Given {
    fn setup_bones(&self, _: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
        Ok(self.0.clone())
    }
}
use libfuzzer_sys::fuzz_target;

struct Bytes<'a>(&'a [u8]);
impl Bytes<'_> {
    fn u8(&mut self) -> u8 {
        let (&b, rest) = self.0.split_first().unwrap_or((&0, &[]));
        self.0 = rest;
        b
    }
    fn i16(&mut self) -> i16 {
        i16::from_le_bytes([self.u8(), self.u8()])
    }
    fn f32(&mut self) -> f32 {
        // Mostly small, sometimes raw bits (NaN, infinities, denormals).
        match self.u8() % 4 {
            0 => f32::from_le_bytes([self.u8(), self.u8(), self.u8(), self.u8()]),
            _ => f32::from(self.i16()) / 8.0,
        }
    }
    fn v3(&mut self) -> [f32; 3] {
        [self.f32(), self.f32(), self.f32()]
    }
}

fn opts() -> LoadOptions<'static> {
    LoadOptions { world: true, hulls: CS_HULLS, entities: None }
}

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else { return };
    let _ = StudioModel::parse(rest);
    let (bsp, tail) = if mode & 1 == 1 {
        (csrs_bsp::load(rest, &opts()), &[][..])
    } else {
        let mut d = Bytes(rest);
        let mut b = Builder::minimal();
        for n in &mut b.nodes {
            n.children = [d.i16(), d.i16()];
            n.plane = i32::from(d.i16());
        }
        for c in &mut b.clipnodes {
            c.0 = i32::from(d.i16());
            c.1 = [d.i16(), d.i16()];
        }
        for p in &mut b.planes {
            p.0 = d.v3();
            p.1 = d.f32();
            p.2 = i32::from(d.u8() % 8);
        }
        for m in &mut b.models {
            m.headnode = [i32::from(d.i16()), i32::from(d.i16()), i32::from(d.i16()), i32::from(d.i16())];
        }
        if d.u8() & 1 == 1 {
            // A few more clip nodes, so cycles and deep chains are possible.
            for _ in 0..(d.u8() % 16) {
                b.clipnodes.push((i32::from(d.i16()), [d.i16(), d.i16()]));
            }
        }
        (csrs_bsp::load(&b.bytes(), &opts()), d.0)
    };
    let Ok(bsp) = bsp else { return };
    let models = bsp.models.len();
    let mut w = SvWorld::new(Map::new(bsp));
    let mut ents = Bodies::default();
    ents.set(0, Some(Body { solid: solid::BSP, movetype: movetype::PUSH, model: Some(ModelRef::Brush(0)), ..Body::default() }));
    let mut d = Bytes(tail);
    // One studio model and its bones.
    let nbones = usize::from(d.u8() % 5);
    let hitboxes = (0..d.u8() % 24).map(|_| Hitbox { bone: i32::from(d.u8() % 6), group: i32::from(d.u8()), bbmin: d.v3(), bbmax: d.v3() }).collect();
    let sequences = (0..d.u8() % 3).map(|_| Sequence { bbmin: d.v3(), bbmax: d.v3(), blendstart: d.f32(), blendend: d.f32() }).collect();
    let bones = (0..nbones).map(|_| [[d.f32(), d.f32(), d.f32(), d.f32()], [d.f32(), d.f32(), d.f32(), d.f32()], [d.f32(), d.f32(), d.f32(), d.f32()]]).collect();
    w.studio = Studio { models: vec![StudioModel { flags: 0, numbones: nbones, body_variations: 1, hitboxes, sequences }], ..Studio::default() };
    ents.bones = Box::new(Given(bones));
    w.studio.hulls.borrow_mut().cache_enabled = d.u8() & 1 == 0;
    w.clienttrace = d.f32();
    let mut pes = vec![PhysEnt { solid: solid::BSP, model: Some(ModelRef::Brush(0)), ..PhysEnt::default() }];
    for e in 1..=(d.u8() % 6) as u32 {
        let origin = d.v3();
        let (mins, maxs) = (d.v3(), d.v3());
        let k = d.u8();
        let b = Body {
            origin,
            angles: if k & 1 == 1 { d.v3() } else { [0.0; 3] },
            mins,
            maxs,
            absmin: d.v3(),
            absmax: d.v3(),
            size: d.v3(),
            solid: i32::from(d.u8() % 8),
            movetype: if k & 2 == 2 { movetype::PUSH } else { i32::from(d.u8() % 16) },
            skin: -i32::from(d.u8() % 17),
            flags: i32::from(d.i16()) << 3,
            model: match k >> 2 & 3 {
                0 => None,
                1 => Some(ModelRef::Brush(usize::from(d.u8()) % (models + 2))),
                2 => Some(ModelRef::Other),
                _ => Some(ModelRef::Studio(StudioRef { id: u32::from(d.u8() % 2), flags: u32::from(d.u8()) << 8 })),
            },
            frame: d.f32(),
            sequence: i32::from(d.u8() as i8),
            controller: [d.u8(), d.u8(), d.u8(), d.u8()],
            blending: [d.u8(), d.u8()],
            gamestate: i32::from(d.u8() % 2),
            ..Body::default()
        };
        let studio = if let Some(ModelRef::Studio(st)) = b.model { Some(st) } else { None };
        let model = b.model.filter(|m| matches!(m, ModelRef::Brush(_)));
        pes.push(PhysEnt { origin: b.origin, angles: b.angles, mins: b.mins, maxs: b.maxs, solid: b.solid, skin: b.skin, model, studio, frame: b.frame, sequence: b.sequence, controller: b.controller, blending: b.blending, ..PhysEnt::default() });
        ents.set(e, Some(b));
        w.link(e, ents.get(e));
    }
    for _ in 0..8 {
        let (a, b) = (d.v3(), d.v3());
        let k = d.u8();
        let ent = u32::from(k >> 4);
        let pm = PmWorld { map: &w.map, hulls: &PlayerHulls { mins: CS_HULLS.mins, maxs: CS_HULLS.maxs }, ents: &pes, usehull: i32::from(k >> 4 & 3), features: Features::default(), studio: Some(&w.studio), bones: ents.bones.as_ref() };
        let _ = match k % 8 {
            6 => pm.player_trace(a, b, i32::from(k >> 6), -1).map(drop),
            7 => pm.test_player_position(a, b).map(drop),
            0 => w.trace_line(&ents, a, b, i32::from(k >> 3 & 1), None, 0).map(drop),
            1 => w.trace_hull(&ents, a, b, 0, i32::from(k >> 3), None, 0).map(drop),
            2 => w.point_contents(&ents, a).map(drop),
            3 => w.trace_model(&ents, a, b, i32::from(k >> 3 & 3), ent, 0).map(drop),
            4 => w.trace_texture(&ents, ent, a, b).map(drop),
            5 if k & 0x80 != 0 => w.trigger_contains(&ents, ent, a, d.v3(), d.v3()).map(drop),
            _ => w.sv_move(&ents, a, d.v3(), d.v3(), b, 0, None, true, i32::from(k >> 7)).map(drop),
        };
        if d.0.is_empty() {
            break;
        }
    }
    // Visibility (task 5c): fat sets, leafs of boxes from the input, and visibility tests that may cache into them.
    if w.map.bsp.leafs.len() <= 4096 {
        w.build_pas();
    }
    let mut state = csrs_world::vis::Leafs::default();
    let mut last = None;
    for _ in 0..4 {
        let k = d.u8();
        let kind = if k & 1 == 0 { csrs_world::vis::SetKind::Pvs } else { csrs_world::vis::SetKind::Pas };
        if let Ok(s) = w.fat_set(d.v3(), kind, k & 2 != 0) {
            last = Some(s);
        }
        let follow = (k & 4 != 0).then_some(state);
        let _ = w.link_leafs(&mut state, d.v3(), d.v3(), k & 8 == 0, follow.as_ref());
        let _ = w.check_visibility(&mut state, last.as_ref());
        if k & 16 != 0 {
            state.headnode = i32::from(d.u8() as i8);
            state.num_leafs = i32::from(d.u8() as i8);
        }
    }
});
