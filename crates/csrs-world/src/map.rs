// SPDX-License-Identifier: GPL-3.0-or-later
//! A loaded map as the world queries see it: the brush models of one `csrs-bsp` [`Bsp`] (the world is model 0,
//! `*n` is model `n`), their clipping hulls, and the surface walk behind `TraceTexture`.

use csrs_bsp::{Bsp, Child, ClipSource, SurfaceId};

use crate::consts::SURF_EPSILON;
use crate::hull::{Hull, MAX_DEPTH};
use crate::math::{dot, lerp, matrix_from_entity, matrix_itransform, sub, Vec3};
use crate::Error;

/// A brush model of the map: an index into [`Bsp::models`].
pub type BrushModel = usize;

/// A model as the collision code meets it in `pe->model` or through `SV_ModelHandle`: one of the map's brush
/// models, a studio model, or another kind (sprite). The loaders never fill a non-brush model's
/// `model_t::hulls`: every hull is zero (no clip nodes, null planes, range 0..0, zero `clip_mins`), and its
/// flags carry no `MODEL_HAS_ORIGIN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelRef {
    Brush(BrushModel),
    Studio(crate::studio::StudioRef),
    Other,
}

/// The hull of a [`ModelRef::Other`]: `PM_HullPointContents` answers `CONTENTS_NONE`, and a trace sees an
/// empty hull (`firstclipnode >= lastclipnode`).
pub const ZERO_HULL: Hull<'static> = Hull { clipnodes: &[], planes: None, firstclipnode: 0, lastclipnode: 0 };

#[derive(Clone, Debug)]
pub struct Map {
    pub bsp: Bsp,
}

/// The plane test both surface walks share: `PlaneDiff` on a node or bevel plane.
fn plane_diff(p: Vec3, normal: Vec3, dist: f32, kind: u8) -> f32 {
    let d = if kind < 3 { p[kind as usize] } else { dot(p, normal) };
    d - dist
}

impl Map {
    pub fn new(bsp: Bsp) -> Map {
        Map { bsp }
    }

    /// Clipping hull `num` (0-3) of a brush model, as the engine's `model->hulls[num]`.
    pub fn hull(&self, model: BrushModel, num: usize) -> Result<Hull<'_>, Error> {
        let m = self.bsp.models.get(model).ok_or(Error::Malformed("brush model out of range"))?;
        let h = m.hulls.get(num).ok_or(Error::Malformed("hull number out of range"))?;
        let clipnodes: &[csrs_bsp::ClipNode] = match h.clipnodes {
            ClipSource::None => &[],
            ClipSource::Hull0 => &self.bsp.hull0,
            ClipSource::ClipNodes => &self.bsp.clipnodes,
        };
        Ok(Hull {
            clipnodes,
            planes: h.planes.then_some(&self.bsp.planes[..]),
            firstclipnode: h.firstclipnode,
            lastclipnode: h.lastclipnode,
        })
    }

    pub fn clip_mins(&self, model: BrushModel, num: usize) -> Result<Vec3, Error> {
        Ok(self.model(model)?.hulls[num & 3].clip_mins)
    }

    pub fn clip_maxs(&self, model: BrushModel, num: usize) -> Result<Vec3, Error> {
        Ok(self.model(model)?.hulls[num & 3].clip_maxs)
    }

    /// Hull `num` of any model (`ModelRef::Other` gives [`ZERO_HULL`]) and its `clip_mins`.
    pub fn hull_of(&self, model: ModelRef, num: usize) -> Result<(Hull<'_>, Vec3), Error> {
        match model {
            ModelRef::Brush(m) => Ok((self.hull(m, num)?, self.clip_mins(m, num)?)),
            ModelRef::Studio(_) | ModelRef::Other => Ok((ZERO_HULL, [0.0; 3])),
        }
    }

    /// A model's `flags` (0 for a non-brush model here: only `MODEL_HAS_ORIGIN` is read).
    pub fn flags_of(&self, model: ModelRef) -> Result<u32, Error> {
        match model {
            ModelRef::Brush(m) => Ok(self.model(m)?.flags),
            ModelRef::Studio(_) | ModelRef::Other => Ok(0),
        }
    }

    pub fn model(&self, model: BrushModel) -> Result<&csrs_bsp::Model, Error> {
        self.bsp.models.get(model).ok_or(Error::Malformed("brush model out of range"))
    }

    /// The texture name of a surface (`surf->texinfo->texture->name`), `None` where the engine has a null
    /// pointer on the way.
    pub fn surface_texture(&self, s: SurfaceId) -> Option<&[u8]> {
        let surf = self.bsp.surfaces.get(s.index())?;
        let ti = self.bsp.texinfo.get(surf.texinfo?.index())?;
        Some(self.bsp.textures.get(ti.texture.index())?.name())
    }

    /// The surface walk shared by `PM_TraceSurface` and `SV_TraceSurface` once the points are in the model's
    /// frame: `PM_RecursiveSurfCheck(model, &model->nodes[hull->firstclipnode], start, end)`.
    pub fn surface_check(&self, model: BrushModel, start: Vec3, end: Vec3) -> Result<Option<SurfaceId>, Error> {
        let first = self.model(model)?.hulls[0].firstclipnode;
        let n = usize::try_from(first).ok().filter(|&i| i < self.bsp.nodes.len()).ok_or(Error::Malformed("surface walk starts outside the nodes"))?;
        // As in the hull walk (`Hull::recursive_check`): a depth bound for the stack, a visit budget for the time.
        let mut budget = crate::hull::visit_budget(self.bsp.nodes.len());
        self.recursive_surf_check(Child::Node(csrs_bsp::NodeId(n as u32)), start, end, 0, &mut budget)
    }

    /// `PM_RecursiveSurfCheck` (`pm_surface.c:103-167`).
    fn recursive_surf_check(&self, mut node: Child, p1: Vec3, p2: Vec3, mut depth: u32, budget: &mut u32) -> Result<Option<SurfaceId>, Error> {
        let b = &self.bsp;
        let (n, t1, t2) = loop {
            // `node->contents < 0`: a leaf.
            let Child::Node(id) = node else { return Ok(None) };
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(Error::Malformed("node path too deep"));
            }
            *budget = budget.checked_sub(1).ok_or(Error::Malformed("node walk over its visit budget (shared or cyclic nodes)"))?;
            // csrs-bsp promises every node id and plane id in range (`Bsp::check_ids`).
            let n = &b.nodes[id.index()];
            let pl = &b.planes[n.plane.index()];
            let t1 = plane_diff(p1, pl.normal, pl.dist, pl.kind);
            let t2 = plane_diff(p2, pl.normal, pl.dist, pl.kind);
            if t1 >= -SURF_EPSILON && t2 >= -SURF_EPSILON {
                node = n.children[0];
                continue;
            }
            if t1 < SURF_EPSILON && t2 < SURF_EPSILON {
                node = n.children[1];
                continue;
            }
            break (n, t1, t2);
        };
        let side = usize::from(t1 < 0.0);
        let mut frac = t1 / (t1 - t2);
        frac = bound01(frac);
        let mid = lerp(p1, frac, p2);
        if let Some(s) = self.recursive_surf_check(n.children[side], p1, mid, depth, budget)? {
            return Ok(Some(s));
        }
        // walk through real faces
        for i in 0..usize::from(n.numsurfaces) {
            let k = usize::from(n.firstsurface) + i;
            let surf = b.surfaces.get(k).ok_or(Error::Malformed("node surface out of range"))?;
            let Some(fb) = &surf.bevel else { continue };
            let delta = sub(mid, fb.origin);
            if dot(delta, delta) >= fb.radius {
                continue; // no intersection
            }
            if fb.edges.iter().any(|e| plane_diff(mid, e.normal, e.dist, e.kind) > SURF_EPSILON) {
                continue; // outside the bounds of the facet
            }
            // hit the surface: `PM_SampleMiptex` gives the bevel's contents on a dedicated server
            if fb.contents != crate::consts::contents::EMPTY {
                return Ok(Some(SurfaceId(k as u32)));
            }
            return Ok(None); // through the fence
        }
        self.recursive_surf_check(n.children[side ^ 1], mid, p2, depth, budget)
    }

    /// `PM_TraceSurface` (`pm_surface.c:175-202`) for a model at `origin`/`angles`: hull 0's offset (its
    /// `clip_mins`, zero for hull 0) plus the origin, then the inverse rotation if any angle is set.
    pub fn trace_surface(&self, model: BrushModel, origin: Vec3, angles: Vec3, start: Vec3, end: Vec3) -> Result<Option<SurfaceId>, Error> {
        let offset = crate::math::add(sub(self.clip_mins(model, 0)?, [0.0; 3]), origin);
        let (mut s, mut e) = (sub(start, offset), sub(end, offset));
        if !crate::math::is_null(angles) {
            let m = matrix_from_entity(angles, offset, 1.0);
            s = matrix_itransform(&m, start);
            e = matrix_itransform(&m, end);
        }
        self.surface_check(model, s, e)
    }
}

/// `bound( 0.0f, frac, 1.0f )` (`xash3d_mathlib.h:144`): `num >= min ? (num < max ? num : max) : min`, so NaN
/// becomes 0.
fn bound01(f: f32) -> f32 {
    if f >= 0.0 {
        if f < 1.0 {
            f
        } else {
            1.0
        }
    } else {
        0.0
    }
}
