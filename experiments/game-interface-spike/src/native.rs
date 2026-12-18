// SPDX-License-Identifier: GPL-3.0-or-later
//! Configuration 1: a native Rust game. The shared fields are a Rust struct in a `Vec` owned by the engine; the game's
//! private state is its own, keyed by handle, and checked against stale handles.

use std::collections::HashMap;

use crate::engine::Cx;
use crate::{default_abs_box, impl_record, EntityId, EntityStore, Game, Hooks, Record, Vec3};

/// The shared fields, typed. Deliberately not `Clone`: no copy of a record can exist.
#[derive(Debug, Default)]
pub struct Fields {
    pub origin: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub absmin: Vec3,
    pub absmax: Vec3,
    pub nextthink: f32,
}
impl_record!(Fields);

pub struct NativeStore {
    recs: Vec<Fields>,
    cap: usize,
}

impl NativeStore {
    pub fn new(cap: usize) -> Self {
        NativeStore { recs: Vec::with_capacity(cap), cap }
    }
}

impl EntityStore for NativeStore {
    type Rec = Fields;
    fn len(&self) -> usize {
        self.recs.len()
    }
    fn grow(&mut self) -> bool {
        if self.recs.len() >= self.cap {
            return false;
        }
        self.recs.push(Fields::default());
        true
    }
    fn rec(&self, i: u32) -> &Fields {
        &self.recs[i as usize]
    }
    fn rec_mut(&mut self, i: u32) -> &mut Fields {
        &mut self.recs[i as usize]
    }
}

/// The native game's re-entrant hooks: pure functions of the record, no game state.
pub struct NativeHooks;

impl<S: EntityStore> Hooks<S> for NativeHooks {
    fn abs_box(&self, store: &mut S, i: u32) {
        let r = store.rec_mut(i);
        let (mins, maxs) = r.size();
        let (lo, hi) = default_abs_box(r.origin(), mins, maxs);
        r.set_abs_box(lo, hi);
    }
    fn on_free(&self, _store: &mut S, _i: u32) {}
}

/// A mover: each think moves 10 units along x and thinks again in 0.1 s; after `life` thinks it spawns a child and
/// removes itself. Private state lives here, keyed by handle.
#[derive(Default)]
pub struct Movers {
    pub private: HashMap<EntityId, u32>,
    pub life: u32,
    pub stale_seen: u32,
}

impl<S: EntityStore> Game<S, NativeHooks> for Movers {
    fn spawn(&mut self, cx: &mut Cx<'_, S, NativeHooks>, e: EntityId) {
        cx.set_size(e, [-16.0; 3], [16.0; 3]);
        let next = cx.time as f32 + 0.1;
        if let Some(r) = cx.ent_mut(e) {
            r.set_nextthink(next);
        }
        self.private.insert(e, 0);
    }

    fn think(&mut self, cx: &mut Cx<'_, S, NativeHooks>, e: EntityId) {
        let Some(n) = self.private.get_mut(&e) else {
            self.stale_seen += 1;
            return;
        };
        *n += 1;
        let n = *n;
        // Read, release the borrow, then call the engine: holding `o` as a reference here would not compile.
        let Some(o) = cx.ent(e).map(Record::origin) else { return };
        cx.set_origin(e, [o[0] + 10.0, o[1], o[2]]);
        if n >= self.life {
            if let Some(child) = cx.create() {
                cx.set_size(child, [-1.0; 3], [1.0; 3]);
                self.private.insert(child, 0);
            }
            cx.remove(e);
            self.private.remove(&e);
        } else {
            let next = cx.time as f32 + 0.1;
            if let Some(r) = cx.ent_mut(e) {
                r.set_nextthink(next);
            }
        }
    }
}
