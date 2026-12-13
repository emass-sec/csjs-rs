// SPDX-License-Identifier: GPL-3.0-or-later
//! Studio models as the collision code sees them: the hitboxes and sequence boxes of a `.mdl`, and the
//! engine's hitbox hulls (`Mod_HullForStudio`, `engine/common/mod_studio.c:205-433`) with their cache.
//!
//! **The bones are the game's.** The engine asks the game library to set them up (`SV_StudioSetupBones` through
//! `Server_GetBlendingInterface`); ReGameDLL's version reads private player state (pitch and yaw blending, the gait
//! sequence and yaw, `dlls/animation.cpp:1054`, `:1147`, `:1180`). So this crate takes them through [`Bones`] and
//! owns only what the engine does with them: six planes per hitbox around its bone, the hitgroups, and the cache.
//!
//! **Engine state kept as state.** The engine's studio planes, hitgroups and cache are globals shared by the
//! movement and the server paths, and a cache hit returns planes computed by an earlier call. [`StudioHulls`]
//! holds the same state, so the same sequence of queries gives the same answers, quirks included (see
//! [`StudioHulls::hull_for_studio`]).

use std::cell::RefCell;

use csrs_bsp::Plane;

use crate::math::Vec3;
use crate::Error;

/// `STUDIO_TRACE_HITBOX` (`engine/studio.h:62`): the model asks for hitbox traces even with a box.
pub const STUDIO_TRACE_HITBOX: u32 = 1 << 9;
/// `MAXSTUDIOBONES` (`engine/studio.h`).
pub const MAX_STUDIO_BONES: usize = 128;
/// `STUDIO_CACHESIZE` (`mod_studio.c:41`).
const CACHE_SIZE: usize = 16;
/// The hitbox index ReGameDLL's shield uses (`mod_studio.c:414`, "CS stuff").
const SHIELD_HITBOX: usize = 21;

/// A bone's 3x4 matrix as the game writes it (`float[3][4]`: rotation columns 0-2, translation column 3).
pub type BoneMatrix = [[f32; 4]; 3];

/// A studio model in use by an entity: its index in [`Studio::models`] and its header flags (`model_t::flags`,
/// copied from `studiohdr_t::flags`, `mod_studio.c:1224`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StudioRef {
    pub id: u32,
    pub flags: u32,
}

impl StudioRef {
    /// `PM_AllowHitBoxTrace` (`pm_trace.c:24`): the model asks for hitboxes, or the point hull (`usehull` 2)
    /// is in use.
    pub fn allow_hitbox_trace(&self, usehull: i32) -> bool {
        self.flags & STUDIO_TRACE_HITBOX != 0 || usehull == 2
    }
}

/// `mstudiobbox_t` (32 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hitbox {
    pub bone: i32,
    pub group: i32,
    pub bbmin: Vec3,
    pub bbmax: Vec3,
}

/// What the world code reads of `mstudioseqdesc_t` (176 bytes): the sequence box (the client sphere test) and the
/// first blend range (`SV_StudioPlayerBlend`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sequence {
    pub bbmin: Vec3,
    pub bbmax: Vec3,
    pub blendstart: f32,
    pub blendend: f32,
}

/// The parts of a `.mdl` the world code reads. Layouts from the engine's `engine/studio.h` (field sizes measured
/// from the struct definitions: `studiohdr_t` flags at 136, bones at 140, hitboxes at 156/160, sequences at
/// 164/168; `mstudiobbox_t` 32 bytes; `mstudioseqdesc_t` 176 bytes with `bbmin` at 96 and the blend ranges at
/// 136/144).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StudioModel {
    pub flags: u32,
    pub numbones: usize,
    /// `Mod_StudioBodyVariations` (`mod_studio.c:965-982`): the product of every body part's `nummodels`, 1 with
    /// none; the engine's `model_t::numframes` for a studio model (`pfnModelFrames`). C multiplies `int`s; this
    /// wraps where C would overflow.
    pub body_variations: i32,
    pub hitboxes: Vec<Hitbox>,
    pub sequences: Vec<Sequence>,
}

fn rd_i32(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}
fn rd_f32(b: &[u8], at: usize) -> Option<f32> {
    rd_i32(b, at).map(|x| f32::from_bits(x as u32))
}
fn rd_v3(b: &[u8], at: usize) -> Option<Vec3> {
    Some([rd_f32(b, at)?, rd_f32(b, at + 4)?, rd_f32(b, at + 8)?])
}

/// `count` records of `size` bytes at `index`, all inside the file, or an error.
fn table(b: &[u8], count: i32, index: i32, size: usize, what: &'static str) -> Result<Vec<usize>, Error> {
    let (n, at) = (usize::try_from(count).map_err(|_| Error::Malformed(what))?, usize::try_from(index).map_err(|_| Error::Malformed(what))?);
    let end = n.checked_mul(size).and_then(|l| l.checked_add(at)).ok_or(Error::Malformed(what))?;
    if end > b.len() {
        return Err(Error::Malformed(what));
    }
    Ok((0..n).map(|i| at + i * size).collect())
}

impl StudioModel {
    /// Reads a studio model file (`IDST`, version 10). Every table is checked against the file; the engine
    /// checks only the header when it loads one.
    pub fn parse(b: &[u8]) -> Result<StudioModel, Error> {
        if b.get(..4) != Some(b"IDST") || rd_i32(b, 4) != Some(10) {
            return Err(Error::Malformed("not a version 10 studio model"));
        }
        let h = |at| rd_i32(b, at).ok_or(Error::Malformed("short studio header"));
        let numbones = usize::try_from(h(140)?).map_err(|_| Error::Malformed("negative bone count"))?;
        if numbones > MAX_STUDIO_BONES {
            return Err(Error::Malformed("more than MAXSTUDIOBONES bones"));
        }
        let mut hitboxes = Vec::new();
        for at in table(b, h(156)?, h(160)?, 32, "hitbox table outside the file")? {
            let hb = Hitbox { bone: h(at)?, group: h(at + 4)?, bbmin: rd_v3(b, at + 8).unwrap_or_default(), bbmax: rd_v3(b, at + 20).unwrap_or_default() };
            if usize::try_from(hb.bone).map_or(true, |x| x >= numbones) {
                return Err(Error::Malformed("hitbox on a bone the model does not have"));
            }
            hitboxes.push(hb);
        }
        if hitboxes.len() > MAX_STUDIO_BONES {
            return Err(Error::Malformed("more than MAXSTUDIOBONES hitboxes"));
        }
        let mut sequences = Vec::new();
        for at in table(b, h(164)?, h(168)?, 176, "sequence table outside the file")? {
            let f = |o| rd_f32(b, at + o).unwrap_or_default();
            sequences.push(Sequence { bbmin: rd_v3(b, at + 96).unwrap_or_default(), bbmax: rd_v3(b, at + 108).unwrap_or_default(), blendstart: f(136), blendend: f(144) });
        }
        // `mstudiobodyparts_t`: name[64], `nummodels` at 64, 76 bytes each.
        let mut body_variations = 1i32;
        for at in table(b, h(204)?, h(208)?, 76, "body part table outside the file")? {
            body_variations = body_variations.wrapping_mul(h(at + 64)?);
        }
        Ok(StudioModel { flags: h(136)? as u32, numbones, body_variations, hitboxes, sequences })
    }
}

/// One bone setup request: the arguments of `SV_StudioSetupBones` as the engine passes them (the pitch already
/// negated, `mod_studio.c:397`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoneRequest {
    pub model: StudioRef,
    pub frame: f32,
    pub sequence: i32,
    pub angles: Vec3,
    pub origin: Vec3,
    pub controller: [u8; 4],
    pub blending: [u8; 2],
    /// -1: every bone.
    pub ibone: i32,
    /// The entity, `None` for the movement code's physents.
    pub edict: Option<u32>,
}

/// The game's bone setup. ReGameDLL's runs through the C adapter, a native game implements it itself, and tests
/// replay recorded bones.
pub trait Bones {
    /// The model's `numbones` matrices for `req` (at least as many as its hitboxes reference).
    ///
    /// Takes `&self`: the engine may ask during any query, while the game is borrowed elsewhere. A source that
    /// keeps state (a recording, a log) uses interior mutability.
    fn setup_bones(&self, req: &BoneRequest) -> Result<Vec<BoneMatrix>, Error>;
    /// The engine registered a studio model as `id` (`Mod_ForName` at a precache), with the file it read it from
    /// (`None` for a model built in memory). A source that needs the model itself keeps it: the game library's takes
    /// a `model_t` and reads the file's bytes through `Mod_Extradata`. Ids restart at each map; a later registration
    /// of the same id replaces the earlier one.
    fn model_registered(&self, _id: u32, _path: &str, _file: Option<&[u8]>) {}
}

/// The bone source of a world without a game: every hitbox trace is refused.
#[derive(Debug, Default)]
pub struct NoBones;

impl Bones for NoBones {
    fn setup_bones(&self, _: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
        Err(Error::Unsupported("studio hitbox trace without a bone source"))
    }
}

#[derive(Clone, Debug, Default)]
struct CacheEntry {
    model: Option<u32>,
    frame: f32,
    sequence: i32,
    angles: Vec3,
    origin: Vec3,
    size: Vec3,
    controller: [u8; 4],
    blending: [u8; 2],
    planes: Vec<Plane>,
    hitgroups: Vec<i32>,
    numhitboxes: usize,
}

/// The engine's studio hull globals (`studio_planes`, `studio_hull_hitgroup`, the cache, `mod_studio.c:41-60`).
#[derive(Clone, Debug)]
pub struct StudioHulls {
    /// `r_studiocache` (`model.c:31`, default 1).
    pub cache_enabled: bool,
    planes: Vec<Plane>,
    hitgroups: Vec<i32>,
    cache: Vec<CacheEntry>,
    current: usize,
    current_hull: usize,
}

impl Default for StudioHulls {
    fn default() -> Self {
        StudioHulls {
            cache_enabled: true,
            planes: vec![Plane::default(); MAX_STUDIO_BONES * 6],
            hitgroups: vec![0; MAX_STUDIO_BONES],
            cache: vec![CacheEntry::default(); CACHE_SIZE],
            current: 0,
            current_hull: 0,
        }
    }
}

/// The result of `Mod_HullForStudio`: `numhitboxes` box hulls, hull `i` bounded by `planes[6 i..6 i + 6]`, and
/// the hitgroup array as it stands after the call (`Mod_HitgroupForStudioHull` reads it later).
#[derive(Clone, Debug, PartialEq)]
pub struct StudioHullSet {
    pub planes: Vec<Plane>,
    pub hitgroups: Vec<i32>,
    pub numhitboxes: usize,
}

impl StudioHullSet {
    /// Hull `i`: the box clip nodes over this hitbox's six planes (`Mod_InitStudioHull`, `mod_studio.c:212-224`).
    pub fn hull(&self, i: usize) -> crate::hull::Hull<'_> {
        crate::hull::Hull { clipnodes: &crate::hull::BOX_CLIPNODES, planes: Some(&self.planes[i * 6..i * 6 + 6]), firstclipnode: 0, lastclipnode: 5 }
    }

    /// The trace through the hitboxes, in the hull's frame: one hitbox is a plain trace (the hitgroup is not set);
    /// more are traced one by one, the first, any solid one or a nearer one replacing the result (a result that
    /// started solid stays so), and the hitgroup is the last replacing hitbox's (`SV_ClipMoveToEntity`,
    /// `sv_world.c:890-916`; `PM_PlayerTraceExt`, `pm_trace.c:451-491`). With none, the movement code clears
    /// `allsolid` (`movement`) and the server does not, and reads hitgroup 0's slot.
    pub fn trace(&self, start_l: Vec3, end_l: Vec3, end: Vec3, movement: bool) -> Result<crate::Trace, Error> {
        let mut t = crate::Trace::init(end);
        match self.numhitboxes {
            0 if movement => t.allsolid = false,
            1 => self.hull(0).trace(start_l, end_l, &mut t)?,
            n => {
                let mut last = 0;
                for i in 0..n {
                    let mut th = crate::Trace::init(end);
                    self.hull(i).trace(start_l, end_l, &mut th)?;
                    if i == 0 || th.allsolid || th.startsolid || th.fraction < t.fraction {
                        let was = t.startsolid;
                        t = th;
                        if was {
                            t.startsolid = true;
                        }
                        last = i;
                    }
                }
                t.hitgroup = self.hitgroups[last];
            }
        }
        Ok(t)
    }
}

/// `DotProductFabs` (`xash3d_mathlib.h:97`).
fn dot_fabs(a: Vec3, b: Vec3) -> f32 {
    (a[0] * b[0]).abs() + (a[1] * b[1]).abs() + (a[2] * b[2]).abs()
}

impl StudioHulls {
    /// `Mod_ClearStudioCache` (`mod_studio.c:250-258`).
    pub fn clear_cache(&mut self) {
        self.cache.iter_mut().for_each(|e| *e = CacheEntry::default());
        self.current_hull = 0;
        self.current = 0;
    }

    /// `Mod_HullForStudio` (`mod_studio.c:371-433`). `edict` is the entity and its `gamestate`, `None` for a physent.
    ///
    /// Kept as the engine does it:
    /// - the cache key is model, frame, sequence, angles, origin, size, controller and blending, compared with
    ///   `==` (so `-0.0` matches `0.0` and a NaN never matches). It holds neither the entity nor `gamestate`.
    /// - with `gamestate == 1` (ReGameDLL: a player without a shield), hitbox 21 is skipped and the count drops by
    ///   one. The skipped slot keeps whatever planes and hitgroup the previous call left there, and the last
    ///   hitbox is the one that drops out. This matters only for models with more than 22 hitboxes.
    #[allow(clippy::too_many_arguments)]
    pub fn hull_for_studio(&mut self, model: StudioRef, m: &StudioModel, bones: &dyn Bones, frame: f32, sequence: i32, angles: Vec3, origin: Vec3, size: Vec3, controller: [u8; 4], blending: [u8; 2], edict: Option<(u32, i32)>) -> Result<StudioHullSet, Error> {
        if self.cache_enabled {
            for i in 0..CACHE_SIZE {
                let e = &self.cache[(self.current.wrapping_sub(i)) & (CACHE_SIZE - 1)];
                if e.model == Some(model.id) && e.frame == frame && e.sequence == sequence && e.angles == angles && e.origin == origin && e.size == size && e.controller == controller && e.blending == blending {
                    let n = e.numhitboxes;
                    self.planes[..n * 6].copy_from_slice(&e.planes);
                    self.hitgroups[..n].copy_from_slice(&e.hitgroups);
                    return Ok(self.snapshot(n));
                }
            }
        }
        let mut angles2 = angles;
        angles2[0] = -angles2[0]; // stupid quake bug
        let req = BoneRequest { model, frame, sequence, angles: angles2, origin, controller, blending, ibone: -1, edict: edict.map(|e| e.0) };
        let bonemats = bones.setup_bones(&req)?;
        let skip_shield = edict.is_some_and(|e| e.1 == 1);
        for (i, hb) in m.hitboxes.iter().enumerate() {
            if skip_shield && i == SHIELD_HITBOX {
                continue;
            }
            self.hitgroups[i] = hb.group;
            let bone = usize::try_from(hb.bone).ok().and_then(|b| bonemats.get(b)).ok_or(Error::Malformed("bone setup returned too few bones"))?;
            let j = i * 6;
            for (k, (axis, offset)) in [(0, hb.bbmax[0]), (0, hb.bbmin[0]), (1, hb.bbmax[1]), (1, hb.bbmin[1]), (2, hb.bbmax[2]), (2, hb.bbmin[2])].into_iter().enumerate() {
                self.planes[j + k] = hull_plane(j + k, bone, axis, offset, size);
            }
        }
        let n = if skip_shield { m.hitboxes.len().saturating_sub(1) } else { m.hitboxes.len() };
        if self.cache_enabled {
            self.add_to_cache(model.id, frame, sequence, angles, origin, size, controller, blending, n);
        }
        Ok(self.snapshot(n))
    }

    fn snapshot(&self, n: usize) -> StudioHullSet {
        StudioHullSet { planes: self.planes[..n * 6].to_vec(), hitgroups: self.hitgroups.clone(), numhitboxes: n }
    }

    /// `Mod_AddToStudioCache` (`mod_studio.c:264-292`).
    #[allow(clippy::too_many_arguments)]
    fn add_to_cache(&mut self, model: u32, frame: f32, sequence: i32, angles: Vec3, origin: Vec3, size: Vec3, controller: [u8; 4], blending: [u8; 2], n: usize) {
        if n + self.current_hull >= MAX_STUDIO_BONES {
            self.clear_cache();
        }
        self.current = self.current.wrapping_add(1);
        let planes = self.planes[..n * 6].to_vec();
        let hitgroups = self.hitgroups[..n].to_vec();
        self.cache[self.current & (CACHE_SIZE - 1)] = CacheEntry { model: Some(model), frame, sequence, angles, origin, size, controller, blending, planes, hitgroups, numhitboxes: n };
        self.current_hull += n;
    }
}

/// `Mod_SetStudioHullPlane` (`mod_studio.c:347-364`): the bone's `axis` column as the normal, its distance through
/// the bone's origin plus the box's `offset`, widened by the trace box's half `size` (odd planes are the mins side).
fn hull_plane(planenum: usize, bone: &BoneMatrix, axis: usize, offset: f32, size: Vec3) -> Plane {
    let normal = [bone[0][axis], bone[1][axis], bone[2][axis]];
    let mut dist = (normal[0] * bone[0][3]) + (normal[1] * bone[1][3]) + (normal[2] * bone[2][3]) + offset;
    if planenum & 1 == 1 {
        dist -= dot_fabs(normal, size);
    } else {
        dist += dot_fabs(normal, size);
    }
    Plane { normal, dist, kind: 5, signbits: 0 }
}

/// The world's studio models, the engine's studio state and the game's bone source, shared by the movement and
/// the server queries (as the engine's globals are).
#[derive(Default)]
pub struct Studio {
    pub models: Vec<StudioModel>,
    /// Each model's precache path, by the same index (empty for a model a test built without one).
    pub names: Vec<String>,
    pub hulls: RefCell<StudioHulls>,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio").field("models", &self.models.len()).finish_non_exhaustive()
    }
}

impl Studio {
    pub fn model(&self, r: StudioRef) -> Result<&StudioModel, Error> {
        self.models.get(r.id as usize).ok_or(Error::Malformed("studio model id out of range"))
    }

    /// [`StudioHulls::hull_for_studio`] with this world's state and the caller's bone source (the game's, reached
    /// through the entity view: [`crate::sv::Entities::bones`]).
    #[allow(clippy::too_many_arguments)]
    pub fn hull_for_studio(&self, bones: &dyn Bones, model: StudioRef, frame: f32, sequence: i32, angles: Vec3, origin: Vec3, size: Vec3, controller: [u8; 4], blending: [u8; 2], edict: Option<(u32, i32)>) -> Result<StudioHullSet, Error> {
        let m = self.model(model)?;
        let mut hulls = self.hulls.try_borrow_mut().map_err(|_| Error::Malformed("studio state re-entered"))?;
        hulls.hull_for_studio(model, m, bones, frame, sequence, angles, origin, size, controller, blending, edict)
    }
}

/// `ClearBounds` (`public/xash3d_mathlib.h:403-408`): a box no point is outside.
const BOGUS: f32 = 999_999.0;

/// One running box with its point count, as `Mod_StudioBoundVertex` (`mod_studio.c:804-816`) keeps it: the first
/// point after a reset starts from the bogus box, every point widens it.
struct Bound {
    mins: Vec3,
    maxs: Vec3,
    count: u32,
}

impl Bound {
    /// Starts zeroed, as `Mod_StudioComputeBounds` clears its boxes (`VectorClear`), not bogus.
    fn new() -> Self {
        Bound { mins: [0.0; 3], maxs: [0.0; 3], count: 0 }
    }
    fn add(&mut self, v: Vec3) {
        if self.count == 0 {
            self.mins = [BOGUS; 3];
            self.maxs = [-BOGUS; 3];
        }
        // `AddPointToBounds` (`:443-453`): two separate tests per axis.
        for i in 0..3 {
            if v[i] < self.mins[i] {
                self.mins[i] = v[i];
            }
            if v[i] > self.maxs[i] {
                self.maxs[i] = v[i];
            }
        }
        self.count += 1;
    }
}

/// `mstudiobone_t` (`engine/studio.h:320-354`, 112 bytes): `value[6]` after the name (32), parent, an unused word
/// and six controllers; `scale[6]` after it.
const BONE_VALUE: usize = 32 + 4 + 4 + 6 * 4;
const BONE_SCALE: usize = BONE_VALUE + 6 * 4;

fn rd_i16(b: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

/// `R_StudioCalcBones` (`public/xash3d_mathlib.c:423-498`) as `Mod_StudioComputeBounds` calls it: frame `frame`,
/// no interpolation (`s` 0), no controllers, no rotation. The position of the bone record at `bone`, animated by
/// the animation record at `anim` (offsets from it to run-length encoded values, `mstudioanimvalue_t`: a pair of
/// bytes `valid`, `total`, followed by `valid` shorts). `None` where C would read outside the file.
fn bone_position(b: &[u8], bone: usize, anim: usize, frame: i32) -> Option<Vec3> {
    let mut v1 = [0f32; 3];
    let mut v2 = [0f32; 3];
    for i in 0..3 {
        let value = rd_f32(b, bone + BONE_VALUE + 4 * i)?;
        let scale = rd_f32(b, bone + BONE_SCALE + 4 * i)?;
        let offset = usize::from(u16::from_le_bytes(b.get(anim + 2 * i..anim + 2 * i + 2)?.try_into().ok()?));
        if offset == 0 {
            v1[i] = value;
            v2[i] = value;
            continue;
        }
        // `panimvalue` as an index of 2-byte slots from `base`.
        let base = anim + offset;
        let num = |slot: usize| -> Option<(i32, i32)> {
            let at = base.checked_add(slot.checked_mul(2)?)?;
            Some((i32::from(*b.get(at)?), i32::from(*b.get(at + 1)?)))
        };
        let val = |slot: usize| -> Option<f32> { Some(f32::from(rd_i16(b, base.checked_add(slot.checked_mul(2)?)?)?)) };
        let mut p = 0usize;
        let mut j = frame;
        let (mut valid, mut total) = num(p)?;
        if total < valid {
            j = 0;
        }
        while total <= j {
            j -= total;
            p = p.checked_add(usize::try_from(valid).ok()? + 1)?;
            (valid, total) = num(p)?;
            if total < valid {
                j = 0;
            }
            // A run of zero frames never ends the walk in C either; a file cannot hold more runs than slots.
            if p > b.len() {
                return None;
            }
        }
        let ju = usize::try_from(j).ok()?;
        let vu = usize::try_from(valid).ok()?;
        // The second value only feeds an interpolation by 0, so it cannot change the position (a short is always
        // finite; at most the sign of a zero, which no comparison sees). At the last frame of a run C reads it two
        // slots past the run, which can be past the end of the file: then the first value stands in.
        let (a, c);
        if valid > j {
            a = val(p + ju + 1)?;
            c = if valid > j + 1 {
                val(p + ju + 2).unwrap_or(a)
            } else if total > j + 1 {
                a
            } else {
                val(p + vu + 2).unwrap_or(a)
            };
        } else {
            a = val(p + vu)?;
            c = if total > j + 1 { a } else { val(p + vu + 2).unwrap_or(a) };
        }
        v1[i] = value + a * scale;
        v2[i] = value + c * scale;
    }
    // `VectorLerp(v1, 0, v2)` when they differ: `v1 + 0 * (v2 - v1)`, kept literally (it can turn -0 into +0).
    if v1 != v2 {
        Some([0, 1, 2].map(|i| v1[i] + 0.0 * (v2[i] - v1[i])))
    } else {
        Some(v1)
    }
}

/// `Mod_StudioComputeBounds` (`engine/common/mod_studio.c:840-910`) with every sequence, as `Mod_GetStudioBounds`
/// (`:914-937`) uses it for the same-bounds consistency check (`sv_custom.c:223-229`). `None` for a file that is
/// not a studio model or that C would read past the end of.
///
/// The box is the C one, quirks included:
/// - every vertex of every model of every body part;
/// - per sequence in group 0 (the others are skipped), each bone's position at each frame, but always with the
///   **first** bone's animation record (`panim` is not advanced per bone, `:900`);
/// - that sequence's bone box then adds one point: half its extent (`(maxs - mins) / 2`, not its centre,
///   `Mod_StudioAccumulateBoneVerts`, `:823-838`).
pub fn studio_bounds(b: &[u8]) -> Option<(Vec3, Vec3)> {
    if b.get(..4) != Some(b"IDST") {
        return None;
    }
    let h = |at| rd_i32(b, at);
    let at = |x: i32| usize::try_from(x).ok();
    let mut verts = Bound::new();
    let mut bones = Bound::new();
    let (numbodyparts, bodypartindex) = (h(204)?, at(h(208)?)?);
    for i in 0..usize::try_from(numbodyparts).unwrap_or(0) {
        let part = bodypartindex.checked_add(i * 76)?;
        let (nummodels, modelindex) = (h(part + 64)?, at(h(part + 72)?)?);
        for j in 0..usize::try_from(nummodels).unwrap_or(0) {
            let m = modelindex.checked_add(j * 112)?;
            let (numverts, vertindex) = (h(m + 80)?, at(h(m + 88)?)?);
            for k in 0..usize::try_from(numverts).unwrap_or(0) {
                verts.add(rd_v3(b, vertindex.checked_add(k * 12)?)?);
            }
        }
    }
    let (numbones, boneindex) = (h(140)?, at(h(144)?)?);
    let (numseq, seqindex) = (h(164)?, at(h(168)?)?);
    for i in 0..usize::try_from(numseq).unwrap_or(0) {
        let seq = seqindex.checked_add(i * 176)?;
        if h(seq + 156)? != 0 {
            continue;
        }
        let anim = at(h(seq + 124)?)?;
        let numframes = h(seq + 56)?;
        for j in 0..usize::try_from(numbones).unwrap_or(0) {
            let bone = boneindex.checked_add(j * 112)?;
            for k in 0..numframes.max(0) {
                bones.add(bone_position(b, bone, anim, k)?);
            }
        }
        if bones.count > 0 {
            verts.add([0, 1, 2].map(|a| (bones.maxs[a] - bones.mins[a]) * 0.5));
            bones = Bound::new();
        }
    }
    Some((verts.mins, verts.maxs))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Identity(std::cell::Cell<usize>);
    impl Bones for Identity {
        fn setup_bones(&self, _: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
            self.0.set(self.0.get() + 1);
            Ok(vec![[[1.0, 0.0, 0.0, 10.0], [0.0, 1.0, 0.0, 20.0], [0.0, 0.0, 1.0, 30.0]]; 2])
        }
    }

    fn model(n: usize) -> StudioModel {
        let hb = |i: usize| Hitbox { bone: (i % 2) as i32, group: i as i32 + 100, bbmin: [-1.0; 3], bbmax: [2.0; 3] };
        StudioModel { flags: 0, numbones: 2, body_variations: 1, hitboxes: (0..n).map(hb).collect(), sequences: vec![] }
    }

    /// A minimal studio file: one body part with one model of the given vertices, the given bones (value, scale),
    /// and one sequence per entry of `seqs` (group, frames, per-axis run-length data for bone 0's record or `None`
    /// for an unanimated axis).
    struct Mdl {
        verts: Vec<Vec3>,
        bones: Vec<([f32; 3], [f32; 3])>,
        seqs: Vec<Seq>,
    }

    /// Group, frame count, and per axis the run-length words of the first bone's record (`None`: not animated).
    type Seq = (i32, i32, [Option<Vec<i16>>; 3]);

    impl Mdl {
        fn bytes(&self) -> Vec<u8> {
            let mut b = vec![0u8; 244];
            b[..4].copy_from_slice(b"IDST");
            b[4..8].copy_from_slice(&10i32.to_le_bytes());
            let put = |b: &mut Vec<u8>, at: usize, v: i32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            // body part, model, vertices
            let part = b.len();
            b.resize(part + 76, 0);
            let model = b.len();
            b.resize(model + 112, 0);
            let vert = b.len();
            for v in &self.verts {
                for x in v {
                    b.extend_from_slice(&x.to_le_bytes());
                }
            }
            put(&mut b, 204, 1);
            put(&mut b, 208, part as i32);
            put(&mut b, part + 64, 1);
            put(&mut b, part + 72, model as i32);
            put(&mut b, model + 80, self.verts.len() as i32);
            put(&mut b, model + 88, vert as i32);
            // bones
            let bones = b.len();
            for (value, scale) in &self.bones {
                let mut r = vec![0u8; 112];
                for i in 0..3 {
                    r[BONE_VALUE + 4 * i..BONE_VALUE + 4 + 4 * i].copy_from_slice(&value[i].to_le_bytes());
                    r[BONE_SCALE + 4 * i..BONE_SCALE + 4 + 4 * i].copy_from_slice(&scale[i].to_le_bytes());
                }
                b.extend_from_slice(&r);
            }
            put(&mut b, 140, self.bones.len() as i32);
            put(&mut b, 144, bones as i32);
            // sequences, then each one's animation record and values
            let seqs = b.len();
            b.resize(seqs + 176 * self.seqs.len(), 0);
            put(&mut b, 164, self.seqs.len() as i32);
            put(&mut b, 168, seqs as i32);
            for (n, (group, frames, axes)) in self.seqs.iter().enumerate() {
                let s = seqs + 176 * n;
                let anim = b.len();
                b.resize(anim + 12, 0);
                put(&mut b, s + 56, *frames);
                put(&mut b, s + 124, anim as i32);
                put(&mut b, s + 156, *group);
                for (i, axis) in axes.iter().enumerate() {
                    if let Some(words) = axis {
                        let off = (b.len() - anim) as u16;
                        b[anim + 2 * i..anim + 2 * i + 2].copy_from_slice(&off.to_le_bytes());
                        for w in words {
                            b.extend_from_slice(&w.to_le_bytes());
                        }
                    }
                }
            }
            b
        }
    }

    /// `valid` and `total` as the first word of a run.
    fn run(valid: u8, total: u8) -> i16 {
        i16::from_le_bytes([valid, total])
    }

    #[test]
    fn vertices_only_give_their_box() {
        let m = Mdl { verts: vec![[1.0, -2.0, 3.0], [-4.0, 5.0, 0.5]], bones: vec![], seqs: vec![] };
        assert_eq!(studio_bounds(&m.bytes()), Some(([-4.0, -2.0, 0.5], [1.0, 5.0, 3.0])));
    }

    #[test]
    fn each_sequence_adds_half_its_bone_extent_not_its_centre() {
        // Bone 0 rests at x = 100 and is animated in x over 3 frames by 0, 10, 20 (scale 1); bone 1 rests at
        // (0, 0, 40) and, sharing bone 0's record (the C quirk), moves the same way from x = 0.
        let x = Some(vec![run(3, 3), 0, 10, 20]);
        let m = Mdl {
            verts: vec![[0.0; 3]],
            bones: vec![([100.0, 0.0, 0.0], [1.0; 3]), ([0.0, 0.0, 40.0], [1.0; 3])],
            seqs: vec![(0, 3, [x, None, None])],
        };
        // Bone positions: x in 100..120 and 0..20, z 0 and 40: box (0,0,0)-(120,0,40); half extent (60, 0, 20).
        assert_eq!(studio_bounds(&m.bytes()), Some(([0.0; 3], [60.0, 0.0, 20.0])));
    }

    #[test]
    fn runs_repeat_their_last_value_and_other_groups_are_skipped() {
        // One run: 2 stored values for 5 frames; frames 2..4 repeat the last stored one (`valid <= j`).
        let x = Some(vec![run(2, 5), -30, 50]);
        let m = Mdl {
            verts: vec![],
            bones: vec![([0.0; 3], [2.0; 3])],
            seqs: vec![(0, 5, [x.clone(), None, None]), (1, 5, [Some(vec![run(1, 1), 1000]), None, None])],
        };
        // x = 2 * {-30, 50, 50, 50, 50}: extent 160, half 80; the group-1 sequence is not read.
        assert_eq!(studio_bounds(&m.bytes()), Some(([80.0, 0.0, 0.0], [80.0, 0.0, 0.0])));
        // A second run reached by walking past the first (`total <= j`).
        let walk = Some(vec![run(1, 2), 7, run(1, 1), -7]);
        let m = Mdl { verts: vec![], bones: vec![([0.0; 3], [1.0; 3])], seqs: vec![(0, 3, [walk, None, None])] };
        // Frames 0, 1 -> 7, frame 2 -> -7: extent 14, half 7.
        assert_eq!(studio_bounds(&m.bytes()), Some(([7.0, 0.0, 0.0], [7.0, 0.0, 0.0])));
    }

    #[test]
    fn not_a_model_or_cut_short_is_none() {
        assert_eq!(studio_bounds(b"IBSP...."), None);
        let x = Some(vec![run(3, 3), 0, 10, 20]);
        let mut b = Mdl { verts: vec![], bones: vec![([0.0; 3], [1.0; 3])], seqs: vec![(0, 3, [x, None, None])] }.bytes();
        // Cutting the last value off leaves frame 2 without its value.
        b.truncate(b.len() - 2);
        assert_eq!(studio_bounds(&b), None);
    }

    #[test]
    fn planes_cache_and_the_shield_quirk() {
        let mut s = StudioHulls::default();
        let b = Identity(std::cell::Cell::new(0));
        let r = StudioRef { id: 0, flags: 0 };
        let m = model(24);
        let a = s.hull_for_studio(r, &m, &b, 0.0, 0, [5.0, 0.0, 0.0], [0.0; 3], [1.0; 3], [0; 4], [0; 2], Some((1, 0))).unwrap();
        assert_eq!(a.numhitboxes, 24);
        // +x face: normal = bone column 0, dist = 10 + 2, widened by |1| * 1.
        assert_eq!((a.planes[0].normal, a.planes[0].dist), ([1.0, 0.0, 0.0], 13.0));
        assert_eq!((a.planes[1].normal, a.planes[1].dist), ([1.0, 0.0, 0.0], 8.0));
        // The same key hits the cache: no second bone setup.
        let again = s.hull_for_studio(r, &m, &b, 0.0, 0, [5.0, 0.0, 0.0], [0.0; 3], [1.0; 3], [0; 4], [0; 2], None).unwrap();
        assert_eq!((again, b.0.get()), (a.clone(), 1));
        // Without a shield (gamestate 1): 23 hulls, slot 21 keeps the previous call's planes and hitgroup.
        let size2 = [2.0; 3];
        let c = s.hull_for_studio(r, &m, &b, 0.0, 0, [5.0, 0.0, 0.0], [0.0; 3], size2, [0; 4], [0; 2], Some((1, 1))).unwrap();
        assert_eq!(c.numhitboxes, 23);
        assert_eq!(c.planes[21 * 6..22 * 6], a.planes[21 * 6..22 * 6]);
        assert_ne!(c.planes[0], a.planes[0]);
        assert_eq!(c.hitgroups[21], 121);
    }

    #[test]
    fn body_variations_multiply_the_body_parts() {
        let mut f = vec![0u8; 244 + 2 * 76];
        f[..4].copy_from_slice(b"IDST");
        f[4] = 10;
        assert_eq!(StudioModel::parse(&f).unwrap().body_variations, 1, "no body parts");
        f[204] = 2;
        f[208..212].copy_from_slice(&244i32.to_le_bytes());
        f[244 + 64] = 3;
        f[244 + 76 + 64] = 2;
        assert_eq!(StudioModel::parse(&f).unwrap().body_variations, 6);
        f[204] = 3; // a third part past the end
        assert!(StudioModel::parse(&f).is_err());
    }

    #[test]
    fn parse_refuses_what_the_engine_would_read_past() {
        assert!(StudioModel::parse(b"IDSP").is_err());
        let mut f = vec![0u8; 244];
        f[..4].copy_from_slice(b"IDST");
        f[4] = 10;
        assert_eq!(StudioModel::parse(&f).unwrap().hitboxes.len(), 0);
        f[156] = 1; // one hitbox at offset 0 (the header): bone 0 of a model with no bones
        assert!(StudioModel::parse(&f).is_err());
        f[156..164].copy_from_slice(&[1, 0, 0, 0, 0xff, 0, 0, 0]); // past the end
        assert!(StudioModel::parse(&f).is_err());
    }
}
