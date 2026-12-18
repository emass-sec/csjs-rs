// SPDX-License-Identifier: GPL-3.0-or-later
//! The load-time derivation, step by step in the order of `Mod_LoadBmodelLumps`
//! (`engine/common/mod_bmodel.c:4228-4247`). Each function names the engine function it reproduces.

use crate::math::{self, f2i, Vec3};
use crate::raw::{self, f32_at, i16_at, i32_at, u16_at, u32_at, Raw};
use crate::{
    contents, entities, model_flags, surf, tex, Bevel, BevelPlane, Bsp, Child, ClipNode, ClipSource, Error, Hull, Leaf, LeafId, LoadOptions, Lump, Model,
    Node, NodeId, Plane, PlaneId, SubModel, Surface, SurfaceId, TexInfo, TexInfoId, Texture, TextureId,
};

/// `ANIM_CYCLE` (`common/com_model.h:576`).
const ANIM_CYCLE: i32 = 2;
/// `MAX_MAP_CLIPNODES_HLBSP` (`common/bspfile.h:64`).
const MAX_CLIPNODES_HLBSP: i32 = 32767;
/// `LM_SAMPLE_SIZE`, `LM_SAMPLE_EXTRASIZE` (`engine/common/mod_local.h:24-25`).
const LM_SAMPLE_SIZE: i32 = 16;
const LM_SAMPLE_EXTRASIZE: i32 = 8;

fn oor(what: impl Into<String>) -> Error {
    Error::OutOfRange(what.into())
}

/// Load a version 30 BSP file as the engine does.
pub fn load(file: &[u8], opt: &LoadOptions) -> Result<Bsp, Error> {
    let raw = raw::read(file)?;
    let mut warnings = raw.warnings.clone();

    // Mod_LoadEntities
    let entities = match (opt.world, opt.entities) {
        (true, Some(patch)) => patch.to_vec(),
        _ => raw.lump(Lump::Entities).to_vec(),
    };
    if opt.world {
        entities::check_worldspawn(&entities)?;
    }
    let planes = load_planes(&raw, &mut warnings);
    let mut submodels = load_submodels(&raw);
    // A directory offset of 0 makes a lump absent without the minimum-count error (`:808-810`), so these can
    // be empty; the engine then indexes element 0 of an empty array.
    if raw.count(Lump::Nodes) == 0 {
        return Err(oor("no nodes"));
    }
    if opt.world && (submodels.is_empty() || raw.count(Lump::Leafs) == 0) {
        return Err(oor("a world without submodels or leafs"));
    }
    let vertexes: Vec<Vec3> = raw.records(Lump::Vertexes).map(|r| [f32_at(r, 0), f32_at(r, 4), f32_at(r, 8)]).collect();
    let vertex_bounds = opt.world.then(|| vertex_bounds(&vertexes));
    let edges: Vec<[u16; 2]> = raw.records(Lump::Edges).map(|r| [u16_at(r, 0), u16_at(r, 2)]).collect();
    let surfedges: Vec<i32> = raw.records(Lump::SurfEdges).map(|r| i32_at(r, 0)).collect();
    let textures = load_textures(&raw, &mut warnings)?;
    // Mod_LoadVisibility: a copy of the lump.
    let visdata = raw.lump(Lump::Visibility).to_vec();
    let texinfo = load_texinfo(&raw, &textures)?;
    let geo = Geometry { planes: &planes, vertexes: &vertexes, edges: &edges, surfedges: &surfedges };
    let (mut surfaces, lightmap_samples) = load_surfaces(&raw, &geo, &texinfo, &textures, &mut warnings)?;
    let colored = load_lighting(&raw, &mut surfaces, lightmap_samples);
    let marksurfaces = load_marksurfaces(&raw, surfaces.len(), &mut warnings)?;
    let mut leafs = load_leafs(&raw, opt.world, &submodels, &visdata, &marksurfaces, &mut surfaces, &mut warnings)?;
    let mut nodes = load_nodes(&raw, planes.len(), leafs.len())?;
    set_parents(&mut nodes, &mut leafs)?;
    let clipnodes = load_clipnodes(&raw);
    let hull0 = make_hull0(&nodes, &leafs)?;

    let mut bsp = Bsp {
        blue_shift: raw.blue_shift,
        entities,
        planes,
        submodels: Vec::new(),
        vertexes,
        vertex_bounds,
        edges,
        surfedges,
        textures,
        visdata,
        texinfo,
        surfaces,
        lightmap_samples,
        marksurfaces,
        leafs,
        nodes,
        clipnodes,
        hull0,
        models: Vec::new(),
        warnings: Vec::new(),
    };
    bsp.models = setup_submodels(&bsp, &mut submodels, colored, opt)?;
    bsp.submodels = submodels;
    if opt.world {
        // Mod_LoadModel marks the world after loading (`model.c:365-367`); the inline copies were made before.
        bsp.models[0].flags |= model_flags::WORLD;
    }
    bsp.warnings = warnings;
    Ok(bsp)
}

/// `Mod_LoadPlanes` (`:2424-2454`).
fn load_planes(raw: &Raw, warnings: &mut Vec<String>) -> Vec<Plane> {
    raw.records(Lump::Planes)
        .enumerate()
        .map(|(i, r)| {
            let normal = [f32_at(r, 0), f32_at(r, 4), f32_at(r, 8)];
            let mut signbits = 0;
            for (j, &n) in normal.iter().enumerate() {
                if n < 0.0 {
                    signbits |= 1 << j;
                }
            }
            if math::dot(normal, normal).sqrt() < 0.5 {
                warnings.push(format!("bad normal for plane #{i}"));
            }
            // `type` is an int in the file and a byte in memory.
            Plane { normal, dist: f32_at(r, 12), kind: i32_at(r, 16) as u8, signbits }
        })
        .collect()
}

/// `Mod_LoadSubmodels` (`:2214-2262`).
fn load_submodels(raw: &Raw) -> Vec<SubModel> {
    raw.records(Lump::Models)
        .map(|r| {
            let mut s = SubModel::default();
            for j in 0..3 {
                let (mut lo, mut hi) = (f32_at(r, 4 * j), f32_at(r, 12 + 4 * j));
                if lo == 999_999.0 {
                    lo = 0.0;
                }
                if hi == -999_999.0 {
                    hi = 0.0;
                }
                s.mins[j] = lo - 1.0;
                s.maxs[j] = hi + 1.0;
                s.origin[j] = f32_at(r, 24 + 4 * j);
            }
            for (j, h) in s.headnode.iter_mut().enumerate() {
                *h = i32_at(r, 36 + 4 * j);
            }
            s.visleafs = i32_at(r, 52);
            s.firstface = i32_at(r, 56);
            s.numfaces = i32_at(r, 60);
            s
        })
        .collect()
}

/// `Mod_LoadVertexes` (`:2456-2488`): the world's vertex bounds, widened by one unit.
fn vertex_bounds(vertexes: &[Vec3]) -> (Vec3, Vec3) {
    let (mut lo, mut hi) = (math::CLEAR_MINS, math::CLEAR_MAXS);
    for &v in vertexes {
        math::add_point_to_bounds(v, &mut lo, &mut hi);
    }
    (lo.map(|x| x - 1.0), hi.map(|x| x + 1.0))
}

/// The name stored for a texture: lowercased (`Q_strnlwr`, A-Z only), at most 15 bytes, zero-padded.
fn texture_name(src: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (o, &b) in out.iter_mut().zip(csrs_text::truncate(src, 16)) {
        *o = b.to_ascii_lowercase();
    }
    out
}

/// `Mod_LoadTextures` (`:3104-3142`), `Mod_LoadTexture` (`:2927-2958`), and the animation chains
/// (`Mod_SequenceAnimatedTexture`, `:2960-3096`).
///
/// **Deviation (safety):** the engine reads the texture count, the offset table and each texture header
/// without checking the lump's size; `csrs-bsp` refuses a lump too short for them.
fn load_textures(raw: &Raw, warnings: &mut Vec<String>) -> Result<Vec<Texture>, Error> {
    let lump = raw.lump(Lump::Textures);
    if lump.is_empty() {
        return Ok(Vec::new());
    }
    if lump.len() < 4 {
        return Err(oor("texture lump shorter than its count"));
    }
    let n = i32_at(lump, 0);
    if n < 1 {
        return Ok(Vec::new());
    }
    let n = n as usize;
    if n.checked_mul(4).and_then(|t| t.checked_add(4)).map_or(true, |end| lump.len() < end) {
        return Err(oor("texture lump shorter than its offset table"));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let ofs = i32_at(lump, 4 + 4 * i);
        let blank = Texture { name: [0; 16], width: 0, height: 0, anim_total: 0, anim_min: 0, anim_max: 0, anim_next: None, alternate_anims: None, external: false };
        if ofs == -1 {
            // No data: `Mod_CreateDefaultTexture` (`:722-740`); a dedicated server leaves the size at zero.
            out.push(Texture { name: texture_name(b"*default"), ..blank });
            continue;
        }
        let mip = usize::try_from(ofs).ok().and_then(|o| lump.get(o..o.checked_add(40)?)).ok_or_else(|| oor(format!("texture {i} header outside the lump")))?;
        let name = if mip[0] == 0 { texture_name(format!("miptex_{i}").as_bytes()) } else { texture_name(&mip[..16]) };
        out.push(Texture { name, width: u32_at(mip, 16), height: u32_at(mip, 20), external: u32_at(mip, 24) == 0, ..blank });
    }
    sequence_animations(&mut out, warnings);
    Ok(out)
}

/// `Mod_NameImpliesTextureIsAnimated` (`:702-720`).
fn implies_animated(t: &Texture, warnings: &mut Vec<String>) -> bool {
    if t.name[0] != b'-' && t.name[0] != b'+' {
        return false;
    }
    if !(t.name[1].is_ascii_digit() || (b'a'..=b'j').contains(&t.name[1])) {
        warnings.push(format!("animating texture \"{}\" has invalid name", String::from_utf8_lossy(t.name())));
        return false;
    }
    true
}

fn sequence_animations(tex: &mut [Texture], warnings: &mut Vec<String>) {
    for base in 0..tex.len() {
        if !implies_animated(&tex[base], warnings) || tex[base].anim_next.is_some() {
            continue;
        }
        let mut anims: [Option<usize>; 10] = [None; 10];
        let mut alt: [Option<usize>; 10] = [None; 10];
        let (mut max, mut altmax) = (0usize, 0usize);
        let mut place = |t: &Texture, k: usize, anims: &mut [Option<usize>; 10], alt: &mut [Option<usize>; 10]| {
            let c = t.name[1];
            if c.is_ascii_digit() {
                let f = usize::from(c - b'0');
                anims[f] = Some(k);
                max = max.max(f + 1);
            } else {
                let f = usize::from(c - b'a');
                alt[f] = Some(k);
                altmax = altmax.max(f + 1);
            }
        };
        let base_t = tex[base].clone();
        place(&base_t, base, &mut anims, &mut alt);
        for (k, t) in tex.iter().enumerate().skip(base + 1) {
            if !implies_animated(t, warnings) || csrs_text::cstr(&t.name[2..]) != csrs_text::cstr(&base_t.name[2..]) {
                continue;
            }
            place(t, k, &mut anims, &mut alt);
        }
        let id = |o: Option<usize>| o.map(|k| TextureId(k as u32));
        for (frames, total, other, other_total) in [(&anims, max, &alt, altmax), (&alt, altmax, &anims, max)] {
            for k in 0..total {
                let Some(t) = frames[k] else {
                    warnings.push(format!("missing frame {k} of animated texture \"{}\"", String::from_utf8_lossy(base_t.name())));
                    tex[base].anim_total = 0;
                    break;
                };
                tex[t].anim_total = total as i32 * ANIM_CYCLE;
                tex[t].anim_min = k as i32 * ANIM_CYCLE;
                tex[t].anim_max = (k as i32 + 1) * ANIM_CYCLE;
                tex[t].anim_next = id(frames[(k + 1) % total]);
                if other_total > 0 {
                    tex[t].alternate_anims = id(other[0]);
                }
            }
        }
    }
}

/// `Mod_LoadTexInfo` (`:3247-3285`): a texture number out of range becomes 0.
fn load_texinfo(raw: &Raw, textures: &[Texture]) -> Result<Vec<TexInfo>, Error> {
    let n = raw.count(Lump::TexInfo);
    if n > 0 && textures.is_empty() {
        // The engine indexes a null texture array here and crashes.
        return Err(oor("texinfo without textures"));
    }
    Ok(raw
        .records(Lump::TexInfo)
        .map(|r| {
            let mut vecs = [[0.0; 4]; 2];
            for (k, v) in vecs.iter_mut().flatten().enumerate() {
                *v = f32_at(r, 4 * k);
            }
            let mut miptex = i32_at(r, 32);
            if miptex < 0 || miptex as usize >= textures.len() {
                miptex = 0;
            }
            TexInfo { vecs, texture: TextureId(miptex as u32), flags: i32::from(i16_at(r, 36)) }
        })
        .collect())
}

struct Geometry<'a> {
    planes: &'a [Plane],
    vertexes: &'a [Vec3],
    edges: &'a [[u16; 2]],
    surfedges: &'a [i32],
}

impl Geometry<'_> {
    fn vertex(&self, edge: usize, side: usize) -> Result<Vec3, Error> {
        let v = self.edges[edge][side] as usize;
        self.vertexes.get(v).copied().ok_or_else(|| oor(format!("edge {edge} names vertex {v}")))
    }
    /// The vertex the bounds and extents use for a face's `i`-th edge: `v[0]` of a surfedge `>= 0`, else
    /// `v[1]` of its negation, after the engine's "bad edge" check.
    fn face_vertex(&self, s: &Surface, i: i32) -> Result<Vec3, Error> {
        let e = self.surfedges[(s.firstedge + i) as usize];
        let n = self.edges.len() as i32;
        if e >= n || e <= -n {
            return Err(Error::Host("Mod_CalcSurfaceBounds: bad edge".into()));
        }
        if e >= 0 {
            self.vertex(e as usize, 0)
        } else {
            self.vertex((-e) as usize, 1)
        }
    }
    /// `Mod_GetVertexByNumber` (`:1478-1505`), which the bevels use: note `> 0`, so surfedge 0 takes
    /// `v[1]` of edge 0, unlike [`Self::face_vertex`].
    fn bevel_vertex(&self, surfedge: i32) -> Result<Vec3, Error> {
        let l = self.surfedges[surfedge as usize];
        if l > 0 {
            self.vertex(l as usize, 0)
        } else {
            self.vertex(l.unsigned_abs() as usize, 1)
        }
    }
}

/// `Mod_LooksLikeWaterTexture` (`:2579-2590`), for a game that is not in Quake mode (the engine features are
/// cleared when the game has no physics interface, `sv_phys.c:2118-2127`). The "water" test is case-sensitive in
/// the engine, but texture names are already lowercase here, so case cannot matter.
fn looks_like_water(name: &[u8]) -> bool {
    if (name.first() == Some(&b'*') && !csrs_text::eq_ignore_case(name, b"*default")) || name.first() == Some(&b'!') {
        return true;
    }
    name.starts_with(b"water") || name.get(..5).is_some_and(|p| p.eq_ignore_ascii_case(b"laser"))
}

/// `Mod_GetFaceContents` (`:1451-1466`).
fn face_contents(name: &[u8]) -> i32 {
    let ci = |s: &[u8], p: &[u8]| s.get(..p.len()).is_some_and(|x| x.eq_ignore_ascii_case(p));
    if ci(name, b"sky") {
        return contents::SKY;
    }
    if name.first() == Some(&b'!') || name.first() == Some(&b'*') {
        if ci(&name[1..], b"lava") {
            return contents::LAVA;
        } else if ci(&name[1..], b"slime") {
            return contents::SLIME;
        }
        return contents::WATER;
    }
    if ci(name, b"water") {
        return contents::WATER;
    }
    contents::SOLID
}

/// `Mod_SampleSizeForFace` (`:1421-1437`); version 30 has no face info.
fn sample_size(t: &TexInfo) -> i32 {
    if t.flags & tex::WORLD_LUXELS != 0 {
        1
    } else if t.flags & tex::EXTRA_LIGHTMAP != 0 {
        LM_SAMPLE_EXTRASIZE
    } else {
        LM_SAMPLE_SIZE
    }
}

/// `Mod_MakeNormalAxial` (`:1515-1531`).
fn make_normal_axial(n: &mut [f32; 4]) {
    let Some(t) = (0..3).find(|&t| n[t].abs() > 0.9999) else { return };
    for (i, c) in n.iter_mut().take(3).enumerate() {
        *c = if i == t { 1.0 } else { 0.0 };
    }
}

/// `Mod_LightMatrixFromTexMatrix` (`:1543-1576`).
fn light_matrix(t: &TexInfo) -> [[f32; 4]; 2] {
    let lmscale: f32 = if t.flags & tex::EXTRA_LIGHTMAP != 0 { LM_SAMPLE_EXTRASIZE as f32 } else { LM_SAMPLE_SIZE as f32 };
    let mut lm = t.vecs;
    if t.flags & tex::WORLD_LUXELS == 0 {
        return lm;
    }
    for row in lm.iter_mut() {
        let n = math::normalize([row[0], row[1], row[2]]);
        row[..3].copy_from_slice(&n);
    }
    if t.flags & tex::AXIAL_LUXELS != 0 {
        lm.iter_mut().for_each(make_normal_axial);
    }
    let s0 = 1.0 / lmscale;
    let s1 = -(1.0 / lmscale);
    for c in 0..3 {
        lm[0][c] *= s0;
        lm[1][c] *= s1;
    }
    lm[0][3] = lmscale * 0.5;
    lm[1][3] = -lmscale * 0.5;
    lm
}

/// `Mod_CalcSurfaceBounds` (`:1678-1706`).
fn surface_bounds(geo: &Geometry, s: &mut Surface) -> Result<(), Error> {
    let (mut lo, mut hi) = (math::CLEAR_MINS, math::CLEAR_MAXS);
    for i in 0..s.numedges {
        math::add_point_to_bounds(geo.face_vertex(s, i)?, &mut lo, &mut hi);
    }
    s.mins = lo;
    s.maxs = hi;
    s.origin = math::average(lo, hi);
    Ok(())
}

/// `Mod_CalcSurfaceExtents` (`:1590-1672`). Returns the light extents, which only the light sample detection
/// uses.
fn surface_extents(geo: &Geometry, s: &mut Surface, t: &TexInfo) -> Result<[i16; 2], Error> {
    let ss = sample_size(t);
    let lm = light_matrix(t);
    let (mut mins, mut maxs) = ([999_999.0f32; 2], [-999_999.0f32; 2]);
    let (mut lmmins, mut lmmaxs) = ([999_999.0f32; 2], [-999_999.0f32; 2]);
    for i in 0..s.numedges {
        let v = geo.face_vertex(s, i)?;
        for j in 0..2 {
            let val = (math::dot_precise(v, t.vecs[j]) + f64::from(t.vecs[j][3])) as f32;
            mins[j] = math::q_min(val, mins[j]);
            maxs[j] = math::q_max(val, maxs[j]);
        }
        for j in 0..2 {
            let val = (math::dot_precise(v, lm[j]) + f64::from(lm[j][3])) as f32;
            lmmins[j] = math::q_min(val, lmmins[j]);
            lmmaxs[j] = math::q_max(val, lmmaxs[j]);
        }
    }
    let mut light_extents = [0i16; 2];
    for i in 0..2 {
        let bmins = f2i((mins[i] / ss as f32).floor());
        let bmaxs = f2i((maxs[i] / ss as f32).ceil());
        s.texturemins[i] = bmins.wrapping_mul(ss) as i16;
        s.extents[i] = bmaxs.wrapping_sub(bmins).wrapping_mul(ss) as i16;
        light_extents[i] = if t.flags & tex::WORLD_LUXELS != 0 {
            let (lo, hi) = (lmmins[i].floor(), lmmaxs[i].ceil());
            f2i(hi - lo) as i16
        } else {
            s.extents[i]
        };
    }
    Ok(light_extents)
}

/// `Mod_CreateFaceBevels` (`:1712-1766`).
fn face_bevels(geo: &Geometry, s: &Surface, texture: &Texture) -> Result<Bevel, Error> {
    let plane = geo.planes[s.plane.expect("checked").index()];
    let face_normal = if s.flags & surf::PLANEBACK != 0 { plane.normal.map(|x| -x) } else { plane.normal };
    let mut b = Bevel { contents: face_contents(texture.name()), origin: [0.0; 3], radius: 0.0, edges: Vec::with_capacity(s.numedges as usize) };
    for i in 0..s.numedges {
        let v0 = geo.bevel_vertex(s.firstedge + i)?;
        let v1 = geo.bevel_vertex(s.firstedge + (i + 1) % s.numedges)?;
        let normal = math::normalize(math::cross(face_normal, math::sub(v1, v0)));
        b.edges.push(BevelPlane { normal, dist: math::dot(normal, v0), kind: math::plane_type_for_normal(normal) });
        b.origin = math::add(b.origin, v0);
    }
    b.origin = math::scale(b.origin, 1.0 / s.numedges as f32);
    for i in 0..s.numedges {
        let d = math::sub(geo.bevel_vertex(s.firstedge + i)?, b.origin);
        b.radius = math::q_max(math::dot(d, d), b.radius);
    }
    Ok(b)
}

/// `Mod_LoadSurfaces` (`:3291-3436`), with the light sample count it detects (3 for version 30 unless the
/// face offsets say otherwise).
fn load_surfaces(raw: &Raw, geo: &Geometry, texinfo: &[TexInfo], textures: &[Texture], warnings: &mut Vec<String>) -> Result<(Vec<Surface>, u32), Error> {
    let nface = raw.count(Lump::Faces);
    let mut out = Vec::with_capacity(nface);
    let (mut test_lightsize, mut next_lightofs, mut prev_lightofs) = (-1i32, -1i32, -1i32);
    let mut samples_n: i32 = 3;
    for (i, r) in raw.records(Lump::Faces).enumerate() {
        let mut s = Surface {
            plane: None,
            texinfo: None,
            flags: 0,
            firstedge: 0,
            numedges: 0,
            texturemins: [0; 2],
            extents: [0; 2],
            styles: [0; 4],
            light_offset: None,
            mins: [0.0; 3],
            maxs: [0.0; 3],
            origin: [0.0; 3],
            bevel: None,
        };
        let firstedge = i32_at(r, 4);
        let numedges = i32::from(i16_at(r, 8));
        let end = firstedge.checked_add(numedges).ok_or_else(|| oor(format!("face {i}: edge range overflows")))?;
        if end > geo.surfedges.len() as i32 {
            warnings.push(format!("bad surface {i} from {nface}"));
            out.push(s);
            continue;
        }
        // **Deviation (safety):** the engine keeps a negative edge count, then sizes the face's bevel allocation
        // with it (`Mod_CreateFaceBevels`, `:1712-1725`) and writes past it; a negative first edge with edges
        // reads before the surfedges. A negative first edge without edges reads nothing and is kept.
        if numedges < 0 || (firstedge < 0 && numedges > 0) {
            return Err(oor(format!("face {i}: edge range {firstedge}+{numedges}")));
        }
        s.firstedge = firstedge;
        s.numedges = numedges;
        if i16_at(r, 2) != 0 {
            s.flags |= surf::PLANEBACK;
        }
        let pn = u16_at(r, 0) as usize;
        if pn >= geo.planes.len() {
            return Err(oor(format!("face {i}: plane {pn}")));
        }
        s.plane = Some(PlaneId(pn as u32));
        let ti = i16_at(r, 10);
        let t = usize::try_from(ti).ok().and_then(|k| texinfo.get(k)).ok_or_else(|| oor(format!("face {i}: texinfo {ti}")))?;
        s.texinfo = Some(TexInfoId(ti as u32));
        s.styles.copy_from_slice(&r[12..16]);
        let lightofs = i32_at(r, 16);
        let texture = &textures[t.texture.index()];
        let name = texture.name();
        if name.starts_with(b"sky") {
            s.flags |= surf::DRAWSKY;
        }
        if looks_like_water(name) {
            s.flags |= surf::DRAWTURB;
        }
        if name.starts_with(b"scroll") || t.flags & tex::SCROLL != 0 {
            s.flags |= surf::CONVEYOR;
        }
        if name.starts_with(b"{scroll") {
            s.flags |= surf::CONVEYOR | surf::TRANSPARENT;
        }
        if name.first() == Some(&b'{') {
            s.flags |= surf::TRANSPARENT;
        }
        if t.flags & tex::SPECIAL != 0 {
            s.flags |= surf::DRAWTILED;
        }
        surface_bounds(geo, &mut s)?;
        let light_extents = surface_extents(geo, &mut s, t)?;
        s.bevel = Some(face_bevels(geo, &s, texture)?);
        // The second light offset after the first, to detect the bytes per sample.
        if test_lightsize > 0 && lightofs != -1 && lightofs > prev_lightofs && lightofs < next_lightofs {
            next_lightofs = lightofs;
        }
        if lightofs != -1 && test_lightsize == -1 {
            let ss = sample_size(t);
            let smax = i32::from(light_extents[0]) / ss + 1;
            let tmax = i32::from(light_extents[1]) / ss + 1;
            let styles = s.styles.iter().take_while(|&&st| st != 255).count() as i32;
            test_lightsize = smax.wrapping_mul(tmax).wrapping_mul(styles);
            prev_lightofs = lightofs;
            next_lightofs = 99_999_999;
        }
        out.push(s);
    }
    if test_lightsize > 0 && prev_lightofs != -1 && next_lightofs != -1 && next_lightofs != 99_999_999 {
        // C `int` arithmetic, which wraps on the engine's targets.
        let span = next_lightofs.wrapping_sub(prev_lightofs) as f32;
        let mut samples = span / test_lightsize as f32;
        if samples != f2i(samples) as f32 {
            test_lightsize = test_lightsize.wrapping_add(3) & !3;
            samples = span / test_lightsize as f32;
        }
        if samples == 1.0 || samples == 3.0 {
            if samples_n != f2i(samples) {
                warnings.push(format!("detected light sample count: {samples}"));
            }
            samples_n = f2i(samples).max(1);
        } else {
            warnings.push(format!("lighting invalid samplecount: {samples}, defaulting to {samples_n}"));
        }
    }
    Ok((out, samples_n as u32))
}

/// `Mod_LoadLighting` (`:3883-3962`) without the data: whether the engine holds coloured light, and each
/// face's byte offset into its RGB copy. With one byte per sample the engine looks for a `.lit` file or a BSPX
/// `RGBLIGHTING` lump; `csrs-bsp` reads neither and reports monochrome light, which the engine expands to RGB.
fn load_lighting(raw: &Raw, surfaces: &mut [Surface], samples: u32) -> bool {
    if !raw.present(Lump::Lighting) {
        return false;
    }
    for (s, r) in surfaces.iter_mut().zip(raw.records(Lump::Faces)) {
        let lightofs = i32_at(r, 16);
        if lightofs != -1 {
            // `lightdata + lightofs / samples` on a 3-byte type.
            s.light_offset = Some((lightofs / samples as i32).wrapping_mul(3));
        }
    }
    samples == 3
}

/// `Mod_LoadMarkSurfaces` (`:2537-2577`): an index that is negative as 16 bits is fixed up to surface 0 while
/// the map has at most 32767 surfaces; any other bad index stops the engine.
fn load_marksurfaces(raw: &Raw, nsurf: usize, warnings: &mut Vec<String>) -> Result<Vec<SurfaceId>, Error> {
    raw.records(Lump::MarkSurfaces)
        .enumerate()
        .map(|(i, r)| {
            let v = u16_at(r, 0);
            if nsurf <= i16::MAX as usize && (v as i16) < 0 {
                // **Deviation (safety):** without surfaces the engine's fixed-up pointer names nothing, and
                // `Mod_LoadLeafs` writes through it.
                if nsurf == 0 {
                    return Err(oor(format!("mark surface {i} fixed up to surface 0 of none")));
                }
                warnings.push(format!("fixing up bad surface number {v} at {i}"));
                return Ok(SurfaceId(0));
            }
            if usize::from(v) >= nsurf {
                return Err(Error::Host(format!("Mod_LoadMarkSurfaces: bad surface number {v} at {i} (max {nsurf})")));
            }
            Ok(SurfaceId(u32::from(v)))
        })
        .collect()
}

/// `Mod_LoadLeafs` (`:3546-3650`).
fn load_leafs(
    raw: &Raw,
    world: bool,
    submodels: &[SubModel],
    visdata: &[u8],
    marks: &[SurfaceId],
    surfaces: &mut [Surface],
    warnings: &mut Vec<String>,
) -> Result<Vec<Leaf>, Error> {
    let visclusters = if world { submodels[0].visleafs } else { 0 };
    let mut out = Vec::with_capacity(raw.count(Lump::Leafs));
    for (i, r) in raw.records(Lump::Leafs).enumerate() {
        let contents = i32_at(r, 0);
        let p = i32_at(r, 4);
        let first = u32::from(u16_at(r, 20));
        let count = u32::from(u16_at(r, 22));
        let mut cluster = -1;
        if world {
            cluster = i as i32 - 1;
            if cluster >= visclusters {
                cluster = -1;
            }
            if p >= 0 && cluster >= 0 && !visdata.is_empty() && p as usize >= visdata.len() {
                warnings.push(format!("Mod_LoadLeafs: invalid visofs for leaf #{i}"));
            }
        }
        // The pointer the engine finally stores, whatever the check above said: null for -1, and for 0
        // without visibility data (null + 0).
        let vis = if p == -1 || (visdata.is_empty() && p == 0) { None } else { Some(p) };
        if contents != contents::EMPTY {
            for j in 0..count {
                let m = marks.get((first + j) as usize).ok_or_else(|| oor(format!("leaf {i}: mark surface {}", first + j)))?;
                surfaces[m.index()].flags |= surf::UNDERWATER;
            }
        }
        out.push(Leaf {
            contents,
            mins: [i16_at(r, 8), i16_at(r, 10), i16_at(r, 12)].map(f32::from),
            maxs: [i16_at(r, 14), i16_at(r, 16), i16_at(r, 18)].map(f32::from),
            parent: None,
            vis,
            firstmarksurface: first,
            nummarksurfaces: count,
            cluster,
            ambient: r[24..28].try_into().unwrap(),
        });
    }
    if world && out[0].contents != contents::SOLID {
        return Err(Error::Host("Mod_LoadLeafs: leaf 0 is not CONTENTS_SOLID".into()));
    }
    Ok(out)
}

/// `Mod_LoadNodes` (`:3438-3544`), version 30 branch: children are plain pointers.
fn load_nodes(raw: &Raw, nplanes: usize, nleafs: usize) -> Result<Vec<Node>, Error> {
    let nnodes = raw.count(Lump::Nodes);
    raw.records(Lump::Nodes)
        .enumerate()
        .map(|(i, r)| {
            let pn = i32_at(r, 0);
            if pn < 0 || pn as usize >= nplanes {
                return Err(oor(format!("node {i}: plane {pn}")));
            }
            let mut children = [Child::Node(NodeId(0)); 2];
            for (j, c) in children.iter_mut().enumerate() {
                let p = i32::from(i16_at(r, 4 + 2 * j));
                *c = if p >= 0 {
                    if p as usize >= nnodes {
                        return Err(oor(format!("node {i}: child node {p}")));
                    }
                    Child::Node(NodeId(p as u32))
                } else {
                    let l = (-1 - p) as usize;
                    if l >= nleafs {
                        return Err(oor(format!("node {i}: child leaf {l}")));
                    }
                    Child::Leaf(LeafId(l as u32))
                };
            }
            Ok(Node {
                plane: PlaneId(pn as u32),
                children,
                parent: None,
                mins: [i16_at(r, 8), i16_at(r, 10), i16_at(r, 12)].map(f32::from),
                maxs: [i16_at(r, 14), i16_at(r, 16), i16_at(r, 18)].map(f32::from),
                firstsurface: u16_at(r, 20),
                numsurfaces: u16_at(r, 22),
            })
        })
        .collect()
}

/// `Mod_SetParent` (`:1768-1782`) from node 0, depth first, child 0 before child 1; a node reached twice
/// keeps the last parent. **Deviation (safety):** a cycle, or a leaf whose contents are not negative (the
/// engine would walk it as a node), is refused.
fn set_parents(nodes: &mut [Node], leafs: &mut [Leaf]) -> Result<(), Error> {
    if nodes.is_empty() {
        return Ok(());
    }
    let mut stack = vec![(Child::Node(NodeId(0)), None::<NodeId>, 0usize)];
    let mut visits = 0usize;
    while let Some((c, parent, depth)) = stack.pop() {
        visits += 1;
        if depth > nodes.len() {
            return Err(oor("node tree has a cycle"));
        }
        if visits > 1 << 24 {
            // The engine's recursion would visit every path through a graph whose nodes are shared.
            return Err(oor("node graph has too many paths"));
        }
        match c {
            Child::Leaf(l) => {
                let leaf = &mut leafs[l.index()];
                if leaf.contents >= 0 {
                    return Err(oor(format!("leaf {} has contents {} and would be walked as a node", l.0, leaf.contents)));
                }
                leaf.parent = parent;
            }
            Child::Node(n) => {
                let node = &mut nodes[n.index()];
                node.parent = parent;
                stack.push((node.children[1], Some(n), depth + 1));
                stack.push((node.children[0], Some(n), depth + 1));
            }
        }
    }
    Ok(())
}

/// `Mod_LoadClipnodes` (`:3785-3828`) and the 16-bit copy `Mod_SetupHull` makes for hull 1 (`:1996-2006`):
/// children read as unsigned, those past the count wrapped down by 65536 (the aguirRe fix), then stored in
/// 16 bits. The wrap is kept to follow the engine, but the 16-bit store undoes it: the result is always the
/// file's 16 bits read as signed (a mutation test confirms the two are equivalent).
fn load_clipnodes(raw: &Raw) -> Vec<ClipNode> {
    let n = raw.count(Lump::ClipNodes) as i32;
    raw.records(Lump::ClipNodes)
        .map(|r| {
            let child = |k: usize| {
                let mut c = i32::from(u16_at(r, 4 + 2 * k));
                if c >= n {
                    c -= 65536;
                }
                c as i16
            };
            ClipNode { planenum: i32_at(r, 0), children: [child(0), child(1)] }
        })
        .collect()
}

/// `Mod_MakeHull0` (`:1876-1930`): one clip node per node; a leaf child becomes its contents, stored in 16 bits
/// (`mclipnode16_t`, `:1908-1925`). **Deviation (safety):** contents below -32768 would wrap to a positive child,
/// which traces read as a node index past the node array; such a leaf is refused.
fn make_hull0(nodes: &[Node], leafs: &[Leaf]) -> Result<Vec<ClipNode>, Error> {
    nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut children = [0i16; 2];
            for (j, c) in n.children.iter().enumerate() {
                children[j] = match *c {
                    Child::Node(k) => k.0 as i16,
                    Child::Leaf(l) if leafs[l.index()].contents < 0 => {
                        i16::try_from(leafs[l.index()].contents).map_err(|_| oor(format!("node {i}: leaf {} contents do not fit hull 0", l.0)))?
                    }
                    Child::Leaf(l) => return Err(oor(format!("node {i}: leaf {} with contents >= 0", l.0))),
                };
            }
            Ok(ClipNode { planenum: n.plane.0 as i32, children })
        })
        .collect()
}

/// `CountClipNodes16_r` (`:1784-1795`): adds one per node reached (a node reached twice counts twice) and
/// stops the engine at `MAX_MAP_CLIPNODES_HLBSP`.
fn count_clipnodes(hull0: &[ClipNode], start: i32, last: &mut i32) -> Result<(), Error> {
    let mut stack = vec![start];
    while let Some(n) = stack.pop() {
        if n < 0 {
            continue;
        }
        if *last == MAX_CLIPNODES_HLBSP {
            return Err(Error::Host("CountClipNodes16_r: MAX_MAP_CLIPNODES_HLBSP limit exceeded".into()));
        }
        let c = hull0.get(n as usize).ok_or_else(|| oor(format!("hull 0 node {n}")))?;
        *last += 1;
        stack.push(i32::from(c.children[1]));
        stack.push(i32::from(c.children[0]));
    }
    Ok(())
}

/// `Mod_SetupSubmodels` (`:2110-2205`) with `Mod_SetupHull` (`:1936-2038`). The engine fills the world's
/// `model_t`, then for each further submodel copies the previous one and changes it, so whatever a step leaves
/// alone is inherited from the model before (a hull whose head node is out of range keeps the previous clip
/// node array, with null planes).
fn setup_submodels(bsp: &Bsp, submodels: &mut [SubModel], colored: bool, opt: &LoadOptions) -> Result<Vec<Model>, Error> {
    let nclip = bsp.clipnodes.len() as i32;
    let mut cur = Model {
        flags: if colored { model_flags::COLORED_LIGHTING } else { 0 },
        mins: [0.0; 3],
        maxs: [0.0; 3],
        radius: 0.0,
        firstmodelsurface: 0,
        nummodelsurfaces: 0,
        numleafs: 0,
        hulls: [Hull::default(); 4],
    };
    cur.hulls[0] = Hull { clipnodes: ClipSource::Hull0, planes: true, firstclipnode: 0, lastclipnode: bsp.nodes.len() as i32 - 1, ..Hull::default() };
    // The clip-node array of the world's hull 1, which hulls 1-3 of every later model share.
    let mut world_hull1 = ClipSource::None;
    // Engine hull j takes player hull PLAYER[j] (`:1940-1955`).
    const PLAYER: [usize; 4] = [0, 0, 3, 1];
    let mut out = Vec::with_capacity(submodels.len());
    for (i, sm) in submodels.iter_mut().enumerate() {
        let bm = sm.clone();
        cur.hulls[0].firstclipnode = bm.headnode[0];
        cur.hulls[0].lastclipnode = bm.headnode[0];
        count_clipnodes(&bsp.hull0, bm.headnode[0], &mut cur.hulls[0].lastclipnode)?;
        for j in 1..4 {
            let h = &mut cur.hulls[j];
            h.clip_mins = opt.hulls.mins[PLAYER[j]];
            h.clip_maxs = opt.hulls.maxs[PLAYER[j]];
            if h.clip_mins.iter().chain(&h.clip_maxs).all(|&c| c == 0.0) {
                continue; // no hull specified
            }
            h.firstclipnode = 0;
            h.lastclipnode = 0;
            h.planes = false;
            let headnode = bm.headnode[j];
            if headnode >= nclip {
                continue; // "ZHLT weird empty hulls"
            }
            h.planes = true;
            h.firstclipnode = headnode;
            h.lastclipnode = nclip - 1;
            if i == 0 && j == 1 {
                world_hull1 = ClipSource::ClipNodes;
            }
            h.clipnodes = world_hull1;
        }
        cur.firstmodelsurface = bm.firstface;
        cur.nummodelsurfaces = bm.numfaces;
        cur.mins = bm.mins;
        cur.maxs = bm.maxs;
        cur.radius = math::radius_from_bounds(cur.mins, cur.maxs);
        cur.numleafs = bm.visleafs;
        cur.flags = if colored { model_flags::COLORED_LIGHTING } else { 0 };
        if i != 0 {
            entities::find_model_origin(&bsp.entities, format!("*{i}").as_bytes(), &mut sm.origin)?;
            if sm.origin.iter().any(|&c| c != 0.0) {
                cur.flags |= model_flags::HAS_ORIGIN;
            }
            for k in 0..cur.nummodelsurfaces.max(0) {
                let idx = cur.firstmodelsurface.checked_add(k).filter(|&x| x >= 0).map(|x| x as usize);
                let s = idx.and_then(|x| bsp.surfaces.get(x)).ok_or_else(|| oor(format!("model {i}: surface {:?}", idx)))?;
                if s.flags & surf::CONVEYOR != 0 {
                    cur.flags |= model_flags::CONVEYOR;
                }
                if s.flags & surf::TRANSPARENT != 0 {
                    cur.flags |= model_flags::TRANSPARENT;
                }
                if s.flags & surf::DRAWTURB != 0 {
                    cur.flags |= model_flags::LIQUID;
                }
            }
        }
        out.push(cur.clone());
    }
    Ok(out)
}
