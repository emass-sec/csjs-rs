// SPDX-License-Identifier: GPL-3.0-or-later
//! A world and its entity table together, for the tests: the queries read the table through
//! [`csrs_world::Entities`], as the engine's queries read its store.
#![allow(dead_code)]

use std::ops::{Deref, DerefMut};

use csrs_world::studio::Bones;
use csrs_world::{Bodies, Body, Error, SvWorld, Trace};

pub struct W {
    pub sv: SvWorld,
    pub ents: Bodies,
}

impl Deref for W {
    type Target = SvWorld;
    fn deref(&self) -> &SvWorld {
        &self.sv
    }
}

impl DerefMut for W {
    fn deref_mut(&mut self) -> &mut SvWorld {
        &mut self.sv
    }
}

impl W {
    pub fn new(sv: SvWorld) -> W {
        W { sv, ents: Bodies::default() }
    }

    /// Sets or frees a body; freeing also unlinks, as the engine's free does.
    pub fn set_body(&mut self, ent: u32, body: Option<Body>) {
        if body.is_none() {
            self.sv.unlink(ent);
        }
        self.ents.set(ent, body);
    }

    pub fn set_bones(&mut self, b: impl Bones + 'static) {
        self.ents.bones = Box::new(b);
    }

    pub fn link(&mut self, ent: u32) {
        let b = self.ents.get(ent).cloned();
        self.sv.link(ent, b.as_ref());
    }

    pub fn trace_line(&self, v1: [f32; 3], v2: [f32; 3], nm: i32, skip: Option<u32>, tf: i32) -> Result<Trace, Error> {
        self.sv.trace_line(&self.ents, v1, v2, nm, skip, tf)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn trace_hull(&self, v1: [f32; 3], v2: [f32; 3], nm: i32, hull: i32, skip: Option<u32>, tf: i32) -> Result<Trace, Error> {
        self.sv.trace_hull(&self.ents, v1, v2, nm, hull, skip, tf)
    }

    pub fn trace_model(&self, v1: [f32; 3], v2: [f32; 3], hull: i32, ent: u32, tf: i32) -> Result<Option<Trace>, Error> {
        self.sv.trace_model(&self.ents, v1, v2, hull, ent, tf)
    }

    pub fn trace_texture(&self, ent: u32, v1: [f32; 3], v2: [f32; 3]) -> Result<Option<csrs_bsp::SurfaceId>, Error> {
        self.sv.trace_texture(&self.ents, ent, v1, v2)
    }

    pub fn point_contents(&self, p: [f32; 3]) -> Result<(i32, i32), Error> {
        self.sv.point_contents(&self.ents, p)
    }

    pub fn clip_move_to_entity(&self, ent: u32, s: [f32; 3], mins: [f32; 3], maxs: [f32; 3], e: [f32; 3], tf: i32) -> Result<Trace, Error> {
        self.sv.clip_move_to_entity(&self.ents, ent, s, mins, maxs, e, tf)
    }
}
