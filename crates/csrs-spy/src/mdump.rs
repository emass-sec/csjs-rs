// SPDX-License-Identifier: GPL-3.0-or-later
//! Format `CSRSMD01`: the brush models the engine loaded for a map, as they sit in its memory after loading
//! (S4 task 3a, the oracle for `csrs-bsp`). Written by `ffi_mdump.rs` inside the SSE2 engine; read here.
//!
//! The engine's pointers are replaced by indices into the world model's arrays (`-1` for null), so the file
//! is stable across processes. Floats are kept as their bits. A model that shares an array with the world (the
//! inline models `*n` share all of them, `Mod_SetupSubmodels`, `mod_bmodel.c:2192-2201`) says so in
//! [`Model::shared`]; only the world's arrays are written.
//!
//! Layout: the magic, then chunks `tag (4 bytes) | length (u32) | payload`, little-endian:
//! `INFO` (text lines `key=value`), one `MODL` per brush model, then the world's arrays `SUBM`, `PLAN`, `NODE`,
//! `LEAF`, `CLP1` (hull 1 clip nodes, shared by hulls 1-3), `CLP0` (hull 0, built from the nodes), `SURF`,
//! `TINF`, `TEXT`, `VERT`, `EDGE`, `SEDG`, `MARK`, `VISD`, `ENTS`, and the server's area tree `AREA` (from
//! `pfnGetHeadnode`, built by `SV_CreateAreaNode`, `sv_world.c:419-453`). Each array chunk is a count (u32) and the
//! records, field by field in the order of the structs below.

pub const MAGIC: &[u8; 8] = b"CSRSMD01";
pub const FILE: &str = "models.bin";

/// Bits of [`Model::shared`]: this model's array pointer equals the world's.
pub mod shared {
    pub const SUBMODELS: u32 = 1 << 0;
    pub const PLANES: u32 = 1 << 1;
    pub const LEAFS: u32 = 1 << 2;
    pub const VERTEXES: u32 = 1 << 3;
    pub const EDGES: u32 = 1 << 4;
    pub const NODES: u32 = 1 << 5;
    pub const TEXINFO: u32 = 1 << 6;
    pub const SURFACES: u32 = 1 << 7;
    pub const SURFEDGES: u32 = 1 << 8;
    pub const CLIPNODES: u32 = 1 << 9;
    pub const MARKSURFACES: u32 = 1 << 10;
    pub const TEXTURES: u32 = 1 << 11;
    pub const VISDATA: u32 = 1 << 12;
    pub const LIGHTDATA: u32 = 1 << 13;
    pub const ENTITIES: u32 = 1 << 14;
    pub const ALL: u32 = (1 << 15) - 1;
}

/// Where a hull's clip-node array points.
pub mod clip {
    pub const NULL: i32 = -1;
    /// The world's hull 0 array (built from the nodes).
    pub const WORLD_HULL0: i32 = 0;
    /// The world's hull 1 array (the clip-node lump), which hulls 1-3 of every model share.
    pub const WORLD_HULL1: i32 = 1;
    /// Anything else (not expected for a version 30 map).
    pub const OTHER: i32 = 2;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hull {
    /// [`clip`] value.
    pub clipnodes: i32,
    /// 1 if the hull's planes are the world's, 0 if null, 2 otherwise.
    pub planes: i32,
    pub firstclipnode: i32,
    pub lastclipnode: i32,
    pub clip_mins: [f32; 3],
    pub clip_maxs: [f32; 3],
}

/// One `model_t` of type `mod_brush`, by model index (1 is the world, `*n` is n + 1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub index: i32,
    pub name: Vec<u8>,
    pub kind: i32,
    pub flags: i32,
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub radius: f32,
    pub firstmodelsurface: i32,
    pub nummodelsurfaces: i32,
    /// `numsubmodels`, `numplanes`, `numleafs`, `numvertexes`, `numedges`, `numnodes`, `numtexinfo`,
    /// `numsurfaces`, `numsurfedges`, `numclipnodes`, `nummarksurfaces`, `numtextures`, in that order.
    pub counts: [i32; 12],
    /// [`shared`] bits.
    pub shared: u32,
    /// Bits for the arrays that are not null, same numbering as [`shared`].
    pub present: u32,
    pub hulls: [Hull; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubModel {
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub origin: [f32; 3],
    pub headnode: [i32; 4],
    pub visleafs: i32,
    pub firstface: i32,
    pub numfaces: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plane {
    pub normal: [f32; 3],
    pub dist: f32,
    pub kind: u8,
    pub signbits: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub contents: i32,
    pub minmaxs: [f32; 6],
    /// Node index, -1 for none.
    pub parent: i32,
    pub plane: i32,
    /// `>= 0`: a node; `< 0`: leaf `-1 - c`.
    pub children: [i32; 2],
    pub firstsurface: u16,
    pub numsurfaces: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leaf {
    pub contents: i32,
    pub minmaxs: [f32; 6],
    pub parent: i32,
    /// Offset into the world's visibility data, -1 for null.
    pub vis: i32,
    /// Index into the world's mark-surface array.
    pub firstmarksurface: i32,
    pub nummarksurfaces: i32,
    pub cluster: i32,
    pub ambient: [u8; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipNode {
    pub planenum: i32,
    pub children: [i16; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bevel {
    pub contents: i32,
    pub origin: [f32; 3],
    pub radius: f32,
    pub edges: Vec<Plane>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub plane: i32,
    pub flags: i32,
    pub firstedge: i32,
    pub numedges: i32,
    pub texturemins: [i16; 2],
    pub extents: [i16; 2],
    pub texinfo: i32,
    pub styles: [u8; 4],
    /// Offset of the surface's light samples into the world's light data, -1 for null.
    pub samples: i32,
    /// The surface's extra data (`mextrasurf_t`): bounds and their centre.
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub origin: [f32; 3],
    pub bevel: Option<Bevel>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TexInfo {
    pub vecs: [f32; 8],
    /// Index into the world's texture array, -1 for null.
    pub texture: i32,
    pub flags: i32,
    pub has_faceinfo: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Texture {
    pub name: [u8; 16],
    pub width: u32,
    pub height: u32,
    pub anim_total: i32,
    pub anim_min: i32,
    pub anim_max: i32,
    /// Texture indices, -1 for null.
    pub anim_next: i32,
    pub alternate_anims: i32,
}

/// One node of the server's area tree (`areanode_t`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AreaNode {
    /// 0 or 1, -1 for a leaf.
    pub axis: i32,
    pub dist: f32,
    /// Indices into the tree, -1 for null.
    pub children: [i32; 2],
}

/// The world model's arrays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub submodels: Vec<SubModel>,
    pub planes: Vec<Plane>,
    pub nodes: Vec<Node>,
    /// Leaf 0 up to the highest leaf any node refers to.
    pub leafs: Vec<Leaf>,
    pub clipnodes1: Vec<ClipNode>,
    pub clipnodes0: Vec<ClipNode>,
    pub surfaces: Vec<Surface>,
    pub texinfo: Vec<TexInfo>,
    /// `None` for a null texture pointer.
    pub textures: Vec<Option<Texture>>,
    pub vertexes: Vec<[f32; 3]>,
    pub edges: Vec<[u16; 2]>,
    pub surfedges: Vec<i32>,
    /// Surface indices.
    pub marksurfaces: Vec<i32>,
    /// The visibility data the leafs' rows cover, from offset 0 to the end of the last row.
    pub visdata: Vec<u8>,
    /// The entity text without its terminating zero.
    pub entities: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dump {
    pub info: Vec<(String, String)>,
    pub models: Vec<Model>,
    pub world: World,
    /// All `AREA_NODES` (32) entries of the engine's array, used or not.
    pub areanodes: Vec<AreaNode>,
}

// ---- encoding ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn i(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f(&mut self, v: f32) {
        self.u(v.to_bits());
    }
    fn v(&mut self, v: &[f32]) {
        v.iter().for_each(|&x| self.f(x));
    }
    fn h(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn b(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
}

struct R<'a>(&'a [u8]);

#[derive(Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.0.len() < n {
            return Err(Error(format!("truncated: {n} bytes wanted, {} left", self.0.len())));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i(&mut self) -> Result<i32, Error> {
        Ok(self.u()? as i32)
    }
    fn f(&mut self) -> Result<f32, Error> {
        Ok(f32::from_bits(self.u()?))
    }
    fn v<const N: usize>(&mut self) -> Result<[f32; N], Error> {
        let mut a = [0.0; N];
        for x in &mut a {
            *x = self.f()?;
        }
        Ok(a)
    }
    fn h(&mut self) -> Result<i16, Error> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn b<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().unwrap())
    }
}

fn put_plane(w: &mut W, p: &Plane) {
    w.v(&p.normal);
    w.f(p.dist);
    w.b(&[p.kind, p.signbits]);
}

fn get_plane(r: &mut R) -> Result<Plane, Error> {
    let normal = r.v()?;
    let dist = r.f()?;
    let [kind, signbits] = r.b()?;
    Ok(Plane { normal, dist, kind, signbits })
}

fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: W) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(payload.0.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload.0);
}

fn array<T>(out: &mut Vec<u8>, tag: &[u8; 4], items: &[T], put: impl Fn(&mut W, &T)) {
    let mut w = W::default();
    w.u(items.len() as u32);
    items.iter().for_each(|x| put(&mut w, x));
    chunk(out, tag, w);
}

fn get_array<T>(r: &mut R, get: impl Fn(&mut R) -> Result<T, Error>) -> Result<Vec<T>, Error> {
    let n = r.u()? as usize;
    // Every record is at least one byte, so a count beyond the payload is a damaged file.
    if n > r.0.len() {
        return Err(Error(format!("count {n} exceeds the chunk")));
    }
    (0..n).map(|_| get(r)).collect()
}

impl Dump {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let mut w = W::default();
        for (k, v) in &self.info {
            w.b(format!("{k}={v}\n").as_bytes());
        }
        chunk(&mut out, b"INFO", w);
        for m in &self.models {
            let mut w = W::default();
            w.i(m.index);
            w.u(m.name.len() as u32);
            w.b(&m.name);
            w.i(m.kind);
            w.i(m.flags);
            w.v(&m.mins);
            w.v(&m.maxs);
            w.f(m.radius);
            w.i(m.firstmodelsurface);
            w.i(m.nummodelsurfaces);
            m.counts.iter().for_each(|&c| w.i(c));
            w.u(m.shared);
            w.u(m.present);
            for h in &m.hulls {
                w.i(h.clipnodes);
                w.i(h.planes);
                w.i(h.firstclipnode);
                w.i(h.lastclipnode);
                w.v(&h.clip_mins);
                w.v(&h.clip_maxs);
            }
            chunk(&mut out, b"MODL", w);
        }
        let x = &self.world;
        array(&mut out, b"SUBM", &x.submodels, |w, s| {
            w.v(&s.mins);
            w.v(&s.maxs);
            w.v(&s.origin);
            s.headnode.iter().for_each(|&h| w.i(h));
            w.i(s.visleafs);
            w.i(s.firstface);
            w.i(s.numfaces);
        });
        array(&mut out, b"PLAN", &x.planes, put_plane);
        array(&mut out, b"NODE", &x.nodes, |w, n| {
            w.i(n.contents);
            w.v(&n.minmaxs);
            w.i(n.parent);
            w.i(n.plane);
            w.i(n.children[0]);
            w.i(n.children[1]);
            w.u(u32::from(n.firstsurface) | u32::from(n.numsurfaces) << 16);
        });
        array(&mut out, b"LEAF", &x.leafs, |w, l| {
            w.i(l.contents);
            w.v(&l.minmaxs);
            w.i(l.parent);
            w.i(l.vis);
            w.i(l.firstmarksurface);
            w.i(l.nummarksurfaces);
            w.i(l.cluster);
            w.b(&l.ambient);
        });
        let clip = |w: &mut W, c: &ClipNode| {
            w.i(c.planenum);
            w.h(c.children[0]);
            w.h(c.children[1]);
        };
        array(&mut out, b"CLP1", &x.clipnodes1, clip);
        array(&mut out, b"CLP0", &x.clipnodes0, clip);
        array(&mut out, b"SURF", &x.surfaces, |w, s| {
            w.i(s.plane);
            w.i(s.flags);
            w.i(s.firstedge);
            w.i(s.numedges);
            s.texturemins.iter().chain(&s.extents).for_each(|&v| w.h(v));
            w.i(s.texinfo);
            w.b(&s.styles);
            w.i(s.samples);
            w.v(&s.mins);
            w.v(&s.maxs);
            w.v(&s.origin);
            match &s.bevel {
                None => w.i(-1),
                Some(b) => {
                    w.i(b.edges.len() as i32);
                    w.i(b.contents);
                    w.v(&b.origin);
                    w.f(b.radius);
                    b.edges.iter().for_each(|p| put_plane(w, p));
                }
            }
        });
        array(&mut out, b"TINF", &x.texinfo, |w, t| {
            w.v(&t.vecs);
            w.i(t.texture);
            w.i(t.flags);
            w.u(u32::from(t.has_faceinfo));
        });
        array(&mut out, b"TEXT", &x.textures, |w, t| match t {
            None => w.i(0),
            Some(t) => {
                w.i(1);
                w.b(&t.name);
                w.u(t.width);
                w.u(t.height);
                w.i(t.anim_total);
                w.i(t.anim_min);
                w.i(t.anim_max);
                w.i(t.anim_next);
                w.i(t.alternate_anims);
            }
        });
        array(&mut out, b"VERT", &x.vertexes, |w, v| w.v(v));
        array(&mut out, b"EDGE", &x.edges, |w, e| w.u(u32::from(e[0]) | u32::from(e[1]) << 16));
        array(&mut out, b"SEDG", &x.surfedges, |w, &e| w.i(e));
        array(&mut out, b"MARK", &x.marksurfaces, |w, &m| w.i(m));
        array(&mut out, b"VISD", &x.visdata, |w, &b| w.b(&[b]));
        array(&mut out, b"ENTS", &x.entities, |w, &b| w.b(&[b]));
        array(&mut out, b"AREA", &self.areanodes, |w, a| {
            w.i(a.axis);
            w.f(a.dist);
            w.i(a.children[0]);
            w.i(a.children[1]);
        });
        out
    }

    pub fn read(bytes: &[u8]) -> Result<Dump, Error> {
        let rest = bytes.strip_prefix(MAGIC.as_slice()).ok_or_else(|| Error("not a CSRSMD01 file".into()))?;
        let mut r = R(rest);
        let mut d = Dump::default();
        let mut seen = (false, false);
        while !r.0.is_empty() {
            let tag: [u8; 4] = r.b()?;
            seen.0 |= &tag == b"INFO";
            seen.1 |= &tag == b"AREA";
            let len = r.u()? as usize;
            let mut c = R(r.take(len)?);
            let x = &mut d.world;
            match &tag {
                b"INFO" => {
                    for line in String::from_utf8_lossy(c.0).lines() {
                        let (k, v) = line.split_once('=').unwrap_or((line, ""));
                        d.info.push((k.to_string(), v.to_string()));
                    }
                }
                b"MODL" => {
                    let index = c.i()?;
                    let n = c.u()? as usize;
                    let name = c.take(n)?.to_vec();
                    let mut m = Model { index, name, kind: c.i()?, flags: c.i()?, mins: c.v()?, maxs: c.v()?, radius: c.f()?, ..Model::default() };
                    m.firstmodelsurface = c.i()?;
                    m.nummodelsurfaces = c.i()?;
                    for k in &mut m.counts {
                        *k = c.i()?;
                    }
                    m.shared = c.u()?;
                    m.present = c.u()?;
                    for h in &mut m.hulls {
                        *h = Hull { clipnodes: c.i()?, planes: c.i()?, firstclipnode: c.i()?, lastclipnode: c.i()?, clip_mins: c.v()?, clip_maxs: c.v()? };
                    }
                    d.models.push(m);
                }
                b"SUBM" => {
                    x.submodels = get_array(&mut c, |r| {
                        Ok(SubModel {
                            mins: r.v()?,
                            maxs: r.v()?,
                            origin: r.v()?,
                            headnode: [r.i()?, r.i()?, r.i()?, r.i()?],
                            visleafs: r.i()?,
                            firstface: r.i()?,
                            numfaces: r.i()?,
                        })
                    })?
                }
                b"PLAN" => x.planes = get_array(&mut c, get_plane)?,
                b"NODE" => {
                    x.nodes = get_array(&mut c, |r| {
                        let (contents, minmaxs, parent, plane, children) = (r.i()?, r.v()?, r.i()?, r.i()?, [r.i()?, r.i()?]);
                        let s = r.u()?;
                        Ok(Node { contents, minmaxs, parent, plane, children, firstsurface: s as u16, numsurfaces: (s >> 16) as u16 })
                    })?
                }
                b"LEAF" => {
                    x.leafs = get_array(&mut c, |r| {
                        Ok(Leaf {
                            contents: r.i()?,
                            minmaxs: r.v()?,
                            parent: r.i()?,
                            vis: r.i()?,
                            firstmarksurface: r.i()?,
                            nummarksurfaces: r.i()?,
                            cluster: r.i()?,
                            ambient: r.b()?,
                        })
                    })?
                }
                b"CLP1" | b"CLP0" => {
                    let v = get_array(&mut c, |r| Ok(ClipNode { planenum: r.i()?, children: [r.h()?, r.h()?] }))?;
                    if &tag == b"CLP1" {
                        x.clipnodes1 = v;
                    } else {
                        x.clipnodes0 = v;
                    }
                }
                b"SURF" => {
                    x.surfaces = get_array(&mut c, |r| {
                        let mut s = Surface { plane: r.i()?, flags: r.i()?, firstedge: r.i()?, numedges: r.i()?, ..Surface::default() };
                        s.texturemins = [r.h()?, r.h()?];
                        s.extents = [r.h()?, r.h()?];
                        s.texinfo = r.i()?;
                        s.styles = r.b()?;
                        s.samples = r.i()?;
                        s.mins = r.v()?;
                        s.maxs = r.v()?;
                        s.origin = r.v()?;
                        let n = r.i()?;
                        if n >= 0 {
                            let (contents, origin, radius) = (r.i()?, r.v()?, r.f()?);
                            let edges = (0..n).map(|_| get_plane(r)).collect::<Result<_, _>>()?;
                            s.bevel = Some(Bevel { contents, origin, radius, edges });
                        }
                        Ok(s)
                    })?
                }
                b"TINF" => x.texinfo = get_array(&mut c, |r| Ok(TexInfo { vecs: r.v()?, texture: r.i()?, flags: r.i()?, has_faceinfo: r.u()? != 0 }))?,
                b"TEXT" => {
                    x.textures = get_array(&mut c, |r| {
                        Ok(match r.i()? {
                            0 => None,
                            _ => Some(Texture {
                                name: r.b()?,
                                width: r.u()?,
                                height: r.u()?,
                                anim_total: r.i()?,
                                anim_min: r.i()?,
                                anim_max: r.i()?,
                                anim_next: r.i()?,
                                alternate_anims: r.i()?,
                            }),
                        })
                    })?
                }
                b"VERT" => x.vertexes = get_array(&mut c, |r| r.v())?,
                b"EDGE" => {
                    x.edges = get_array(&mut c, |r| {
                        let e = r.u()?;
                        Ok([e as u16, (e >> 16) as u16])
                    })?
                }
                b"SEDG" => x.surfedges = get_array(&mut c, |r| r.i())?,
                b"MARK" => x.marksurfaces = get_array(&mut c, |r| r.i())?,
                b"VISD" => x.visdata = get_array(&mut c, |r| Ok(r.b::<1>()?[0]))?,
                b"ENTS" => x.entities = get_array(&mut c, |r| Ok(r.b::<1>()?[0]))?,
                b"AREA" => d.areanodes = get_array(&mut c, |r| Ok(AreaNode { axis: r.i()?, dist: r.f()?, children: [r.i()?, r.i()?] }))?,
                _ => {} // unknown chunks are skipped
            }
        }
        // The writer puts INFO first and AREA last: without both, the file was cut, even at a chunk boundary.
        if seen != (true, true) {
            return Err(Error("incomplete dump: INFO or AREA missing".into()));
        }
        Ok(d)
    }

    pub fn info(&self, key: &str) -> Option<&str> {
        self.info.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// The length of the compressed visibility row starting at `vis[ofs..]` that expands to `visbytes` bytes
/// (`Mod_DecompressPVS`, `mod_bmodel.c:1054-1081`: a zero byte is followed by a count of zero bytes). `None`
/// if the row runs past the end.
pub fn vis_row_len(vis: &[u8], ofs: usize, visbytes: usize) -> Option<usize> {
    vis_row_len_with(|i| vis.get(i).copied(), ofs, visbytes)
}

/// [`vis_row_len`] over any byte source (the dumper reads the engine's memory).
pub fn vis_row_len_with(byte: impl Fn(usize) -> Option<u8>, ofs: usize, visbytes: usize) -> Option<usize> {
    let (mut i, mut out) = (ofs, 0);
    while out < visbytes {
        if byte(i)? != 0 {
            out += 1;
            i += 1;
        } else {
            out += byte(i + 1)? as usize;
            i += 2;
        }
    }
    Some(i - ofs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Dump {
        let plane = Plane { normal: [0.0, -0.0, 1.0], dist: f32::from_bits(0x7fc0_0001), kind: 2, signbits: 2 };
        Dump {
            info: vec![("map".into(), "x".into()), ("reference".into(), "r=s".into())],
            models: vec![Model {
                index: 1,
                name: b"maps/x.bsp".to_vec(),
                flags: 1 << 28,
                mins: [-1.5, 2.0, 3.0],
                radius: 7.25,
                counts: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
                shared: shared::ALL,
                present: 0x7ff,
                hulls: [
                    Hull { clipnodes: clip::WORLD_HULL0, planes: 1, firstclipnode: 0, lastclipnode: 9, ..Hull::default() },
                    Hull { clipnodes: clip::WORLD_HULL1, planes: 1, clip_mins: [-16.0, -16.0, -36.0], ..Hull::default() },
                    Hull { clipnodes: clip::NULL, ..Hull::default() },
                    Hull::default(),
                ],
                ..Model::default()
            }],
            world: World {
                submodels: vec![SubModel { headnode: [0, 1, 2, -1], visleafs: 3, ..SubModel::default() }],
                planes: vec![plane],
                nodes: vec![Node { children: [1, -1], firstsurface: 65535, numsurfaces: 2, parent: -1, ..Node::default() }],
                leafs: vec![Leaf { contents: -2, vis: -1, cluster: -1, ambient: [1, 2, 3, 255], ..Leaf::default() }],
                clipnodes1: vec![ClipNode { planenum: 3, children: [-1, 32767] }],
                clipnodes0: vec![ClipNode { planenum: 0, children: [-2, 1] }],
                surfaces: vec![
                    Surface { bevel: None, texturemins: [-1, 2], ..Surface::default() },
                    Surface { bevel: Some(Bevel { contents: -3, radius: 2.0, edges: vec![plane, plane], ..Bevel::default() }), ..Surface::default() },
                ],
                texinfo: vec![TexInfo { vecs: [1.0; 8], texture: -1, flags: 1, has_faceinfo: true }],
                textures: vec![None, Some(Texture { name: *b"aaatrigger\0\0\0\0\0\0", anim_next: -1, ..Texture::default() })],
                vertexes: vec![[1.0, 2.0, 3.0]],
                edges: vec![[0, 65535]],
                surfedges: vec![-5],
                marksurfaces: vec![1],
                visdata: vec![0, 3, 255],
                entities: b"{\n\"classname\" \"worldspawn\"\n}\n".to_vec(),
            },
            areanodes: vec![AreaNode { axis: 1, dist: -0.5, children: [1, 2] }, AreaNode { axis: -1, children: [-1, -1], ..AreaNode::default() }],
        }
    }

    #[test]
    fn round_trip_keeps_every_bit() {
        let d = sample();
        let bytes = d.to_bytes();
        let back = Dump::read(&bytes).unwrap();
        // NaN payloads compare unequal as floats, so compare the encodings as well.
        assert_eq!(back.to_bytes(), bytes);
        assert_eq!(back.world.planes[0].dist.to_bits(), 0x7fc0_0001);
        assert_eq!(back.info("reference"), Some("r=s"));
        assert_eq!(back.models[0].hulls[1].clip_mins, [-16.0, -16.0, -36.0]);
        assert_eq!(back.world.surfaces[1].bevel.as_ref().unwrap().edges.len(), 2);
    }

    #[test]
    fn damaged_files_are_errors_not_panics() {
        let bytes = sample().to_bytes();
        for cut in [0, 7, 8, 12, 40, bytes.len() - 1] {
            assert!(Dump::read(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let mut huge = MAGIC.to_vec();
        huge.extend_from_slice(b"PLAN");
        huge.extend_from_slice(&4u32.to_le_bytes());
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(Dump::read(&huge).is_err());
    }

    #[test]
    fn vis_rows_follow_the_engine_run_length_code() {
        // 3 literal bytes, then a run of 5 zero bytes: 8 bytes out from 5 bytes in.
        let vis = [1, 2, 3, 0, 5, 9];
        assert_eq!(vis_row_len(&vis, 0, 8), Some(5));
        assert_eq!(vis_row_len(&vis, 0, 9), Some(6));
        assert_eq!(vis_row_len(&vis, 0, 10), None);
        assert_eq!(vis_row_len(&vis, 3, 5), Some(2));
    }
}
