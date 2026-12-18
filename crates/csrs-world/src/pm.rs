// SPDX-License-Identifier: GPL-3.0-or-later
//! The world queries of player movement (`engine/common/pm_trace.c`, `pm_surface.c`): what the engine answers
//! through the `playermove_t` callbacks. The entity list is the call's `physents`, in order; the world is
//! physent 0. Entities are typed values ([`PhysEnt`]), never C structs: the C ABI adapter and the parity tools
//! convert.

use csrs_bsp::SurfaceId;

use crate::consts::{contents, model_flags_has_origin, pm_flags, rank_for_contents, solid, Features, RENDER_NORMAL};
use crate::hull::{BoxHull, Hull};
use crate::map::{Map, ModelRef};
use crate::math::{add, dot, is_null, lerp, matrix_from_entity, matrix_itransform, matrix_transform_positive_plane, sub, transform_aabb, Matrix4, Vec3};
use crate::studio::StudioRef;
use crate::trace::Trace;
use crate::Error;

/// A physent as the collision code reads it (`physent_t`, `pm_shared/pm_info.h`): only the fields that change
/// an answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhysEnt {
    pub origin: Vec3,
    pub angles: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub solid: i32,
    /// Contents for a non-solid brush entity (water and the like).
    pub skin: i32,
    pub rendermode: i32,
    /// `pe->model`: set for brush entities (and the world), and for any non-solid or `SOLID_BSP` entity's
    /// model (`SV_CopyEdictToPhysEnt`, `sv_pmove.c:74-101`).
    pub model: Option<ModelRef>,
    /// `pe->studiomodel`: set for entities with a studio model (players).
    pub studio: Option<StudioRef>,
    /// What a hitbox trace passes to the game's bone setup.
    pub frame: f32,
    pub sequence: i32,
    pub controller: [u8; 4],
    pub blending: [u8; 2],
}

/// The player hull sizes by `usehull` (`host.player_mins`/`player_maxs`): the game's `GetHullBounds`, or the
/// engine defaults where it declined.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerHulls {
    pub mins: [Vec3; 4],
    pub maxs: [Vec3; 4],
}

/// What one movement query needs besides its arguments: the map, the hull sizes, the call's entity list and
/// the implicit `pmove->usehull`.
#[derive(Clone, Copy)]
pub struct PmWorld<'a> {
    pub map: &'a Map,
    pub hulls: &'a PlayerHulls,
    pub ents: &'a [PhysEnt],
    pub usehull: i32,
    pub features: Features,
    /// The studio models, the engine's studio state and the game's bones; `None`: hitbox traces are refused.
    pub studio: Option<&'a crate::studio::Studio>,
    /// The game's bone setup for hitbox traces (the movement code passes no entity: `edict` is `None`).
    pub bones: &'a dyn crate::studio::Bones,
}

impl core::fmt::Debug for PmWorld<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PmWorld").field("ents", &self.ents.len()).field("usehull", &self.usehull).finish_non_exhaustive()
    }
}

/// A hull chosen for a physent: a brush model's (with its `clip_mins`), a box (`pm_boxhull`) or hitboxes (the
/// studio hulls); the last two never have `clip_mins` set: zero.
enum Chosen<'a> {
    Bsp(Hull<'a>, Vec3),
    Box(BoxHull),
    Studio(crate::studio::StudioHullSet),
}

impl Chosen<'_> {
    fn clip_mins(&self) -> Vec3 {
        match self {
            Chosen::Bsp(_, m) => *m,
            Chosen::Box(_) | Chosen::Studio(_) => [0.0; 3],
        }
    }

    /// The trace in the hull's frame (`PM_PlayerTraceExt`, `pm_trace.c:449-491`).
    fn trace(&self, start_l: Vec3, end_l: Vec3, end: Vec3) -> Result<Trace, Error> {
        let mut tb = Trace::init(end);
        match self {
            Chosen::Bsp(h, _) => h.trace(start_l, end_l, &mut tb)?,
            Chosen::Box(b) => b.hull().trace(start_l, end_l, &mut tb)?,
            Chosen::Studio(set) => return set.trace(start_l, end_l, end, true),
        }
        Ok(tb)
    }

    /// Whether any of the hulls holds the point in solid (`PM_TestPlayerPosition`, `pm_trace.c:631-646`).
    fn solid_at(&self, p: Vec3) -> Result<bool, Error> {
        let one = |h: Hull<'_>| h.point_contents(h.firstclipnode, p).map(|c| c == contents::SOLID);
        match self {
            Chosen::Bsp(h, _) => one(*h),
            Chosen::Box(b) => one(b.hull()),
            Chosen::Studio(set) => {
                for j in 0..set.numhitboxes {
                    if one(set.hull(j))? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }
}

impl<'a> PmWorld<'a> {
    fn uh(&self) -> Result<usize, Error> {
        usize::try_from(self.usehull).ok().filter(|&u| u < 4).ok_or(Error::Malformed("usehull out of range"))
    }

    fn ent(&self, i: usize) -> Result<&'a PhysEnt, Error> {
        self.ents.get(i).ok_or(Error::Malformed("physent out of range"))
    }

    /// `PM_HullForBsp` (`pm_trace.c:142-171`): the clipping hull for the current `usehull` (0 -> hull 1,
    /// 1 -> hull 3, 2 -> hull 0, 3 -> hull 2), and the offset that centres the player's box on it.
    pub fn hull_for_bsp(&self, pe: &PhysEnt) -> Result<(Hull<'a>, Vec3, Vec3), Error> {
        let model = pe.model.ok_or(Error::Malformed("PM_HullForBsp on a physent without a model"))?;
        let uh = self.uh()?;
        let num = match self.usehull {
            1 => 3,
            2 => 0,
            3 => 2,
            _ => 1,
        };
        let (hull, clip_mins) = self.map.hull_of(model, num)?;
        let offset = add(sub(clip_mins, self.hulls.mins[uh]), pe.origin);
        Ok((hull, clip_mins, offset))
    }

    /// `PM_PlayerTrace` (`PM_PlayerTraceExt`, `pm_trace.c:319-526`) over the call's physents, without a filter.
    pub fn player_trace(&self, start: Vec3, end: Vec3, flags: i32, ignore_pe: i32) -> Result<Trace, Error> {
        self.player_trace_ext(start, end, flags, self.ents.len(), ignore_pe)
    }

    /// `PM_PlayerTraceExt` with the first `numents` physents.
    pub fn player_trace_ext(&self, start: Vec3, end: Vec3, flags: i32, numents: usize, ignore_pe: i32) -> Result<Trace, Error> {
        let uh = self.uh()?;
        let mut total = Trace { fraction: 1.0, endpos: end, ..Trace::default() };
        for i in 0..numents.min(self.ents.len()) {
            let pe = &self.ents[i];
            if i != 0 && flags & pm_flags::WORLD_ONLY != 0 {
                break;
            }
            if ignore_pe != -1 && i as i32 == ignore_pe {
                continue;
            }
            if pe.model.is_some() && pe.solid == solid::NOT && pe.skin != contents::NONE {
                continue;
            }
            if flags & pm_flags::GLASS_IGNORE != 0 && pe.rendermode != RENDER_NORMAL {
                continue;
            }
            if flags & pm_flags::CUSTOM_IGNORE != 0 && pe.solid == solid::CUSTOM {
                continue;
            }
            let (chosen, mut offset) = if pe.solid == solid::CUSTOM {
                return Err(Error::Unsupported("SOLID_CUSTOM physent (game physics callback)"));
            } else if pe.model.is_some() {
                let (h, clip_mins, off) = self.hull_for_bsp(pe)?;
                (Chosen::Bsp(h, clip_mins), off)
            } else if let Some(st) = &pe.studio {
                if flags & pm_flags::STUDIO_IGNORE != 0 {
                    continue;
                }
                if st.allow_hitbox_trace(self.usehull) && flags & pm_flags::STUDIO_BOX == 0 {
                    // Hitboxes, with the offset cleared.
                    (Chosen::Studio(self.hull_for_studio(pe, *st, uh)?), [0.0; 3])
                } else {
                    (Chosen::Box(self.box_for(pe, uh)), pe.origin)
                }
            } else {
                // Neither a brush nor a studio model (a `SOLID_BBOX` entity whose model has no
                // `STUDIO_TRACE_HITBOX`): its box, at its origin (`pm_trace.c:396-401`), as in
                // `PM_TestPlayerPosition`. S4 task 5c found this branch skipped: the player walked into such a box and
                // then stayed stuck in it.
                (Chosen::Box(self.box_for(pe, uh)), pe.origin)
            };
            let rotated = pe.solid == solid::BSP && !is_null(pe.angles);
            let transform_bbox = self.features.pusher_ext
                && (crate::consts::check_angles(pe.angles[0]) || crate::consts::check_angles(pe.angles[2]))
                && self.usehull != 2;
            let (start_l, end_l, matrix) = if rotated {
                let m = matrix_from_entity(pe.angles, if transform_bbox { pe.origin } else { offset }, 1.0);
                let (mut s, mut e) = (matrix_itransform(&m, start), matrix_itransform(&m, end));
                if transform_bbox {
                    let (mins, _) = transform_aabb(&m, self.hulls.mins[uh], self.hulls.maxs[uh]);
                    // calc new local offset
                    offset = sub(chosen.clip_mins(), mins);
                    shift_by_sign(&mut s, offset);
                    shift_by_sign(&mut e, offset);
                }
                (s, e, Some(m))
            } else {
                (sub(start, offset), sub(end, offset), None)
            };
            let mut tb = chosen.trace(start_l, end_l, end)?;
            finish_pm_trace(&mut tb, start, end, matrix.as_ref());
            if tb.fraction < total.fraction {
                total = tb;
                total.ent = Some(i as u32);
            }
        }
        Ok(total)
    }

    /// `PM_HullForStudio` (`pm_trace.c:180-187`): the physent's hitboxes, widened by half the player box, without
    /// an entity (so no shield rule).
    fn hull_for_studio(&self, pe: &PhysEnt, st: StudioRef, uh: usize) -> Result<crate::studio::StudioHullSet, Error> {
        let studio = self.studio.ok_or(Error::Unsupported("studio hitbox trace without studio models"))?;
        let d = sub(self.hulls.maxs[uh], self.hulls.mins[uh]);
        let size = [d[0] * 0.5, d[1] * 0.5, d[2] * 0.5];
        studio.hull_for_studio(self.bones, st, pe.frame, pe.sequence, pe.angles, pe.origin, size, pe.controller, pe.blending, None)
    }

    fn box_for(&self, pe: &PhysEnt, uh: usize) -> BoxHull {
        let mins = sub(pe.mins, self.hulls.maxs[uh]);
        let maxs = sub(pe.maxs, self.hulls.mins[uh]);
        BoxHull::new(mins, maxs)
    }

    /// `PM_TestPlayerPosition` (`pm_trace.c:528-647`): the index of the first physent whose hull holds `pos`
    /// in solid, or -1; plus the trace the engine stores in the optional out parameter, which it computes at
    /// **`pmove->origin`** (`origin` here), not at `pos`.
    pub fn test_player_position(&self, pos: Vec3, origin: Vec3) -> Result<(i32, Trace), Error> {
        let uh = self.uh()?;
        let trace = self.player_trace_ext(origin, origin, 0, self.ents.len(), -1)?;
        for (i, pe) in self.ents.iter().enumerate() {
            if pe.model.is_some() && pe.solid == solid::NOT && pe.skin != contents::NONE {
                continue;
            }
            let (chosen, offset) = if pe.solid == solid::CUSTOM {
                return Err(Error::Unsupported("SOLID_CUSTOM physent (game physics callback)"));
            } else if pe.model.is_some() {
                let (h, clip_mins, off) = self.hull_for_bsp(pe)?;
                (Chosen::Bsp(h, clip_mins), off)
            } else if let Some(st) = pe.studio.filter(|s| s.allow_hitbox_trace(self.usehull)) {
                (Chosen::Studio(self.hull_for_studio(pe, st, uh)?), [0.0; 3])
            } else {
                (Chosen::Box(self.box_for(pe, uh)), pe.origin)
            };
            let pos_l = if pe.solid == solid::BSP && !is_null(pe.angles) {
                let transform_bbox = self.features.pusher_ext
                    && (crate::consts::check_angles(pe.angles[0]) || crate::consts::check_angles(pe.angles[2]))
                    && self.usehull != 2;
                let m = matrix_from_entity(pe.angles, if transform_bbox { pe.origin } else { offset }, 1.0);
                let mut p = matrix_itransform(&m, pos);
                if transform_bbox {
                    let (mins, _) = transform_aabb(&m, self.hulls.mins[uh], self.hulls.maxs[uh]);
                    shift_by_sign(&mut p, sub(chosen.clip_mins(), mins));
                }
                p
            } else {
                sub(pos, offset)
            };
            if chosen.solid_at(pos_l)? {
                return Ok((i as i32, trace));
            }
        }
        Ok((-1, trace))
    }

    /// `PM_PointContents` (`pm_trace.c:675-721`): the world's hull 0 from node 0, then every non-solid brush
    /// physent whose hull 0 holds the point, by contents rank. `PM_PointContentsPmove` (`:838-847`) returns
    /// `(contents with currents folded into water, true contents)`.
    pub fn point_contents(&self, p: Vec3) -> Result<(i32, i32), Error> {
        let Some(world) = self.ents.first().and_then(|w| w.model) else { return Ok((contents::NONE, contents::NONE)) };
        let mut c = self.map.hull_of(world, 0)?.0.point_contents(0, p)?;
        for pe in &self.ents[1..] {
            if pe.solid != solid::NOT {
                continue;
            }
            let Some(model) = pe.model else { continue };
            let hull = self.map.hull_of(model, 0)?.0;
            let test = if model_flags_has_origin(self.map.flags_of(model)?) && !is_null(pe.angles) {
                matrix_itransform(&matrix_from_entity(pe.angles, pe.origin, 1.0), p)
            } else {
                sub(p, pe.origin)
            };
            if hull.point_contents(hull.firstclipnode, test)? == contents::EMPTY {
                continue;
            }
            if rank_for_contents(pe.skin) > rank_for_contents(c) {
                c = pe.skin;
            }
        }
        Ok((crate::consts::fold_current(c), c))
    }

    /// `PM_TraceModel` (`pm_trace.c:729-773`): a point trace (hull 0, as `usehull` 2) against one brush
    /// physent. The engine's `trace->ent` is null.
    pub fn trace_model(&self, pe: usize, start: Vec3, end: Vec3) -> Result<Trace, Error> {
        let pe = self.ent(pe)?;
        let w = PmWorld { usehull: 2, ..*self };
        let (hull, _, offset) = w.hull_for_bsp(pe)?;
        let rotated = pe.solid == solid::BSP && !is_null(pe.angles);
        let mut tr = Trace::init(end);
        let m = rotated.then(|| matrix_from_entity(pe.angles, offset, 1.0));
        let (s, e) = match &m {
            Some(m) => (matrix_itransform(m, start), matrix_itransform(m, end)),
            None => (sub(start, offset), sub(end, offset)),
        };
        hull.trace(s, e, &mut tr)?;
        tr.ent = None;
        if let Some(m) = &m {
            let (n, d) = matrix_transform_positive_plane(m, tr.plane.normal, tr.plane.dist);
            tr.plane.normal = n;
            tr.plane.dist = d;
        }
        tr.endpos = lerp(start, tr.fraction, end);
        Ok(tr)
    }

    /// `PM_TraceTexture` (`pm_trace.c:825-836`): the surface the line hits on physent `ground`, or `None`.
    pub fn trace_texture(&self, ground: i32, start: Vec3, end: Vec3) -> Result<Option<SurfaceId>, Error> {
        let Some(pe) = usize::try_from(ground).ok().and_then(|g| self.ents.get(g)) else { return Ok(None) };
        let Some(ModelRef::Brush(model)) = pe.model else { return Ok(None) };
        self.map.trace_surface(model, pe.origin, pe.angles, start, end)
    }
}

/// The local-offset correction of a transformed box (`pm_trace.c:432-440`): move each coordinate towards zero
/// by the offset.
fn shift_by_sign(v: &mut Vec3, offset: Vec3) {
    for j in 0..3 {
        if v[j] >= 0.0 {
            v[j] -= offset[j];
        } else {
            v[j] += offset[j];
        }
    }
}

/// The end of a per-entity movement trace (`pm_trace.c:497-516`): allsolid implies startsolid, startsolid
/// gives fraction 0; otherwise the end position from the fraction and the plane back in world space.
fn finish_pm_trace(tb: &mut Trace, start: Vec3, end: Vec3, matrix: Option<&Matrix4>) {
    if tb.allsolid {
        tb.startsolid = true;
    }
    if tb.startsolid {
        tb.fraction = 0.0;
    }
    if !tb.startsolid {
        tb.endpos = lerp(start, tb.fraction, end);
        if let Some(m) = matrix {
            let (n, d) = matrix_transform_positive_plane(m, tb.plane.normal, tb.plane.dist);
            tb.plane.normal = n;
            tb.plane.dist = d;
        } else {
            tb.plane.dist = dot(tb.endpos, tb.plane.normal);
        }
    }
}
