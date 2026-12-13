// SPDX-License-Identifier: GPL-3.0-or-later
//! A per-tick hash of everything the simulation's future depends on, for comparing runs across targets (x86_64,
//! i686, wasm32) and across store representations: the clocks, the generator, the slot table (free flags,
//! serials, free times), every field of every live record, the area tree's links, and the precache tables.
//! FNV-1a over little-endian bytes; floats by their bits, so `-0.0` and `0.0` differ, as they would in C.

use csrs_game::{EntityStore, FieldValue, FieldVisitor};

use crate::Engine;

#[derive(Clone, Debug)]
pub struct Fnv(pub u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    pub fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= u64::from(x);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    pub fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    pub fn i32(&mut self, v: i32) {
        self.bytes(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
    pub fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    pub fn vec3(&mut self, v: [f32; 3]) {
        v.iter().for_each(|&x| self.f32(x));
    }
    pub fn str(&mut self, s: &str) {
        self.text(s.as_bytes());
    }
    /// A length-prefixed byte string (the same hash as [`Fnv::str`] for UTF-8 text).
    pub fn text(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.bytes(b);
    }
}

impl FieldVisitor for Fnv {
    fn field(&mut self, _name: &'static str, v: FieldValue) {
        match v {
            FieldValue::I32(x) => self.i32(x),
            FieldValue::F32(x) => self.f32(x),
            FieldValue::Vec3(x) => self.vec3(x),
            FieldValue::Bytes4(x) => self.bytes(&x),
            FieldValue::Bytes2(x) => self.bytes(&x),
            FieldValue::I4(x) => x.iter().for_each(|&y| self.i32(y)),
            FieldValue::F4(x) => x.iter().for_each(|&y| self.f32(y)),
            FieldValue::V4(x) => x.iter().for_each(|&y| self.vec3(y)),
            FieldValue::Entity(e) => match e {
                None => self.u32(u32::MAX),
                Some(e) => {
                    self.u32(u32::from(e.index()));
                    self.u32(e.serial());
                }
            },
            // The handle's bits: only for hashing within one store. The state hash resolves it ([`Texts`]).
            FieldValue::Str(id) => self.u32(id.to_bits()),
            FieldValue::AbsBox(r) => match r {
                csrs_game::AbsBoxRule::Standard => self.u32(0),
                csrs_game::AbsBoxRule::Offsets { mins, maxs } => {
                    self.u32(1);
                    self.vec3(mins);
                    self.vec3(maxs);
                }
            },
        }
    }
}

/// String fields are opaque handles (D24); the state hash takes the text of every one, so two stores that represent
/// strings differently compare (found by the dual-store test of task 6b-R, review M5: `netname` was hashed by
/// handle).
struct Texts<'a, S: EntityStore>(&'a mut Fnv, &'a S);

impl<S: EntityStore> FieldVisitor for Texts<'_, S> {
    fn field(&mut self, name: &'static str, v: FieldValue) {
        match v {
            FieldValue::Str(id) => self.0.text(&self.1.string_bytes(id)),
            v => self.0.field(name, v),
        }
    }
}

impl<S: EntityStore> Engine<S> {
    /// The state hash (see the module docs). Strings are hashed by content, not by pool index, so two stores
    /// that intern differently still compare.
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::default();
        h.f64(self.time);
        h.f64(self.frametime);
        h.f64(self.time_residual);
        h.u32(u32::from(self.simulating));
        h.f64(self.globals_time);
        h.f64(self.globals_frametime);
        h.f32(self.force_retouch);
        h.i32(self.last_onground);
        let (idum, iy, iv) = self.rng.state();
        h.i32(idum);
        h.i32(iy);
        iv.iter().for_each(|&x| h.i32(x));
        h.u64(self.num_entities as u64);
        for (i, s) in self.slots().iter().enumerate() {
            h.u32(u32::from(s.free));
            h.u32(s.serial);
            h.f32(s.freetime);
            h.i32(s.leafs.headnode);
            h.i32(s.leafs.num_leafs);
            s.leafs.leafnums.iter().for_each(|&l| h.i32(i32::from(l)));
            if !s.free {
                let r = self.rec(i);
                csrs_game::record::visit_fields(r, &mut Texts(&mut h, &self.store));
                match self.world.as_ref().and_then(|w| w.area.link_of(i as u32)) {
                    Some((node, list)) => {
                        h.u64(node as u64);
                        h.u32(list as u32);
                    }
                    None => h.u32(u32::MAX),
                }
            }
        }
        if let Some(w) = self.world.as_ref() {
            for n in &w.area.nodes {
                for l in &n.lists {
                    h.u32(l.len() as u32);
                    l.iter().for_each(|&e| h.u32(e));
                }
            }
        }
        self.models.iter().for_each(|m| h.str(m));
        self.sounds.iter().for_each(|m| h.str(m));
        h.u64(self.sound_out.len() as u64);
        h.0
    }
}
