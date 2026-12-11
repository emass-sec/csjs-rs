// SPDX-License-Identifier: GPL-3.0-or-later
//! The result of a trace, as typed Rust values. One type serves the engine's `trace_t` (`common/com_model.h`,
//! the server side) and `pmtrace_t` (`pm_shared/pm_defs.h`, player movement): the collision code writes the
//! same fields of both (the C casts one to the other, `sv_world.c:894`). The C layouts belong to the callers:
//! the game interface and the parity tools convert.

use crate::math::Vec3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TracePlane {
    pub normal: Vec3,
    pub dist: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trace {
    /// The whole move stayed in solid.
    pub allsolid: bool,
    /// The move started in solid.
    pub startsolid: bool,
    pub inopen: bool,
    pub inwater: bool,
    /// 1.0 when nothing was hit.
    pub fraction: f32,
    /// The final position.
    pub endpos: Vec3,
    /// The surface hit, as the engine leaves it (only meaningful when the fraction is below 1).
    pub plane: TracePlane,
    /// What was hit: an edict number (server traces) or a physent index (movement traces); `None` for the
    /// engine's null pointer.
    pub ent: Option<u32>,
    /// The studio hitbox group (0 unless a hitbox was hit).
    pub hitgroup: i32,
    /// Not a C field: the engine printed "trace backed up past 0.0" (`pm_trace.c:305`) during this trace.
    pub backed_up: bool,
}

impl Trace {
    /// `PM_InitTrace` and `PM_InitPMTrace` (`engine/common/pm_local.h:67-81`): zeroed, `endpos = end`,
    /// `allsolid`, fraction 1.
    pub fn init(end: Vec3) -> Trace {
        Trace { allsolid: true, fraction: 1.0, endpos: end, ..Trace::default() }
    }
}
