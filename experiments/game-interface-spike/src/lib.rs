// SPDX-License-Identifier: GPL-3.0-or-later
//! Throwaway spike for S4 task 5a (`docs/game-interface.md`, section 9). **Not the interface**: names and shapes here
//! exist to answer one question and will not be copied into `csrs-game`.
//!
//! Question (BUILD-PLAN.md S4, riskiest assumption added by D21): can **one engine core** serve
//! 1. a native Rust game that keeps typed Rust state, and
//! 2. a C-style game that writes entity fields straight into its own memory and re-enters the engine from inside its
//!    callbacks (ReGameDLL),
//!
//! with **one authoritative copy** of every entity's fields, **no per-frame copying**, stale handles detected, and the
//! measured re-entry (`SetOrigin > SetAbsBox`, `RemoveEntity > OnFreeEntPrivateData`) working without a Rust `&mut`
//! aliasing memory that C writes?
//!
//! Answer sketched here: the engine core is generic over an [`EntityStore`]: where the shared fields live. The native
//! store is a `Vec` of a Rust struct; the C store is raw memory in the C layout that the "C game" holds pointers into.
//! Records implement neither `Clone` nor `Copy`, so the type system shows that no second copy of a record exists.
//! Re-entrant engine-to-game calls go through [`Hooks`], a separate object the engine reaches while the game is
//! mutably borrowed; the borrow checker refuses any engine code that would hold a record reference across such a call.

pub mod cabi;
pub mod engine;
pub mod native;

pub type Vec3 = [f32; 3];

/// A stable entity reference: the slot (which the network protocol also uses as the entity number) and the slot's
/// serial number, bumped when the slot is freed. A handle whose serial differs from the slot's is stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntityId {
    pub index: u32,
    pub serial: u32,
}

/// The shared entity fields the engine reads and writes (a few of `entvars_t`'s), as accessors, so that a record can be
/// a Rust struct or a C-layout struct. No `Clone` bound: records are never copied.
pub trait Record {
    fn origin(&self) -> Vec3;
    fn set_origin(&mut self, v: Vec3);
    fn size(&self) -> (Vec3, Vec3);
    fn set_size(&mut self, mins: Vec3, maxs: Vec3);
    fn abs_box(&self) -> (Vec3, Vec3);
    fn set_abs_box(&mut self, lo: Vec3, hi: Vec3);
    fn nextthink(&self) -> f32;
    fn set_nextthink(&mut self, t: f32);
    /// `SV_InitEdict`: every field back to its initial value.
    fn clear(&mut self);
}

/// Where the authoritative shared fields live. One record per slot; slot bookkeeping (free, serial, links) is the
/// engine's own and is not here.
pub trait EntityStore {
    type Rec: Record;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Adds one cleared record at the end; refuses past the capacity (the engine's `max_edicts`).
    fn grow(&mut self) -> bool;
    fn rec(&self, i: u32) -> &Self::Rec;
    fn rec_mut(&mut self, i: u32) -> &mut Self::Rec;
}

/// Engine-to-game calls that may happen **while a game callback is running** (re-entry). They get the store and an
/// index, never the game's `&mut self`.
pub trait Hooks<S: EntityStore> {
    /// `SetAbsBox`, called by every relink.
    fn abs_box(&self, store: &mut S, i: u32);
    /// `OnFreeEntPrivateData`, called when a slot is freed.
    fn on_free(&self, store: &mut S, i: u32);
}

/// Engine-to-game calls made from the engine's top level (never nested in another game callback in the measured logs,
/// except where the game itself asked the engine to do something).
pub trait Game<S: EntityStore, H: Hooks<S>> {
    fn spawn(&mut self, cx: &mut engine::Cx<'_, S, H>, e: EntityId);
    fn think(&mut self, cx: &mut engine::Cx<'_, S, H>, e: EntityId);
}

/// The record shared by both stores' tests: defines the fields with the same names on a Rust struct and a C struct.
macro_rules! impl_record {
    ($t:ty) => {
        impl $crate::Record for $t {
            fn origin(&self) -> $crate::Vec3 {
                self.origin
            }
            fn set_origin(&mut self, v: $crate::Vec3) {
                self.origin = v;
            }
            fn size(&self) -> ($crate::Vec3, $crate::Vec3) {
                (self.mins, self.maxs)
            }
            fn set_size(&mut self, mins: $crate::Vec3, maxs: $crate::Vec3) {
                self.mins = mins;
                self.maxs = maxs;
            }
            fn abs_box(&self) -> ($crate::Vec3, $crate::Vec3) {
                (self.absmin, self.absmax)
            }
            fn set_abs_box(&mut self, lo: $crate::Vec3, hi: $crate::Vec3) {
                self.absmin = lo;
                self.absmax = hi;
            }
            fn nextthink(&self) -> f32 {
                self.nextthink
            }
            fn set_nextthink(&mut self, t: f32) {
                self.nextthink = t;
            }
            fn clear(&mut self) {
                *self = <$t>::default();
            }
        }
    };
}
pub(crate) use impl_record;

/// The default abs box rule of the HLSDK (`SetObjectCollisionBox` without rotation): the box widened by one unit.
pub fn default_abs_box(origin: Vec3, mins: Vec3, maxs: Vec3) -> (Vec3, Vec3) {
    let mut lo = [0.0; 3];
    let mut hi = [0.0; 3];
    for k in 0..3 {
        lo[k] = origin[k] + mins[k] - 1.0;
        hi[k] = origin[k] + maxs[k] + 1.0;
    }
    (lo, hi)
}
