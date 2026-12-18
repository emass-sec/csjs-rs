// SPDX-License-Identifier: GPL-3.0-or-later
//! The world queries' read view of the store (`csrs_world::Entities`): a [`Body`] is built from the record **at
//! the moment of the query**, never kept (rule O2). The bone source reads the record's published bone inputs
//! through the same view, when the trace asks (hook data, G3).

use csrs_game::{EntityStore, Record};
use csrs_world::studio::Bones;
use csrs_world::{Body, Entities};

use crate::Engine;

/// The fields of a live slot as collision reads them; `None` for a free or missing slot (`SV_IsValidEdict`).
pub(crate) fn body_of<S: EntityStore>(e: &Engine<S>, i: usize) -> Option<Body> {
    if !e.in_use(i) {
        return None;
    }
    let r = e.rec(i);
    Some(Body {
        origin: r.origin(),
        angles: r.angles(),
        mins: r.mins(),
        maxs: r.maxs(),
        absmin: r.absmin(),
        absmax: r.absmax(),
        size: r.size(),
        solid: r.solid().0,
        movetype: r.movetype().0,
        skin: r.skin(),
        flags: r.flags().0,
        rendermode: r.rendermode(),
        groupinfo: r.groupinfo(),
        // A native owner handle that no longer resolves is no owner (G4); a C store presents the slot's current
        // serial, so its pointers always resolve, as in C.
        owner: r.owner().and_then(|o| e.resolve(o)).map(|o| o as u32),
        model: e.model_of(i),
        frame: r.frame(),
        sequence: r.sequence(),
        controller: r.controller(),
        blending: r.blending(),
        gamestate: r.gamestate(),
    })
}

/// The engine's store as `csrs-world` sees it, for one query.
pub struct StoreView<'a, S: EntityStore> {
    pub(crate) engine: &'a Engine<S>,
}

impl<S: EntityStore> Entities for StoreView<'_, S> {
    fn body(&self, ent: u32) -> Option<Body> {
        body_of(self.engine, ent as usize)
    }
    fn bones(&self) -> &dyn Bones {
        self.engine.bones.as_ref()
    }
}
