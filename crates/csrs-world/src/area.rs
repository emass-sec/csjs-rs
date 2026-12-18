// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's area tree (`sv_world.c:401-693`): a fixed binary subdivision of the world's bounds, four levels
//! deep (`AREA_DEPTH`, 31 nodes of `AREA_NODES` = 32), where every linked entity hangs in the list of the
//! deepest node whose box holds it whole. Traces walk it to find candidate entities.
//!
//! **Order is behaviour.** The engine appends an entity at the tail of its node's list each time it is linked
//! (`InsertLinkBefore` before the list head, `:393-399`), and relinking first unlinks: so a list is in the
//! order of each entity's latest link. A trace that hits two entities equally (both start solid, or equal
//! fractions) answers with the later or the earlier one by that order. This module keeps the lists as the
//! engine does; it has no other source of order.

use crate::math::Vec3;

/// `AREA_DEPTH` (`engine/common/world.h:30`).
pub const AREA_DEPTH: u32 = 4;
/// `AREA_NODES` (`:29`): the engine's array size (31 are used).
pub const AREA_NODES: usize = 32;

/// Which list of a node an entity hangs in (`SV_LinkEdict`, `:681-685`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Trigger = 0,
    Solid = 1,
    Portal = 2,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AreaNode {
    /// -1 for a leaf, else 0 (x) or 1 (y).
    pub axis: i32,
    pub dist: f32,
    /// Node indices; meaningless for a leaf.
    pub children: [usize; 2],
    /// Edict numbers per [`List`], in link order.
    pub lists: [Vec<u32>; 3],
}

/// The tree plus where each entity hangs (by edict number).
#[derive(Clone, Debug, Default)]
pub struct AreaTree {
    pub nodes: Vec<AreaNode>,
    links: Vec<Option<(usize, List)>>,
}

impl AreaTree {
    /// `SV_ClearWorld` + `SV_CreateAreaNode` (`:419-477`) over the world model's bounds.
    pub fn new(mins: Vec3, maxs: Vec3) -> AreaTree {
        let mut t = AreaTree::default();
        t.create(0, mins, maxs);
        t
    }

    fn create(&mut self, depth: u32, mins: Vec3, maxs: Vec3) -> usize {
        let me = self.nodes.len();
        self.nodes.push(AreaNode::default());
        if depth == AREA_DEPTH {
            self.nodes[me].axis = -1;
            return me;
        }
        let size = [maxs[0] - mins[0], maxs[1] - mins[1], maxs[2] - mins[2]];
        let axis = if size[0] > size[1] { 0 } else { 1 };
        let dist = 0.5 * (maxs[axis] + mins[axis]);
        let (mins1, mut mins2, mut maxs1, maxs2) = (mins, mins, maxs, maxs);
        maxs1[axis] = dist;
        mins2[axis] = dist;
        let c0 = self.create(depth + 1, mins2, maxs2);
        let c1 = self.create(depth + 1, mins1, maxs1);
        let n = &mut self.nodes[me];
        n.axis = axis as i32;
        n.dist = dist;
        n.children = [c0, c1];
        me
    }

    /// Where an entity hangs, if it is linked.
    pub fn link_of(&self, ent: u32) -> Option<(usize, List)> {
        self.links.get(ent as usize).copied().flatten()
    }

    /// `SV_UnlinkEdict` (`:484-492`).
    pub fn unlink(&mut self, ent: u32) {
        if let Some((node, list)) = self.links.get_mut(ent as usize).and_then(Option::take) {
            let l = &mut self.nodes[node].lists[list as usize];
            if let Some(i) = l.iter().position(|&e| e == ent) {
                l.remove(i);
            }
        }
    }

    /// The area part of `SV_LinkEdict` (`:667-685`): unlink, then append to the list of the first node the
    /// box crosses (or the leaf that holds it).
    pub fn link(&mut self, ent: u32, absmin: Vec3, absmax: Vec3, list: List) {
        self.unlink(ent);
        let mut node = 0;
        loop {
            let n = &self.nodes[node];
            if n.axis == -1 {
                break;
            }
            let a = n.axis as usize;
            if absmin[a] > n.dist {
                node = n.children[0];
            } else if absmax[a] < n.dist {
                node = n.children[1];
            } else {
                break; // crosses the node
            }
        }
        self.nodes[node].lists[list as usize].push(ent);
        let i = ent as usize;
        if self.links.len() <= i {
            self.links.resize(i + 1, None);
        }
        self.links[i] = Some((node, list));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_shape_and_link_order() {
        let mut t = AreaTree::new([-100.0, -50.0, -10.0], [100.0, 50.0, 10.0]);
        assert_eq!(t.nodes.len(), 31);
        assert_eq!((t.nodes[0].axis, t.nodes[0].dist), (0, 0.0));
        // children[0] is the upper half, created first.
        assert_eq!(t.nodes[0].children, [1, 16]);
        // The upper half is 100 x 100: `size[0] > size[1]` is false, so it splits y.
        assert_eq!((t.nodes[1].axis, t.nodes[1].dist), (1, 0.0));
        // A box across x = 0 stays at the root; one wholly above goes down child 0.
        t.link(5, [-1.0, 0.0, 0.0], [1.0, 1.0, 1.0], List::Solid);
        t.link(6, [60.0, 10.0, 0.0], [70.0, 20.0, 1.0], List::Solid);
        t.link(7, [-1.0, 0.0, 0.0], [1.0, 1.0, 1.0], List::Solid);
        assert_eq!(t.nodes[0].lists[1], vec![5, 7]);
        // Relinking moves an entity to the tail.
        t.link(5, [-1.0, 0.0, 0.0], [1.0, 1.0, 1.0], List::Solid);
        assert_eq!(t.nodes[0].lists[1], vec![7, 5]);
        assert_ne!(t.link_of(6).unwrap().0, 0);
        t.unlink(7);
        assert_eq!(t.nodes[0].lists[1], vec![5]);
        assert_eq!(t.link_of(7), None);
    }
}
