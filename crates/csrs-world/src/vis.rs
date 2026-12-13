// SPDX-License-Identifier: GPL-3.0-or-later
//! PVS and PAS as the server computes them (S4 task 5c): the world's leafs and their compressed visibility rows,
//! the PAS (`PHS`) derived from them at load, fat sets around a point, the PVS leafs of an entity at link time, and
//! the visibility test of an entity against a set.
//!
//! | Engine | Here |
//! |---|---|
//! | `Mod_DecompressPVS` (`mod_bmodel.c:1053-1080`), `Mod_CompressPVS` (`:1083-1108`) | [`decompress`], [`compress`] |
//! | `Mod_PointInLeaf` (`:1116-1129`) | [`Vis::point_leaf`] |
//! | `Mod_CalcPHS` (`:3651-3760`), run only for a multiplayer server (`:4257-4258`) | [`Vis::new`] with `phs` |
//! | `Mod_FatPVS` and its recursion (`:1158-1227`) | [`Vis::fat_set`] |
//! | `SV_FindTouchedLeafs` and the leaf part of `SV_LinkEdict` (`sv_world.c:581-652`) | [`Vis::link_leafs`] |
//! | `pfnCheckVisibility`, `Mod_HeadnodeVisible` (`sv_game.c:4262-4358`) | [`Vis::check_visibility`] |
//!
//! Kept as the engine does it, because the client sees the result (which entities and sounds reach it):
//! - leaf `i` of the world is cluster `i - 1`, and only clusters below `visleafs` exist (`:3605-3610`);
//! - the fat radius is 8 for both sets (`FATPVS_RADIUS`, `FATPHS_RADIUS`, `mod_local.h:31-32`), and a plane at
//!   exactly the radius sends the walk down one side only (`d > radius`, `d < -radius`);
//! - the PAS row of a cluster is its PVS row OR'ed with the PVS rows of every cluster in it: one step, not a closure;
//! - an entity keeps at most 48 leafs; past that it keeps the first node its box straddles (in depth-first order) and
//!   its leaf slots are all set to -1. A link leaves slots past `num_leafs` as they were, and freeing an entity does
//!   not clear them (`SV_InitEdict` clears only `v`), so [`Leafs`] lives as long as the slot;
//! - an edict never linked keeps the zeroed state, whose headnode is 0, not -1: `CheckVisibility` takes the headnode
//!   path for it, reads slot 0 (cluster 0) and so answers visible whenever cluster 0 is in the set;
//! - `CheckVisibility` through the headnode **writes** the leaf it found into the next leaf slot, a cache the next
//!   call reads (`sv_game.c:4346-4351`), so it takes the leafs mutably.
//!
//! Deviations, on invalid data only (each a read or write outside the engine's arrays): more clusters than
//! `MAX_MAP_LEAFS` (the map is treated as having no visibility); more clusters than leafs (no PAS); a visibility row that runs past the
//! end of the map's visibility data ends there (the rest of the row is zero); a leaf index past the leaf array
//! decompresses to zero; a cluster past the set's end is not visible; a node walk that does not end (a cycle) is
//! refused with [`Error::Malformed`]. Not reproduced: `pfnSetFatPVS(NULL)` crashes the engine (the point is read
//! before the null check takes effect, `mod_bmodel.c:1207`); here the point is not optional.

use csrs_bsp::{Bsp, Child};

use crate::math::{plane_diff, Vec3};
use crate::Error;

/// `MAX_ENT_LEAFS_16` (`engine/edict.h:20`): leaf slots per entity on a BSP30 map.
pub const MAX_ENT_LEAFS: usize = 48;
/// `MAX_MAP_LEAFS` (`common/bspfile.h:76`).
pub const MAX_MAP_LEAFS: usize = 131_072;
/// `FATPVS_RADIUS` and `FATPHS_RADIUS` (`mod_local.h:31-32`).
pub const FAT_RADIUS: f32 = 8.0;
const CONTENTS_SOLID: i32 = -2;
/// `MOVETYPE_FOLLOW`.
pub const MOVETYPE_FOLLOW: i32 = 12;

/// An entity's PVS link state (`edict_t::headnode`, `num_leafs`, `leafnums16`): engine state, one per slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leafs {
    pub headnode: i32,
    pub num_leafs: i32,
    pub leafnums: [i16; MAX_ENT_LEAFS],
}

impl Default for Leafs {
    /// A fresh edict: the engine allocates its edicts zeroed.
    fn default() -> Self {
        Leafs { headnode: 0, num_leafs: 0, leafnums: [0; MAX_ENT_LEAFS] }
    }
}

/// Which set [`Vis::fat_set`] builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetKind {
    Pvs,
    Pas,
}

/// A fat PVS or PAS: one bit per cluster, `visbytes` bytes. The engine hands the game a pointer to a static buffer
/// the next call overwrites; natively each set is its own value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VisSet(pub Vec<u8>);

impl VisSet {
    /// `CHECKVISBIT`.
    pub fn contains(&self, cluster: i32) -> bool {
        visible(&self.0, cluster)
    }
}

/// `pfnCheckVisibility`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    /// 0: none of its leafs is in the set.
    Hidden,
    /// 1: a leaf is in the set (or no set was given).
    Leaf,
    /// 2: found through its headnode (an entity with more than 48 leafs); the leaf was cached in its state.
    Headnode,
}

/// The map's visibility, built once at load.
#[derive(Clone, Debug)]
pub struct Vis {
    /// `world.visbytes`: `(visleafs + 7) / 8`.
    visbytes: usize,
    /// `submodels[0].visleafs`: how many clusters exist.
    visleafs: usize,
    /// The world's visibility lump (`mod->visdata`); empty means none, and every set is full.
    data: Vec<u8>,
    /// Per leaf: its cluster and the offset of its compressed row (`None` is the engine's null pointer).
    leafs: Vec<(i32, Option<i32>)>,
    /// Leaf contents, for the node walks.
    contents: Vec<i32>,
    /// The compressed PAS and the offset of each row (`world.compressed_phs`, `world.phsofs`), when built.
    phs: Option<(Vec<u8>, Vec<usize>)>,
}

/// `Mod_DecompressPVS`: a run-length code where a zero byte is followed by a count of zero bytes. `None` (the
/// engine's null row) is all visible. A row that runs past `data` ends there (deviation; the engine reads on).
pub fn decompress(out: &mut [u8], data: &[u8], start: Option<i32>) {
    let Some(start) = start else {
        out.fill(0xFF);
        return;
    };
    let mut i = usize::try_from(start).unwrap_or(usize::MAX);
    let mut d = 0;
    while d < out.len() {
        let Some(&b) = data.get(i) else {
            out[d..].fill(0);
            return;
        };
        if b != 0 {
            out[d] = b;
            d += 1;
            i += 1;
        } else {
            let c = usize::from(data.get(i + 1).copied().unwrap_or(0)).min(out.len() - d);
            out[d..d + c].fill(0);
            i += 2;
            d += c;
        }
    }
}

/// `Mod_CompressPVS`: only zeros are compressed, in runs of at most 255.
pub fn compress(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(row.len());
    let mut i = 0;
    while i < row.len() {
        out.push(row[i]);
        if row[i] != 0 {
            i += 1;
            continue;
        }
        let (mut j, mut rep) = (i + 1, 1u8);
        while j < row.len() && rep != 255 && row[j] == 0 {
            j += 1;
            rep += 1;
        }
        out.push(rep);
        i = j;
    }
    out
}

/// `CHECKVISBIT`: a negative cluster is never visible; a cluster past the set is not either (deviation).
fn visible(set: &[u8], cluster: i32) -> bool {
    usize::try_from(cluster).ok().and_then(|c| set.get(c >> 3)).is_some_and(|b| b & (1 << (cluster & 7)) != 0)
}

/// `BOX_ON_PLANE_SIDE` (`xash3d_mathlib.h:197-210`) and `BoxOnPlaneSide` (`xash3d_mathlib.c:368-421`): 1 in front,
/// 2 behind, 3 across. Single precision, the sums in source order.
pub fn box_on_plane_side(mins: Vec3, maxs: Vec3, p: &csrs_bsp::Plane) -> u8 {
    if p.kind < 3 {
        let k = p.kind as usize;
        return if p.dist <= mins[k] {
            1
        } else if p.dist >= maxs[k] {
            2
        } else {
            3
        };
    }
    let n = p.normal;
    let pick = |bit: u8, k: usize| if p.signbits & bit != 0 { (mins[k], maxs[k]) } else { (maxs[k], mins[k]) };
    let (a0, b0) = pick(1, 0);
    let (a1, b1) = pick(2, 1);
    let (a2, b2) = pick(4, 2);
    let dist1 = n[0] * a0 + n[1] * a1 + n[2] * a2;
    let dist2 = n[0] * b0 + n[1] * b1 + n[2] * b2;
    let mut sides = 0;
    if dist1 >= p.dist {
        sides = 1;
    }
    if dist2 < p.dist {
        sides |= 2;
    }
    sides
}

impl Vis {
    /// The world's visibility from a loaded map. `phs`: build the PAS, as the engine does for a server with more than
    /// one client slot (`SV_Active() && svs.maxclients > 1`); without it every PAS is full.
    pub fn new(bsp: &Bsp, phs: bool) -> Vis {
        let visleafs = bsp.submodels.first().map_or(0, |m| usize::try_from(m.visleafs).unwrap_or(0));
        // Past `MAX_MAP_LEAFS` the engine's fat buffers overflow (`static byte fatpvs[(MAX_MAP_LEAFS+7)/8]`): refused,
        // the map is treated as having no visibility (deviation, invalid data only).
        let refused = visleafs > MAX_MAP_LEAFS;
        let visleafs = if refused { 0 } else { visleafs };
        let visbytes = (visleafs + 7) >> 3;
        let mut v = Vis {
            visbytes,
            visleafs,
            data: if refused { Vec::new() } else { bsp.visdata.clone() },
            leafs: bsp.leafs.iter().map(|l| (l.cluster, l.vis)).collect(),
            contents: bsp.leafs.iter().map(|l| l.contents).collect(),
            phs: None,
        };
        // `Mod_CalcPHS` reads leafs 0..=visleafs: past the leaf array it reads beyond it. Not built then (deviation,
        // invalid data only), which also bounds its memory by the map's own leaf count.
        if phs && !v.data.is_empty() && visleafs < bsp.leafs.len() {
            v.phs = Some(v.calc_phs(bsp));
        }
        v
    }

    pub fn visbytes(&self) -> usize {
        self.visbytes
    }
    pub fn visleafs(&self) -> usize {
        self.visleafs
    }
    /// The map has visibility data (else every set is full).
    pub fn has_vis(&self) -> bool {
        !self.data.is_empty()
    }
    /// The PAS was built.
    pub fn has_phs(&self) -> bool {
        self.phs.is_some()
    }

    /// `Mod_CalcPHS`: rows of `visbytes` rounded up to 4, one per leaf from 0 to the world's `numleafs` (which the
    /// loader has set to `visleafs`, `mod_bmodel.c:2145`) inclusive; each PAS row is the leaf's PVS row OR'ed with the
    /// PVS row of leaf `bit + 1` for every bit set in it; rows compressed in order.
    fn calc_phs(&self, bsp: &Bsp) -> (Vec<u8>, Vec<usize>) {
        let rowbytes = (self.visbytes + 3) & !3;
        let count = bsp.models.first().map_or(0, |m| usize::try_from(m.numleafs).unwrap_or(0)) + 1;
        let mut pvs = vec![0u8; rowbytes * count];
        for i in 0..count {
            let row = &mut pvs[rowbytes * i..rowbytes * i + self.visbytes];
            match self.leafs.get(i) {
                Some(&(_, ofs)) => decompress(row, &self.data, ofs),
                None => row.fill(0), // past the leaf array (deviation; the engine reads beyond it)
            }
        }
        let mut compressed = Vec::new();
        let mut offsets = Vec::with_capacity(count);
        let mut dst = vec![0u8; rowbytes];
        for i in 0..count {
            let scan = &pvs[rowbytes * i..rowbytes * (i + 1)];
            dst.copy_from_slice(scan);
            for (j, &bits) in scan.iter().enumerate() {
                for k in 0..8 {
                    if bits & (1 << k) == 0 {
                        continue;
                    }
                    let index = j * 8 + k + 1;
                    if index >= count {
                        continue;
                    }
                    let other = &pvs[rowbytes * index..rowbytes * (index + 1)];
                    dst.iter_mut().zip(other).for_each(|(d, o)| *d |= o);
                }
            }
            offsets.push(compressed.len());
            compressed.extend_from_slice(&compress(&dst));
        }
        (compressed, offsets)
    }

    fn step_budget(&self, bsp: &Bsp) -> usize {
        4 * (bsp.nodes.len() + bsp.leafs.len()) + 16
    }

    /// `Mod_PointInLeaf` from the world's first node: the leaf index. A plane at distance 0 sends the point back.
    pub fn point_leaf(&self, bsp: &Bsp, p: Vec3) -> Result<usize, Error> {
        if bsp.nodes.is_empty() {
            return Err(Error::Malformed("world without nodes"));
        }
        let mut node = 0usize;
        for _ in 0..self.step_budget(bsp) {
            let n = bsp.nodes.get(node).ok_or(Error::Malformed("node index out of range"))?;
            let plane = bsp.planes.get(n.plane.index()).ok_or(Error::Malformed("plane index out of range"))?;
            let side = usize::from(plane_diff(p, plane) <= 0.0);
            match n.children[side] {
                Child::Leaf(l) => return Ok(l.index()),
                Child::Node(c) => node = c.index(),
            }
        }
        Err(Error::Malformed("node walk does not end"))
    }

    fn cluster(&self, leaf: usize) -> i32 {
        self.leafs.get(leaf).map_or(-1, |l| l.0)
    }

    /// The cluster of the leaf containing `p` (`Mod_PointInLeaf(p)->cluster`): -1 for the solid leaf 0.
    pub fn point_cluster(&self, bsp: &Bsp, p: Vec3) -> Result<i32, Error> {
        Ok(self.cluster(self.point_leaf(bsp, p)?))
    }

    /// `Mod_GetPVSForPoint` (`mod_bmodel.c:1139-1152`): the plain (not fat) PVS row of the leaf containing `p`, or
    /// `None` (the engine's null pointer, which a multicast reads as "everyone") when that leaf has no cluster.
    pub fn pvs_for_point(&self, bsp: &Bsp, p: Vec3) -> Result<Option<VisSet>, Error> {
        let leaf = self.point_leaf(bsp, p)?;
        let Some(&(cluster, ofs)) = self.leafs.get(leaf) else { return Ok(None) };
        if cluster < 0 {
            return Ok(None);
        }
        let mut out = vec![0u8; self.visbytes];
        decompress(&mut out, &self.data, ofs);
        Ok(Some(VisSet(out)))
    }

    /// `Mod_FatPVS` with the engine's arguments: the set of every cluster within `radius` of `org` (its PVS rows, or
    /// its PAS rows), OR'ed into `out` (cleared first unless `merge`). `fullvis`, a map without visibility, a point
    /// outside every cluster, or a PAS that was not built: all bits set. Writes `min(visbytes, out.len())` bytes and
    /// returns that count.
    #[allow(clippy::too_many_arguments)]
    pub fn fat_set(&self, bsp: &Bsp, org: Vec3, radius: f32, out: &mut [u8], merge: bool, fullvis: bool, kind: SetKind) -> Result<usize, Error> {
        let leaf = self.point_leaf(bsp, org)?;
        let bytes = self.visbytes.min(out.len());
        let out = &mut out[..bytes];
        if fullvis || self.data.is_empty() || self.cluster(leaf) < 0 {
            out.fill(0xFF);
            return Ok(bytes);
        }
        if kind == SetKind::Pas && self.phs.is_none() {
            out.fill(0xFF);
            return Ok(bytes);
        }
        if !merge {
            out.fill(0);
        }
        // The OR is order-free, so the walk's order does not matter here (it does in the walks below).
        let mut row = vec![0u8; self.visbytes];
        let mut stack = vec![Child::Node(csrs_bsp::NodeId(0))];
        let mut budget = self.step_budget(bsp);
        while let Some(c) = stack.pop() {
            budget = budget.checked_sub(1).ok_or(Error::Malformed("node walk does not end"))?;
            match c {
                Child::Node(id) => {
                    let n = bsp.nodes.get(id.index()).ok_or(Error::Malformed("node index out of range"))?;
                    let plane = bsp.planes.get(n.plane.index()).ok_or(Error::Malformed("plane index out of range"))?;
                    let d = plane_diff(org, plane);
                    if d > radius {
                        stack.push(n.children[0]);
                    } else if d < -radius {
                        stack.push(n.children[1]);
                    } else {
                        stack.push(n.children[1]);
                        stack.push(n.children[0]);
                    }
                }
                Child::Leaf(l) => {
                    let cluster = self.cluster(l.index());
                    if cluster < 0 {
                        continue;
                    }
                    match (kind, &self.phs) {
                        (SetKind::Pas, Some((data, ofs))) => {
                            let i = cluster as usize + 1;
                            decompress(&mut row, data, ofs.get(i).map(|&o| o as i32));
                        }
                        _ => decompress(&mut row, &self.data, self.leafs.get(l.index()).and_then(|x| x.1)),
                    }
                    out.iter_mut().zip(&row).for_each(|(o, r)| *o |= r);
                }
            }
        }
        Ok(bytes)
    }

    /// The leaf part of `SV_LinkEdict`. A `MOVETYPE_FOLLOW` entity with a valid aiment takes the aiment's leaf state
    /// whole (`follow`); otherwise the state is reset and, for an entity with a model, filled by
    /// `SV_FindTouchedLeafs` over the world's nodes with the entity's abs box: the clusters of the leafs it touches
    /// (solid leafs skipped) in depth-first order, child 0 first. Past [`MAX_ENT_LEAFS`] the leaf slots become -1 and
    /// the first node the box straddles becomes the headnode. Slots past `num_leafs` keep their old values.
    pub fn link_leafs(&self, bsp: &Bsp, state: &mut Leafs, absmin: Vec3, absmax: Vec3, has_model: bool, follow: Option<&Leafs>) -> Result<(), Error> {
        if let Some(a) = follow {
            *state = *a;
            return Ok(());
        }
        state.num_leafs = 0;
        state.headnode = -1;
        let mut headnode = -1i32;
        if has_model && !bsp.nodes.is_empty() {
            let mut stack = vec![Child::Node(csrs_bsp::NodeId(0))];
            let mut budget = self.step_budget(bsp);
            while let Some(c) = stack.pop() {
                budget = budget.checked_sub(1).ok_or(Error::Malformed("node walk does not end"))?;
                match c {
                    Child::Leaf(l) => {
                        let contents = self.contents.get(l.index()).copied().ok_or(Error::Malformed("leaf index out of range"))?;
                        if contents == CONTENTS_SOLID {
                            continue;
                        }
                        if state.num_leafs >= MAX_ENT_LEAFS as i32 {
                            state.num_leafs = MAX_ENT_LEAFS as i32 + 1;
                        } else {
                            state.leafnums[state.num_leafs as usize] = self.cluster(l.index()) as i16;
                            state.num_leafs += 1;
                        }
                    }
                    Child::Node(id) => {
                        let n = bsp.nodes.get(id.index()).ok_or(Error::Malformed("node index out of range"))?;
                        let plane = bsp.planes.get(n.plane.index()).ok_or(Error::Malformed("plane index out of range"))?;
                        let sides = box_on_plane_side(absmin, absmax, plane);
                        if sides == 3 && headnode == -1 {
                            headnode = id.index() as i32;
                        }
                        if sides & 2 != 0 {
                            stack.push(n.children[1]);
                        }
                        if sides & 1 != 0 {
                            stack.push(n.children[0]);
                        }
                    }
                }
            }
        }
        if state.num_leafs > MAX_ENT_LEAFS as i32 {
            state.leafnums = [-1; MAX_ENT_LEAFS];
            state.num_leafs = 0;
            state.headnode = headnode;
        }
        Ok(())
    }

    /// `pfnCheckVisibility(ent, pset)` after its validity check and the beam upcast (the caller passes the leafs of
    /// the entity the engine ends up testing): 1 if one of its leafs is in `set`, 2 if found through its headnode, 0
    /// if neither; `None` (no set) is 1. The headnode path stores the leaf it found in slot `num_leafs` and advances
    /// `num_leafs` modulo [`MAX_ENT_LEAFS`].
    pub fn check_visibility(&self, bsp: &Bsp, state: &mut Leafs, set: Option<&[u8]>) -> Result<i32, Error> {
        let Some(set) = set else { return Ok(1) };
        if state.headnode < 0 {
            let n = usize::try_from(state.num_leafs).unwrap_or(0).min(MAX_ENT_LEAFS);
            return Ok(i32::from(state.leafnums[..n].iter().any(|&l| visible(set, i32::from(l)))));
        }
        for &l in &state.leafnums {
            if l == -1 {
                break;
            }
            if visible(set, i32::from(l)) {
                return Ok(1);
            }
        }
        let Some(leaf) = self.headnode_visible(bsp, state.headnode, set)? else { return Ok(0) };
        let slot = usize::try_from(state.num_leafs).map_err(|_| Error::Malformed("negative leaf count with a headnode"))?;
        *state.leafnums.get_mut(slot).ok_or(Error::Malformed("leaf count past the leaf slots"))? = leaf as i16;
        state.num_leafs = (state.num_leafs + 1) % MAX_ENT_LEAFS as i32;
        Ok(2)
    }

    /// `Mod_HeadnodeVisible`: the first leaf below `node`, depth-first with child 0 first, that is not solid and
    /// whose cluster is in `set`; its cluster.
    fn headnode_visible(&self, bsp: &Bsp, node: i32, set: &[u8]) -> Result<Option<i32>, Error> {
        let start = usize::try_from(node).map_err(|_| Error::Malformed("negative headnode"))?;
        let mut stack = vec![Child::Node(csrs_bsp::NodeId(start as u32))];
        let mut budget = self.step_budget(bsp);
        while let Some(c) = stack.pop() {
            budget = budget.checked_sub(1).ok_or(Error::Malformed("node walk does not end"))?;
            match c {
                Child::Leaf(l) => {
                    let contents = self.contents.get(l.index()).copied().ok_or(Error::Malformed("leaf index out of range"))?;
                    if contents == CONTENTS_SOLID {
                        continue;
                    }
                    let cluster = self.cluster(l.index());
                    if visible(set, cluster) {
                        return Ok(Some(cluster));
                    }
                }
                Child::Node(id) => {
                    let n = bsp.nodes.get(id.index()).ok_or(Error::Malformed("node index out of range"))?;
                    stack.push(n.children[1]);
                    stack.push(n.children[0]);
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compression_round_trips_for_the_bytes_read_back() {
        // The PAS is stored compressed and read back with `visbytes` bytes (rows are `rowbytes` long): the round trip
        // must give the row back, also with runs longer than 255 and a zero tail.
        let mut x = 0x1234_5678u32;
        for len in [1usize, 3, 4, 7, 64, 300, 1024] {
            for density in [0u32, 1, 8, 64, 255] {
                let row: Vec<u8> = (0..len)
                    .map(|_| {
                        x ^= x << 13;
                        x ^= x >> 17;
                        x ^= x << 5;
                        if x % 256 < density { (x >> 8) as u8 | 1 } else { 0 }
                    })
                    .collect();
                let c = compress(&row);
                for take in [len, len.saturating_sub(3).max(1)] {
                    let mut out = vec![0xAAu8; take];
                    decompress(&mut out, &c, Some(0));
                    assert_eq!(out, row[..take], "len {len} density {density} take {take}");
                }
            }
        }
        let zeros = vec![0u8; 600];
        assert_eq!(compress(&zeros), vec![0, 255, 0, 255, 0, 90]);
    }

    #[test]
    fn decompress_follows_the_engine_on_edges() {
        let mut out = [0x55u8; 4];
        decompress(&mut out, &[], None);
        assert_eq!(out, [0xFF; 4]);
        // A run longer than the rest of the row is clipped; a zero count advances without writing.
        let mut out = [0x55u8; 4];
        decompress(&mut out, &[7, 0, 0, 0, 200, 9], Some(0));
        assert_eq!(out, [7, 0, 0, 0]);
        // Past the end of the data (invalid map): the rest is zero.
        let mut out = [0x55u8; 4];
        decompress(&mut out, &[3], Some(0));
        assert_eq!(out, [3, 0, 0, 0]);
    }

    #[test]
    fn checkvisbit_ignores_negative_clusters() {
        assert!(!visible(&[0xFF], -1));
        assert!(visible(&[0x80], 7));
        assert!(!visible(&[0x80], 8));
    }
}
