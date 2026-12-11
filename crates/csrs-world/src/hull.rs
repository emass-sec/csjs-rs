// SPDX-License-Identifier: GPL-3.0-or-later
//! Clipping hulls: point contents and the swept-point trace through a hull's clip-node tree.
//!
//! `PM_HullPointContents` and `PM_RecursiveHullCheck` (`engine/common/pm_trace.c:111-133`, `:194-317`) are the
//! core of every collision query, on the server (`sv_world.c`) and in player movement alike. The port keeps
//! the C order of every comparison and float operation, so the answers are the SSE2 engine's bit for bit.
//!
//! **Safety deviation.** The engine trusts the clip nodes: it indexes the node and plane arrays with whatever
//! the file holds, and a cycle in the node graph would loop or recurse forever. Here every index is checked and
//! every walk is bounded; a walk the engine would get wrong returns [`Error::Malformed`] instead. On a
//! well-formed map (all 150 maps of the game data) no answer changes. The one check the engine makes itself,
//! a node number outside `firstclipnode..=lastclipnode` in a trace, stays a [`Error::Host`] as in the engine
//! (`Host_Error`, `:225-226`).

use csrs_bsp::{ClipNode, Plane};

use crate::consts::{contents, DIST_EPSILON};
use crate::math::{lerp, neg, plane_diff, Vec3};
use crate::trace::Trace;
use crate::Error;

/// The deepest recursion a trace may reach before it is refused as malformed. A trace recurses once per node
/// split along its path, so this bounds the stack (a few hundred bytes per level) on every target, wasm32
/// included. The deepest path in the 150 maps of the game data is far below it (`docs/s4-results.md`, task 4).
pub const MAX_DEPTH: u32 = 1024;

/// A clipping hull as the engine's `hull_t` holds it: a clip-node array, the planes it indexes (null for a
/// missing hull), and the node range the trace checks.
#[derive(Clone, Copy, Debug)]
pub struct Hull<'a> {
    pub clipnodes: &'a [ClipNode],
    /// `None`: the hull's plane pointer is null (`PM_HullPointContents` answers `CONTENTS_NONE`).
    pub planes: Option<&'a [Plane]>,
    pub firstclipnode: i32,
    pub lastclipnode: i32,
}

/// The most nodes one walk may enter, for a graph of `len` nodes. Measured (`docs/s4-results.md`, task 4): on
/// all 150 maps of the game data the largest unfolded graph, the walk of every path from a head, is 12,244
/// node entries (`rocket_frenzy`, hull 0), and four maps share nodes between paths, so one visit per node is not
/// a safe bound for valid maps. This one is above every measured graph whatever its size, and still linear in
/// the file for a malformed one.
pub fn visit_budget(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX).saturating_mul(4).saturating_add(1 << 16)
}

/// The six clip nodes of a box hull (`BOX_CLIPNODES_INITIALIZER`, `mod_bmodel.c:568-592`): node `i` tests plane
/// `i`, the outside of each plane is empty, and inside all six is solid.
pub const BOX_CLIPNODES: [ClipNode; 6] = [
    ClipNode { planenum: 0, children: [contents::EMPTY as i16, 1] },
    ClipNode { planenum: 1, children: [2, contents::EMPTY as i16] },
    ClipNode { planenum: 2, children: [contents::EMPTY as i16, 3] },
    ClipNode { planenum: 3, children: [4, contents::EMPTY as i16] },
    ClipNode { planenum: 4, children: [contents::EMPTY as i16, 5] },
    ClipNode { planenum: 5, children: [contents::SOLID as i16, contents::EMPTY as i16] },
];

/// The planes of a box hull (`SV_InitBoxHull`/`SV_HullForBox`, `sv_world.c:54-68`, `:150-165`; the pmove copy
/// `pm_trace.c:64-103` is the same): axial planes, two per axis, both with the positive normal, at `maxs` and
/// `mins` in turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxHull {
    pub planes: [Plane; 6],
}

impl BoxHull {
    pub fn new(mins: Vec3, maxs: Vec3) -> BoxHull {
        let mut planes = [Plane::default(); 6];
        for (i, p) in planes.iter_mut().enumerate() {
            p.kind = (i >> 1) as u8;
            p.normal[i >> 1] = 1.0;
            p.dist = if i & 1 == 0 { maxs[i >> 1] } else { mins[i >> 1] };
        }
        BoxHull { planes }
    }

    pub fn hull(&self) -> Hull<'_> {
        Hull { clipnodes: &BOX_CLIPNODES, planes: Some(&self.planes), firstclipnode: 0, lastclipnode: 5 }
    }
}

impl<'a> Hull<'a> {
    fn node(&self, num: i32) -> Result<(&'a ClipNode, &'a Plane), Error> {
        let n = usize::try_from(num).ok().and_then(|i| self.clipnodes.get(i)).ok_or(Error::Malformed("clip node out of range"))?;
        let planes = self.planes.ok_or(Error::Malformed("trace through a hull without planes"))?;
        let p = usize::try_from(n.planenum).ok().and_then(|i| planes.get(i)).ok_or(Error::Malformed("clip-node plane out of range"))?;
        Ok((n, p))
    }

    /// `PM_HullPointContents` (`pm_trace.c:111-133`): walk from `num` to a leaf; contents of the leaf, or
    /// `CONTENTS_NONE` for a hull without planes.
    pub fn point_contents(&self, mut num: i32, p: Vec3) -> Result<i32, Error> {
        if self.planes.is_none() {
            return Ok(contents::NONE);
        }
        // An acyclic walk visits each node at most once.
        let mut steps = 0usize;
        while num >= 0 {
            steps += 1;
            if steps > self.clipnodes.len() {
                return Err(Error::Malformed("clip-node cycle"));
            }
            let (node, plane) = self.node(num)?;
            num = i32::from(node.children[usize::from(plane_diff(p, plane) < 0.0)]);
        }
        Ok(num)
    }

    /// `PM_RecursiveHullCheck` (`pm_trace.c:194-317`): trace the point from `p1` to `p2` (fractions `p1f` and
    /// `p2f` of the whole move) through the subtree at `num`. Returns the engine's `qboolean`: false once the
    /// trace has stopped (impact found, or it never left solid).
    #[allow(clippy::too_many_arguments)] // the C function's own arguments
    ///
    /// Two bounds keep a malformed hull from crashing or hanging: the path depth (the stack) stays within the
    /// node count and [`MAX_DEPTH`], and one walk enters at most [`visit_budget`] nodes. A walk enters a node
    /// at most once per path from the head, so a graph's unfolded size bounds it; without the budget, a graph
    /// that shares nodes along a crossing chain costs exponential time.
    pub fn recursive_check(&self, num: i32, p1f: f32, p2f: f32, p1: Vec3, p2: Vec3, trace: &mut Trace) -> Result<bool, Error> {
        let mut budget = visit_budget(self.clipnodes.len());
        self.check(num, p1f, p2f, p1, p2, trace, 0, &mut budget)
    }

    #[allow(clippy::too_many_arguments)]
    fn check(&self, mut num: i32, p1f: f32, p2f: f32, p1: Vec3, p2: Vec3, trace: &mut Trace, mut depth: u32, budget: &mut u32) -> Result<bool, Error> {
        let limit = MAX_DEPTH.min(u32::try_from(self.clipnodes.len()).unwrap_or(u32::MAX));
        // `loc0`: the single-side cases continue the walk in place (the C `goto`).
        let (node, plane, t1, t2) = loop {
            // check for empty
            if num < 0 {
                if num != contents::SOLID {
                    trace.allsolid = false;
                    if num == contents::EMPTY {
                        trace.inopen = true;
                    } else {
                        trace.inwater = true;
                    }
                } else {
                    trace.startsolid = true;
                }
                return Ok(true);
            }
            if self.firstclipnode >= self.lastclipnode {
                // empty hull
                trace.allsolid = false;
                trace.inopen = true;
                return Ok(true);
            }
            if num < self.firstclipnode || num > self.lastclipnode {
                return Err(Error::Host(format!("PM_RecursiveHullCheck: bad node number {num}")));
            }
            depth += 1;
            if depth > limit {
                return Err(Error::Malformed("clip-node path too deep or cyclic"));
            }
            *budget = budget.checked_sub(1).ok_or(Error::Malformed("clip-node walk over its visit budget (shared or cyclic nodes)"))?;
            let (node, plane) = self.node(num)?;
            let t1 = plane_diff(p1, plane);
            let t2 = plane_diff(p2, plane);
            if t1 >= 0.0 && t2 >= 0.0 {
                num = i32::from(node.children[0]);
                continue;
            }
            if t1 < 0.0 && t2 < 0.0 {
                num = i32::from(node.children[1]);
                continue;
            }
            break (node, plane, t1, t2);
        };

        // put the crosspoint DIST_EPSILON pixels on the near side
        let side = usize::from(t1 < 0.0);
        let mut frac = if side == 1 { (t1 + DIST_EPSILON) / (t1 - t2) } else { (t1 - DIST_EPSILON) / (t1 - t2) };
        // The engine's two tests, in its order (a NaN passes both untouched, as with `clamp`).
        #[allow(clippy::manual_clamp)]
        if frac < 0.0 {
            frac = 0.0;
        }
        if frac > 1.0 {
            frac = 1.0;
        }
        let mut midf = p1f + (p2f - p1f) * frac;
        let mut mid = lerp(p1, frac, p2);

        // move up to the node
        let near = i32::from(node.children[side]);
        let far = i32::from(node.children[side ^ 1]);
        if !self.check(near, p1f, midf, p1, mid, trace, depth, budget)? {
            return Ok(false);
        }
        if self.point_contents(far, mid)? != contents::SOLID {
            // go past the node
            return self.check(far, midf, p2f, mid, p2, trace, depth, budget);
        }
        // never got out of the solid area
        if trace.allsolid {
            return Ok(false);
        }
        // the other side of the node is solid, this is the impact point
        if side == 0 {
            trace.plane.normal = plane.normal;
            trace.plane.dist = plane.dist;
        } else {
            trace.plane.normal = neg(plane.normal);
            trace.plane.dist = -plane.dist;
        }
        while self.point_contents(self.firstclipnode, mid)? == contents::SOLID {
            // shouldn't really happen, but does occasionally
            // Legacy defect: a NaN fraction (from a NaN point or plane) never drops below 0, and the engine
            // loops here forever. A finite one, clamped to [0, 1], leaves within 11 steps.
            if frac.is_nan() {
                return Err(Error::Malformed("NaN in a trace: the engine's backup loop would never end"));
            }
            frac -= 0.1;
            if frac < 0.0 {
                trace.fraction = midf;
                trace.endpos = mid;
                trace.backed_up = true; // "trace backed up past 0.0" (a console warning)
                return Ok(false);
            }
            midf = p1f + (p2f - p1f) * frac;
            mid = lerp(p1, frac, p2);
        }
        trace.fraction = midf;
        trace.endpos = mid;
        Ok(false)
    }

    /// The trace every caller starts with: `PM_RecursiveHullCheck(hull, hull->firstclipnode, 0, 1, ...)`.
    pub fn trace(&self, start: Vec3, end: Vec3, trace: &mut Trace) -> Result<(), Error> {
        self.recursive_check(self.firstclipnode, 0.0, 1.0, start, end, trace).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_hull_contents_and_trace() {
        let b = BoxHull::new([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]);
        let h = b.hull();
        assert_eq!(h.point_contents(0, [0.0; 3]).unwrap(), contents::SOLID);
        // Half-open: `PlaneDiff < 0` picks the back child, so the maxs face is outside and the mins face inside.
        assert_eq!(h.point_contents(0, [1.0, 0.0, 0.0]).unwrap(), contents::EMPTY);
        assert_eq!(h.point_contents(0, [-1.0, 0.0, 0.0]).unwrap(), contents::SOLID);
        assert_eq!(h.point_contents(0, [1.5, 0.0, 0.0]).unwrap(), contents::EMPTY);
        let mut t = Trace::init([-10.0, 0.0, 0.0]);
        h.trace([10.0, 0.0, 0.0], [-10.0, 0.0, 0.0], &mut t).unwrap();
        assert!(!t.allsolid && !t.startsolid && t.inopen);
        // (t1 - 1/32) / (t1 - t2) with t1 = 9, t2 = -11: the impact stops 1/32 before the face.
        assert_eq!(t.fraction, (9.0f32 - DIST_EPSILON) / 20.0);
        assert_eq!(t.plane.normal, [1.0, 0.0, 0.0]);
        assert_eq!(t.plane.dist, 1.0);
        // Starting inside: the far side is not reached, allsolid stays.
        let mut t = Trace::init([0.5, 0.0, 0.0]);
        h.trace([0.0; 3], [0.5, 0.0, 0.0], &mut t).unwrap();
        assert!(t.allsolid && t.startsolid && t.fraction == 1.0);
    }

    #[test]
    fn malformed_hulls_are_refused() {
        let planes = [Plane { normal: [0.0, 0.0, 1.0], dist: 0.0, kind: 2, signbits: 0 }];
        let cyc = [ClipNode { planenum: 0, children: [0, 0] }];
        let h = Hull { clipnodes: &cyc, planes: Some(&planes), firstclipnode: 0, lastclipnode: 1 };
        assert_eq!(h.point_contents(0, [0.0; 3]), Err(Error::Malformed("clip-node cycle")));
        let mut t = Trace::init([0.0; 3]);
        assert!(matches!(h.trace([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], &mut t), Err(Error::Malformed(_))));
        let bad_plane = [ClipNode { planenum: 7, children: [-1, -2] }];
        let h = Hull { clipnodes: &bad_plane, planes: Some(&planes), firstclipnode: 0, lastclipnode: 1 };
        assert_eq!(h.point_contents(0, [0.0; 3]), Err(Error::Malformed("clip-node plane out of range")));
        let h = Hull { clipnodes: &cyc, planes: Some(&planes), firstclipnode: 0, lastclipnode: 1 };
        assert_eq!(h.point_contents(5, [0.0; 3]), Err(Error::Malformed("clip node out of range")));
        // The engine's own check: a node outside the hull's range stops the server.
        let two = [ClipNode { planenum: 0, children: [1, -2] }, ClipNode { planenum: 0, children: [-1, -2] }];
        let h = Hull { clipnodes: &two, planes: Some(&planes), firstclipnode: 1, lastclipnode: 1 };
        assert_eq!(h.recursive_check(0, 0.0, 1.0, [0.0; 3], [0.0; 3], &mut t), Ok(true), "first >= last: an empty hull");
        let h = Hull { clipnodes: &two, planes: Some(&planes), firstclipnode: 1, lastclipnode: 2 };
        assert!(matches!(h.recursive_check(0, 0.0, 1.0, [0.0; 3], [0.0; 3], &mut t), Err(Error::Host(_))));
        // A hull without planes: CONTENTS_NONE for a point, refused for a trace the engine would crash on.
        let h = Hull { clipnodes: &two, planes: None, firstclipnode: 0, lastclipnode: 1 };
        assert_eq!(h.point_contents(0, [0.0; 3]), Ok(contents::NONE));
        assert!(matches!(h.trace([0.0; 3], [1.0; 3], &mut t), Err(Error::Malformed(_))));
    }

    #[test]
    fn shared_nodes_walk_like_the_tree_they_unfold_to() {
        // Four maps of the game data share clip nodes between paths. A chain whose nodes send both sides to
        // the next answers as the tree it unfolds to, and stays inside the visit budget.
        let planes = [Plane { normal: [0.0, 0.0, 1.0], dist: 0.0, kind: 2, signbits: 0 }];
        let mut chain: Vec<ClipNode> = (1..60).map(|i| ClipNode { planenum: 0, children: [i, i] }).collect();
        chain.push(ClipNode { planenum: 0, children: [-1, -2] });
        let h = Hull { clipnodes: &chain, planes: Some(&planes), firstclipnode: 0, lastclipnode: 59 };
        let mut shared = Trace::init([0.0, 0.0, -1.0]);
        h.trace([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], &mut shared).unwrap();
        let one = [ClipNode { planenum: 0, children: [-1, -2] }, ClipNode { planenum: 0, children: [-1, -2] }];
        let h = Hull { clipnodes: &one, planes: Some(&planes), firstclipnode: 0, lastclipnode: 1 };
        let mut tree = Trace::init([0.0, 0.0, -1.0]);
        h.trace([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], &mut tree).unwrap();
        assert_eq!(shared, tree);
        // The budget is above the largest measured graph (12,244 entries) whatever the lump's size.
        assert!(visit_budget(0) > 12_244 && visit_budget(usize::MAX) == u32::MAX);
    }

    #[test]
    fn a_nan_point_ends_instead_of_looping() {
        // Legacy defect (fuzz finding): with a NaN in the move the engine's backup loop never ends. Here the
        // trace returns; whichever answer it gives, it must give one.
        let b = BoxHull::new([-1.0; 3], [1.0; 3]);
        for (s, e) in [([f32::NAN, 0.0, 0.0], [0.0; 3]), ([2.0, 0.0, 0.0], [f32::NAN, 0.0, 0.0]), ([2.0, 0.0, 0.0], [-2.0, f32::NAN, 0.0])] {
            let mut t = Trace::init(e);
            let _ = b.hull().trace(s, e, &mut t);
        }
        let planes = [Plane { normal: [0.0, 0.0, 1.0], dist: f32::NAN, kind: 2, signbits: 0 }];
        let nodes = [ClipNode { planenum: 0, children: [-1, -2] }, ClipNode { planenum: 0, children: [-1, -2] }];
        let h = Hull { clipnodes: &nodes, planes: Some(&planes), firstclipnode: 0, lastclipnode: 1 };
        let mut t = Trace::init([0.0; 3]);
        let r = h.trace([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], &mut t);
        assert!(r.is_ok() || r == Err(Error::Malformed("NaN in a trace: the engine's backup loop would never end")), "{r:?}");
    }
}
