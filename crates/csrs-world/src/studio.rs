// SPDX-License-Identifier: GPL-3.0-or-later
//! Studio models as the collision code sees them. Until the hitbox step of task 4, only what decides whether
//! a hitbox trace is asked: a query that needs hitboxes returns [`crate::Error::Unsupported`].

/// `STUDIO_TRACE_HITBOX` (`engine/studio.h:62`): the model asks for hitbox traces even with a box.
pub const STUDIO_TRACE_HITBOX: u32 = 1 << 9;

/// A studio model in use by an entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StudioRef {
    /// The model's `flags` (`studiohdr_t::flags` as the engine keeps it in `model_t::flags`).
    pub flags: u32,
}

impl StudioRef {
    /// `PM_AllowHitBoxTrace` (`pm_trace.c:24`): the model asks for hitboxes, or the point hull (`usehull` 2)
    /// is in use.
    pub fn allow_hitbox_trace(&self, usehull: i32) -> bool {
        self.flags & STUDIO_TRACE_HITBOX != 0 || usehull == 2
    }
}
