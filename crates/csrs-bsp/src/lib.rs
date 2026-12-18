// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S4 (task 3c): a version 30 BSP file, turned into the brush-model data the Xash3D server holds after
//! loading it, **bit for bit**: what `Mod_LoadBrushModel` (`engine/common/mod_bmodel.c`) builds, minus what
//! only a renderer needs (texture pixels, light data, polygons, decals).
//!
//! The oracle is the engine itself: the spy's model dump (`csrs-spy`, format `CSRSMD01`) holds every brush
//! model the SSE2 engine loaded, and `csrs-spy`'s `bsp_parity` example compares it with [`load`] field by
//! field (`docs/s4-results.md`, task 3).
//!
//! What [`load`] does, in the engine's order (`Mod_LoadBmodelLumps`, `:4145-4289`):
//! 1. the header and every lump's checks ([`raw`]), with Blue Shift's swapped directory;
//! 2. entities (only the worldspawn's structure is checked, [`entities`]), planes (sign bits), submodels
//!    (empty bounds reset, bounds widened by one unit), vertexes (the world's vertex bounds), edges,
//!    surfedges, textures (names lowercased, defaults for missing data, animation chains), visibility,
//!    texinfo (out-of-range textures become texture 0), surfaces (flags from texture names, bounds, texture
//!    extents, face bevels for `TraceTexture`, the light sample count), light offsets, mark surfaces
//!    (negative indices fixed up), leafs (clusters, visibility offsets, `SURF_UNDERWATER`), nodes (parents),
//!    clip nodes (the aguirRe fix, then 16 bits);
//! 3. hull 0 from the nodes, then one [`Model`] per submodel with its four hulls, bounds, radius, flags and
//!    origin (looked up in the entities when the file has none).
//!
//! Engine quirks are kept and named where they happen. Where the engine would read outside its arrays (it
//! trusts most indices in the file), `csrs-bsp` returns [`Error::OutOfRange`] instead; that is the only
//! intended difference. Versions 29, BSP2 and BSP30EXT are refused as unsupported.
//!
//! No I/O, no `unsafe`, no globals: bytes in, values out, so it builds for `wasm32-unknown-unknown`.
#![forbid(unsafe_code)]

pub mod entities;
mod load;
pub mod math;
pub mod raw;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
#[cfg(test)]
mod tests;

pub use load::load;
use math::Vec3;

/// The lumps of a version 30 file, in directory order (`bspfile.h:97-115`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lump {
    Entities = 0,
    Planes,
    Textures,
    Vertexes,
    Visibility,
    Nodes,
    TexInfo,
    Faces,
    Lighting,
    ClipNodes,
    Leafs,
    MarkSurfaces,
    Edges,
    SurfEdges,
    Models,
}

/// Why a file was not loaded.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Shorter than the header.
    Truncated,
    /// A version the engine refuses.
    Version(i32),
    /// A format the engine loads but `csrs-bsp` does not (version 29, BSP2, BSP30EXT).
    Unsupported(String),
    /// The engine's lump checks failed: it refuses the map.
    Lumps(Vec<String>),
    /// The engine stops loading with `Host_Error`.
    Host(String),
    /// The engine would read outside its data here (undefined behaviour in C); `csrs-bsp` refuses.
    OutOfRange(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Truncated => write!(f, "file shorter than the BSP header"),
            Error::Version(v) => write!(f, "unknown BSP version {v}"),
            Error::Unsupported(s) => write!(f, "unsupported: {s}"),
            Error::Lumps(e) => write!(f, "refused by the lump checks: {}", e.join("; ")),
            Error::Host(s) => write!(f, "Host_Error: {s}"),
            Error::OutOfRange(s) => write!(f, "out of range: {s}"),
        }
    }
}

impl std::error::Error for Error {}

macro_rules! ids {
    ($($(#[$m:meta])* $name:ident),* $(,)?) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u32);
        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    )*};
}

ids! {
    /// An index into [`Bsp::planes`].
    PlaneId,
    /// An index into [`Bsp::nodes`].
    NodeId,
    /// An index into [`Bsp::leafs`].
    LeafId,
    /// An index into [`Bsp::surfaces`].
    SurfaceId,
    /// An index into [`Bsp::texinfo`].
    TexInfoId,
    /// An index into [`Bsp::textures`].
    TextureId,
}

/// `CONTENTS_*` (`common/const.h:586-603`).
pub mod contents {
    pub const EMPTY: i32 = -1;
    pub const SOLID: i32 = -2;
    pub const WATER: i32 = -3;
    pub const SLIME: i32 = -4;
    pub const LAVA: i32 = -5;
    pub const SKY: i32 = -6;
    pub const LADDER: i32 = -16;
}

/// `SURF_*` (`common/bspfile.h:52-59`).
pub mod surf {
    pub const PLANEBACK: u32 = 1 << 1;
    pub const DRAWSKY: u32 = 1 << 2;
    pub const DRAWTURB: u32 = 1 << 4;
    pub const DRAWTILED: u32 = 1 << 5;
    pub const CONVEYOR: u32 = 1 << 6;
    pub const UNDERWATER: u32 = 1 << 7;
    pub const TRANSPARENT: u32 = 1 << 8;
}

/// `TEX_*` texinfo flags (`common/bspfile.h:131-135`).
pub mod tex {
    pub const SPECIAL: i32 = 1 << 0;
    pub const WORLD_LUXELS: i32 = 1 << 1;
    pub const AXIAL_LUXELS: i32 = 1 << 2;
    pub const EXTRA_LIGHTMAP: i32 = 1 << 3;
    pub const SCROLL: i32 = 1 << 6;
}

/// `MODEL_*` model flags (`engine/ref_api.h:97-104`, `common/com_model.h:591`).
pub mod model_flags {
    pub const CONVEYOR: u32 = 1 << 0;
    pub const HAS_ORIGIN: u32 = 1 << 1;
    pub const LIQUID: u32 = 1 << 2;
    pub const TRANSPARENT: u32 = 1 << 3;
    pub const COLORED_LIGHTING: u32 = 1 << 4;
    pub const WORLD: u32 = 1 << 29;
}

/// The game's hull sizes by **player** hull number (0 standing, 1 ducked, 2 point, 3 large): what the game's
/// `GetHullBounds` gave, or the engine's defaults where it declined. The engine's clipping hulls take them
/// in another order (`Mod_SetupHull`, `:1940-1955`): hull 1 is player hull 0, hull 2 is player hull 3, hull 3
/// is player hull 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerHulls {
    pub mins: [Vec3; 4],
    pub maxs: [Vec3; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct LoadOptions<'a> {
    /// Loaded as the world (`world.loading`): leaf clusters, the world's keys, `MODEL_WORLD`.
    pub world: bool,
    pub hulls: PlayerHulls,
    /// The text of an entity patch (`maps/<map>.ent`) that replaces the entity lump. The engine uses one
    /// when it is not older than the map (`Mod_LoadEntities`, `:2306-2330`); that choice is the caller's.
    pub entities: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub dist: f32,
    /// `type` from the file (0-2 axial, 3-5 nearest axis), cut to a byte.
    pub kind: u8,
    /// Bit `j` set when `normal[j] < 0`.
    pub signbits: u8,
}

/// A `dmodel_t` after loading: empty bounds reset, bounds widened by one unit, the origin found in the
/// entities if the file had none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubModel {
    pub mins: Vec3,
    pub maxs: Vec3,
    pub origin: Vec3,
    pub headnode: [i32; 4],
    pub visleafs: i32,
    pub firstface: i32,
    pub numfaces: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    /// Lowercased, at most 15 bytes, zero-padded; `miptex_<n>` for an empty name, `*default` when the file
    /// has no data for it.
    pub name: [u8; 16],
    pub width: u32,
    pub height: u32,
    pub anim_total: i32,
    pub anim_min: i32,
    pub anim_max: i32,
    pub anim_next: Option<TextureId>,
    pub alternate_anims: Option<TextureId>,
    /// The miptex has no pixel data of its own (`offsets[0] == 0`): the texture comes from a WAD the worldspawn
    /// names. A dedicated server counts these per WAD to list the WADs as resources (`Mod_LoadTextureData`,
    /// `mod_bmodel.c:2836-2852`). False for `*default`.
    pub external: bool,
}

impl Texture {
    pub fn name(&self) -> &[u8] {
        csrs_text::cstr(&self.name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TexInfo {
    pub vecs: [[f32; 4]; 2],
    pub texture: TextureId,
    /// `TEX_*`, sign-extended from the file's 16 bits.
    pub flags: i32,
}

/// A plane of a face bevel: the face's edge, turned outward.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BevelPlane {
    pub normal: Vec3,
    pub dist: f32,
    pub kind: u8,
}

/// `mfacebevel_t`: what `PM_TraceTexture` tests a ray against (`pm_surface.c:103-160`).
#[derive(Clone, Debug, PartialEq)]
pub struct Bevel {
    /// From the texture name (`Mod_GetFaceContents`, `:1451-1466`).
    pub contents: i32,
    /// The average of the face's vertexes (NaN for a face without edges, as in the engine).
    pub origin: Vec3,
    /// The largest squared distance from the origin to a vertex.
    pub radius: f32,
    pub edges: Vec<BevelPlane>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    /// `None` for a face the engine skips as corrupt (its edges run past the surfedges); such a face keeps
    /// only its light offset and maybe `SURF_UNDERWATER`.
    pub plane: Option<PlaneId>,
    pub texinfo: Option<TexInfoId>,
    /// `SURF_*`.
    pub flags: u32,
    pub firstedge: i32,
    pub numedges: i32,
    pub texturemins: [i16; 2],
    pub extents: [i16; 2],
    pub styles: [u8; 4],
    /// Byte offset of the face's samples in the engine's RGB light data (unchecked, as the engine keeps it);
    /// `None` without light.
    pub light_offset: Option<i32>,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub origin: Vec3,
    pub bevel: Option<Bevel>,
}

/// A node's child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Child {
    Node(NodeId),
    Leaf(LeafId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub plane: PlaneId,
    pub children: [Child; 2],
    /// Set only for nodes reachable from node 0 (`Mod_SetParent` starts there), the last parent seen.
    pub parent: Option<NodeId>,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub firstsurface: u16,
    pub numsurfaces: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    pub contents: i32,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub parent: Option<NodeId>,
    /// Offset of the leaf's compressed visibility row, as the engine keeps it (unchecked: the engine's own
    /// range check is overridden by a later assignment, `:3613-3626`). `None` for the engine's null pointer.
    pub vis: Option<i32>,
    /// Index into [`Bsp::marksurfaces`] (checked only where the engine reads it at load: non-empty leafs).
    pub firstmarksurface: u32,
    pub nummarksurfaces: u32,
    /// `index - 1` for the world's leafs below `visleafs + 1`, else -1.
    pub cluster: i32,
    pub ambient: [u8; 4],
}

/// `mclipnode16_t`: hull 1-3 clip nodes, or hull 0's built from the nodes. A negative child is contents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipNode {
    pub planenum: i32,
    pub children: [i16; 2],
}

/// Which array a hull walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipSource {
    None,
    /// [`Bsp::hull0`].
    Hull0,
    /// [`Bsp::clipnodes`].
    ClipNodes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hull {
    pub clipnodes: ClipSource,
    /// The hull's planes are the map's (`false`: null, the hull is missing).
    pub planes: bool,
    pub firstclipnode: i32,
    pub lastclipnode: i32,
    pub clip_mins: Vec3,
    pub clip_maxs: Vec3,
}

impl Default for Hull {
    fn default() -> Self {
        Hull { clipnodes: ClipSource::None, planes: false, firstclipnode: 0, lastclipnode: 0, clip_mins: [0.0; 3], clip_maxs: [0.0; 3] }
    }
}

/// One brush model (`model_t`): the world is [`Bsp::models`]`[0]`, `*n` is `[n]` (model index `n + 1`).
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// `MODEL_*`.
    pub flags: u32,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub radius: f32,
    pub firstmodelsurface: i32,
    pub nummodelsurfaces: i32,
    /// The submodel's `visleafs` (the engine overwrites the leaf count with it).
    pub numleafs: i32,
    pub hulls: [Hull; 4],
}

/// A loaded BSP: shared arrays plus one [`Model`] per submodel.
#[derive(Clone, Debug, PartialEq)]
pub struct Bsp {
    pub blue_shift: bool,
    /// The entity text the model holds (the lump, or the patch); C code sees it up to its first zero byte.
    pub entities: Vec<u8>,
    pub planes: Vec<Plane>,
    pub submodels: Vec<SubModel>,
    pub vertexes: Vec<Vec3>,
    /// The world's vertex bounds widened by one unit (`world.mins`/`maxs`, `Mod_LoadVertexes`), for a world.
    pub vertex_bounds: Option<(Vec3, Vec3)>,
    pub edges: Vec<[u16; 2]>,
    pub surfedges: Vec<i32>,
    pub textures: Vec<Texture>,
    pub visdata: Vec<u8>,
    pub texinfo: Vec<TexInfo>,
    pub surfaces: Vec<Surface>,
    /// Bytes per light sample the engine detected (1 or 3).
    pub lightmap_samples: u32,
    pub marksurfaces: Vec<SurfaceId>,
    pub leafs: Vec<Leaf>,
    pub nodes: Vec<Node>,
    /// The clip-node lump after the aguirRe fix, as 16-bit records (shared by hulls 1-3).
    pub clipnodes: Vec<ClipNode>,
    /// Hull 0, built from the nodes (`Mod_MakeHull0`).
    pub hull0: Vec<ClipNode>,
    pub models: Vec<Model>,
    /// What the engine would have printed as warnings.
    pub warnings: Vec<String>,
}

impl Bsp {
    /// The entity text as C sees it: up to the first zero byte.
    pub fn entity_text(&self) -> &[u8] {
        csrs_text::cstr(&self.entities)
    }

    /// The promise [`load`] keeps, so later stages can index without checks: every typed id (`PlaneId`,
    /// `NodeId`, `LeafId`, `SurfaceId`, `TexInfoId`, `TextureId`, and node children) names an element that
    /// exists, hull 0's node children are in range, and each loaded surface's surfedges name existing edges
    /// whose vertex the engine reads exists (`v[0]` for a surfedge above zero, `v[1]` below; both for surfedge
    /// 0, which the bounds and the bevels read differently). The other end of an edge is never read and not
    /// checked. Raw integers the engine keeps unchecked (clip-node children and hull ranges, leaf mark-surface
    /// ranges, visibility offsets, the world's surface range) are not covered.
    /// Returns the first broken promise.
    pub fn check_ids(&self) -> Result<(), String> {
        let within = |what: &str, i: usize, n: usize| if i < n { Ok(()) } else { Err(format!("{what} {i} of {n}")) };
        for n in &self.nodes {
            within("node plane", n.plane.index(), self.planes.len())?;
            for c in n.children {
                match c {
                    Child::Node(k) => within("node child", k.index(), self.nodes.len())?,
                    Child::Leaf(l) => within("leaf child", l.index(), self.leafs.len())?,
                }
            }
            if let Some(p) = n.parent {
                within("node parent", p.index(), self.nodes.len())?;
            }
        }
        for l in &self.leafs {
            if let Some(p) = l.parent {
                within("leaf parent", p.index(), self.nodes.len())?;
            }
        }
        for c in &self.hull0 {
            for &k in &c.children {
                if k >= 0 {
                    within("hull 0 child", k as usize, self.nodes.len())?;
                }
            }
        }
        for s in &self.surfaces {
            if let Some(p) = s.plane {
                within("surface plane", p.index(), self.planes.len())?;
            }
            // A face without edges reads none, whatever its first edge (the engine keeps a negative one).
            if s.plane.is_some() && s.numedges != 0 {
                let first = usize::try_from(s.firstedge).map_err(|_| "negative first edge".to_string())?;
                let n = usize::try_from(s.numedges).map_err(|_| "negative edge count".to_string())?;
                within("surface edge end", first + n, self.surfedges.len() + 1)?;
                for &e in &self.surfedges[first..first + n] {
                    let edge = e.unsigned_abs() as usize;
                    within("surfedge", edge, self.edges.len())?;
                    let ends: &[usize] = if e > 0 { &[0] } else if e < 0 { &[1] } else { &[0, 1] };
                    for &k in ends {
                        within("edge vertex", usize::from(self.edges[edge][k]), self.vertexes.len())?;
                    }
                }
            }
            if let Some(t) = s.texinfo {
                within("surface texinfo", t.index(), self.texinfo.len())?;
            }
        }
        for t in &self.texinfo {
            within("texinfo texture", t.texture.index(), self.textures.len())?;
        }
        for t in &self.textures {
            for a in [t.anim_next, t.alternate_anims].into_iter().flatten() {
                within("animation frame", a.index(), self.textures.len())?;
            }
        }
        for m in &self.marksurfaces {
            within("mark surface", m.index(), self.surfaces.len())?;
        }
        Ok(())
    }
}
