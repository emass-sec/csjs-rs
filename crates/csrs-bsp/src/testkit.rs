// SPDX-License-Identifier: GPL-3.0-or-later
//! Synthetic version 30 BSP files, for tests (feature `testkit`). The builder writes the lumps as given, with
//! no checks, so tests can also build broken files.

use crate::math::Vec3;
use crate::{Lump, PlayerHulls};

#[derive(Clone, Debug, Default)]
pub struct DNode {
    pub plane: i32,
    pub children: [i16; 2],
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub firstface: u16,
    pub numfaces: u16,
}

#[derive(Clone, Debug, Default)]
pub struct DLeaf {
    pub contents: i32,
    pub visofs: i32,
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub firstmark: u16,
    pub nummarks: u16,
    pub ambient: [u8; 4],
}

#[derive(Clone, Debug, Default)]
pub struct DFace {
    pub plane: u16,
    pub side: i16,
    pub firstedge: i32,
    pub numedges: i16,
    pub texinfo: i16,
    pub styles: [u8; 4],
    pub lightofs: i32,
}

#[derive(Clone, Debug, Default)]
pub struct DModel {
    pub mins: Vec3,
    pub maxs: Vec3,
    pub origin: Vec3,
    pub headnode: [i32; 4],
    pub visleafs: i32,
    pub firstface: i32,
    pub numfaces: i32,
}

#[derive(Clone, Debug, Default)]
pub struct DTexInfo {
    pub vecs: [[f32; 4]; 2],
    pub miptex: i32,
    pub flags: i16,
}

/// A texture entry: `None` writes the offset -1 (no data).
pub type DTexture = Option<([u8; 16], u32, u32)>;

pub fn name16(s: &str) -> [u8; 16] {
    let mut n = [0u8; 16];
    n[..s.len().min(16)].copy_from_slice(&s.as_bytes()[..s.len().min(16)]);
    n
}

#[derive(Clone, Debug, Default)]
pub struct Builder {
    pub version: i32,
    pub entities: Vec<u8>,
    /// normal, dist, type
    pub planes: Vec<(Vec3, f32, i32)>,
    pub textures: Vec<DTexture>,
    pub vertexes: Vec<Vec3>,
    pub visibility: Vec<u8>,
    pub nodes: Vec<DNode>,
    pub texinfo: Vec<DTexInfo>,
    pub faces: Vec<DFace>,
    pub lighting: Vec<u8>,
    /// planenum, children (raw 16 bits)
    pub clipnodes: Vec<(i32, [i16; 2])>,
    pub leafs: Vec<DLeaf>,
    pub marksurfaces: Vec<u16>,
    pub edges: Vec<[u16; 2]>,
    pub surfedges: Vec<i32>,
    pub models: Vec<DModel>,
    /// Swap the entity and plane directory entries, as Blue Shift's maps do.
    pub blue_shift: bool,
}

/// The player hulls after ReGameDLL's `GetHullBounds` (`dlls/client.cpp:5375-5402`, sizes from `dlls/util.h`): it
/// sets hulls 0-2 (the ducked hull reaches z = 32, not the engine default 18) and declines hull 3, which keeps the
/// engine's default (`pm_trace.c:29-45`). Hull 2, the point hull, is empty.
pub const CS_HULLS: PlayerHulls = PlayerHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 32.0], [0.0; 3], [32.0, 32.0, 32.0]],
};

impl Builder {
    /// A small but complete world: a 128-unit floor square at z = 0 seen from above, split by one node into
    /// solid below and empty above, with a hull-1 clip node, a face with light, and one inline model (`*1`,
    /// a 2-unit cube's top face) named by a `func_door` entity with an origin.
    pub fn minimal() -> Builder {
        let mut b = Builder { version: 30, ..Builder::default() };
        b.entities = b"{\n\"classname\" \"worldspawn\"\n\"wad\" \"\\\\halflife.wad\"\n}\n{\n\"classname\" \"func_door\"\n\"model\" \"*1\"\n\"origin\" \"8 16 -4\"\n}\n\0".to_vec();
        b.planes = vec![([0.0, 0.0, 1.0], 0.0, 2), ([0.0, 0.0, 1.0], 1.0, 2), ([-1.0, 0.0, 0.0], 0.0, 3)];
        b.textures = vec![Some((name16("Floor_A"), 64, 64)), Some((name16("!waterblue"), 32, 32))];
        b.vertexes = vec![[0.0, 0.0, 0.0], [128.0, 0.0, 0.0], [128.0, 128.0, 0.0], [0.0, 128.0, 0.0], [0.0, 0.0, 1.0], [2.0, 0.0, 1.0], [2.0, 2.0, 1.0], [0.0, 2.0, 1.0]];
        // Edge 0 is unused, as compilers leave it.
        b.edges = vec![[0, 0], [0, 1], [1, 2], [2, 3], [3, 0], [4, 5], [5, 6], [6, 7], [7, 4]];
        b.surfedges = vec![1, 2, 3, 4, 5, 6, 7, 8];
        b.texinfo = vec![
            DTexInfo { vecs: [[1.0, 0.0, 0.0, 0.0], [0.0, -1.0, 0.0, 0.0]], miptex: 0, flags: 0 },
            DTexInfo { vecs: [[1.0, 0.0, 0.0, 0.0], [0.0, -1.0, 0.0, 0.0]], miptex: 1, flags: 1 },
        ];
        b.faces = vec![
            DFace { plane: 0, side: 0, firstedge: 0, numedges: 4, texinfo: 0, styles: [0, 255, 255, 255], lightofs: 0 },
            DFace { plane: 1, side: 0, firstedge: 4, numedges: 4, texinfo: 1, styles: [255; 4], lightofs: -1 },
        ];
        // 9 x 9 samples x 3 bytes for the floor's single style.
        b.lighting = vec![0x80; 9 * 9 * 3];
        b.nodes = vec![
            DNode { plane: 0, children: [-2, -1], mins: [0, 0, -16], maxs: [128, 128, 16], firstface: 0, numfaces: 1 },
            DNode { plane: 1, children: [-4, -3], mins: [0, 0, 0], maxs: [2, 2, 1], firstface: 1, numfaces: 1 },
        ];
        b.leafs = vec![
            DLeaf { contents: -2, visofs: -1, ..DLeaf::default() },
            DLeaf { contents: -1, visofs: 0, mins: [0, 0, 0], maxs: [128, 128, 16], firstmark: 0, nummarks: 1, ambient: [0, 0, 0, 0] },
            DLeaf { contents: -2, visofs: -1, ..DLeaf::default() },
            DLeaf { contents: -3, visofs: -1, mins: [0, 0, 0], maxs: [2, 2, 1], firstmark: 1, nummarks: 1, ..DLeaf::default() },
        ];
        b.marksurfaces = vec![0, 1];
        // One visible cluster: row "all visible".
        b.visibility = vec![0x01];
        b.clipnodes = vec![(0, [-1, -2]), (1, [-1, -2])];
        b.models = vec![
            DModel { mins: [0.0, 0.0, -16.0], maxs: [128.0, 128.0, 16.0], origin: [0.0; 3], headnode: [0, 0, 0, 0], visleafs: 1, firstface: 0, numfaces: 1 },
            DModel { mins: [0.0, 0.0, 0.0], maxs: [2.0, 2.0, 1.0], origin: [0.0; 3], headnode: [1, 1, 1, 1], visleafs: 0, firstface: 1, numfaces: 1 },
        ];
        b
    }

    fn lump(&self, l: Lump) -> Vec<u8> {
        let mut o = Vec::new();
        let f = |o: &mut Vec<u8>, x: f32| o.extend_from_slice(&x.to_le_bytes());
        let i = |o: &mut Vec<u8>, x: i32| o.extend_from_slice(&x.to_le_bytes());
        let h = |o: &mut Vec<u8>, x: i16| o.extend_from_slice(&x.to_le_bytes());
        let u = |o: &mut Vec<u8>, x: u16| o.extend_from_slice(&x.to_le_bytes());
        match l {
            Lump::Entities => o.extend_from_slice(&self.entities),
            Lump::Planes => self.planes.iter().for_each(|(n, d, t)| {
                n.iter().for_each(|&x| f(&mut o, x));
                f(&mut o, *d);
                i(&mut o, *t);
            }),
            Lump::Textures => {
                if !self.textures.is_empty() {
                    i(&mut o, self.textures.len() as i32);
                    let mut at = 4 + 4 * self.textures.len() as i32;
                    for t in &self.textures {
                        i(&mut o, if t.is_some() { at } else { -1 });
                        if t.is_some() {
                            at += 40;
                        }
                    }
                    for (name, w, hgt) in self.textures.iter().flatten() {
                        o.extend_from_slice(name);
                        o.extend_from_slice(&w.to_le_bytes());
                        o.extend_from_slice(&hgt.to_le_bytes());
                        o.extend_from_slice(&[0; 16]); // no pixels: the offsets stay 0
                    }
                }
            }
            Lump::Vertexes => self.vertexes.iter().flatten().for_each(|&x| f(&mut o, x)),
            Lump::Visibility => o.extend_from_slice(&self.visibility),
            Lump::Nodes => self.nodes.iter().for_each(|n| {
                i(&mut o, n.plane);
                n.children.iter().chain(&n.mins).chain(&n.maxs).for_each(|&x| h(&mut o, x));
                u(&mut o, n.firstface);
                u(&mut o, n.numfaces);
            }),
            Lump::TexInfo => self.texinfo.iter().for_each(|t| {
                t.vecs.iter().flatten().for_each(|&x| f(&mut o, x));
                i(&mut o, t.miptex);
                h(&mut o, t.flags);
                h(&mut o, -1);
            }),
            Lump::Faces => self.faces.iter().for_each(|s| {
                u(&mut o, s.plane);
                h(&mut o, s.side);
                i(&mut o, s.firstedge);
                h(&mut o, s.numedges);
                h(&mut o, s.texinfo);
                o.extend_from_slice(&s.styles);
                i(&mut o, s.lightofs);
            }),
            Lump::Lighting => o.extend_from_slice(&self.lighting),
            Lump::ClipNodes => self.clipnodes.iter().for_each(|(p, c)| {
                i(&mut o, *p);
                c.iter().for_each(|&x| h(&mut o, x));
            }),
            Lump::Leafs => self.leafs.iter().for_each(|l| {
                i(&mut o, l.contents);
                i(&mut o, l.visofs);
                l.mins.iter().chain(&l.maxs).for_each(|&x| h(&mut o, x));
                u(&mut o, l.firstmark);
                u(&mut o, l.nummarks);
                o.extend_from_slice(&l.ambient);
            }),
            Lump::MarkSurfaces => self.marksurfaces.iter().for_each(|&m| u(&mut o, m)),
            Lump::Edges => self.edges.iter().flatten().for_each(|&x| u(&mut o, x)),
            Lump::SurfEdges => self.surfedges.iter().for_each(|&x| i(&mut o, x)),
            Lump::Models => self.models.iter().for_each(|m| {
                m.mins.iter().chain(&m.maxs).chain(&m.origin).for_each(|&x| f(&mut o, x));
                m.headnode.iter().for_each(|&x| i(&mut o, x));
                i(&mut o, m.visleafs);
                i(&mut o, m.firstface);
                i(&mut o, m.numfaces);
            }),
        }
        o
    }

    /// The file: header, then the lumps in directory order, each 4-byte aligned. An empty lump gets its
    /// position and length 0.
    pub fn bytes(&self) -> Vec<u8> {
        const ALL: [Lump; 15] = [
            Lump::Entities,
            Lump::Planes,
            Lump::Textures,
            Lump::Vertexes,
            Lump::Visibility,
            Lump::Nodes,
            Lump::TexInfo,
            Lump::Faces,
            Lump::Lighting,
            Lump::ClipNodes,
            Lump::Leafs,
            Lump::MarkSurfaces,
            Lump::Edges,
            Lump::SurfEdges,
            Lump::Models,
        ];
        let mut out = vec![0u8; crate::raw::HEADER_SIZE];
        out[..4].copy_from_slice(&self.version.to_le_bytes());
        for l in ALL {
            while out.len() % 4 != 0 {
                out.push(0);
            }
            let data = self.lump(l);
            let mut slot = l as usize;
            if self.blue_shift && slot < 2 {
                slot = 1 - slot;
            }
            let at = 4 + slot * 8;
            let pos = out.len() as i32;
            out[at..at + 4].copy_from_slice(&pos.to_le_bytes());
            out[at + 4..at + 8].copy_from_slice(&(data.len() as i32).to_le_bytes());
            out.extend_from_slice(&data);
        }
        out
    }
}

/// Sets a directory entry of finished bytes, to build broken files.
pub fn set_directory(file: &mut [u8], lump: usize, ofs: i32, len: i32) {
    file[4 + lump * 8..8 + lump * 8].copy_from_slice(&ofs.to_le_bytes());
    file[8 + lump * 8..12 + lump * 8].copy_from_slice(&len.to_le_bytes());
}
