// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's world queries (`engine/server/sv_world.c`, the `pfn*` wrappers in `sv_game.c`): what the game
//! library asks through `pfnTraceLine`, `pfnTraceHull`, `pfnTraceModel`, `pfnTraceTexture` and
//! `pfnPointContents`, and what the engine's own physics asks through `SV_Move`.
//!
//! Entities are typed [`Body`] values by edict number, kept by the engine (task 5) from the edicts the game
//! writes; [`SvWorld`] holds them with the area tree. Nothing here calls the game: ReGameDLL exports no
//! `ShouldCollide` (`dlls/cbase.cpp:57-64`) and no physics interface, so `SV_Move` never leaves the engine.

use csrs_bsp::SurfaceId;

use crate::area::{AreaTree, List};
use crate::consts::{check_angles, contents, flags, fold_current, move_type, movetype, rank_for_contents, solid, Features, RENDER_NORMAL};
use crate::hull::{BoxHull, Hull};
use crate::map::{Map, ModelRef};
use crate::math::{add, bounds_intersect, dot, is_null, lerp, matrix_from_entity, matrix_itransform, matrix_transform_positive_plane, sub, transform_aabb, Vec3};
use crate::trace::Trace;
use crate::Error;

/// `FTRACE_SIMPLEBOX` (`common/const.h:60`): the game asks for a box instead of hitboxes in the next trace.
pub const FTRACE_SIMPLEBOX: i32 = 1 << 0;

/// What the world queries read of an edict (`entvars_t`): positions and bounds as the game wrote them, the
/// model behind `modelindex` (`SV_ModelHandle`), and the fields the filters test.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    pub origin: Vec3,
    pub angles: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
    pub absmin: Vec3,
    pub absmax: Vec3,
    pub size: Vec3,
    pub solid: i32,
    pub movetype: i32,
    pub skin: i32,
    pub flags: i32,
    pub rendermode: i32,
    pub groupinfo: i32,
    /// `pev->owner` as an edict number.
    pub owner: Option<u32>,
    /// `SV_ModelHandle(modelindex)`: `None` when no model is set.
    pub model: Option<ModelRef>,
    /// What a studio hitbox trace reads: the animation state passed to the game's bone setup, and `gamestate`
    /// (ReGameDLL: 1 for a player without a shield).
    pub frame: f32,
    pub sequence: i32,
    pub controller: [u8; 4],
    pub blending: [u8; 2],
    pub gamestate: i32,
}

/// Where the world queries read entities: the authoritative entity store, **at the moment of use**. `SvWorld`
/// keeps no copy of any entity field (`docs/game-interface.md`, rule O2); what it keeps is what the engine itself
/// derives at link time (the area tree) and the studio hull cache.
///
/// The engine implements this over its store; the parity tools and tests use [`Bodies`].
pub trait Entities {
    /// The body of an edict in use, read now; `None` for a free or missing slot (`SV_IsValidEdict`).
    fn body(&self, ent: u32) -> Option<Body>;
    /// The game's bone setup, for hitbox traces (`SV_StudioSetupBones`).
    fn bones(&self) -> &dyn crate::studio::Bones;
}

/// A plain entity table with a bone source: for the parity tools, the fuzz target and tests, which replay recorded
/// entity snapshots. The engine does not use it.
pub struct Bodies {
    bodies: Vec<Option<Body>>,
    pub bones: Box<dyn crate::studio::Bones>,
}

impl Default for Bodies {
    fn default() -> Self {
        Bodies { bodies: Vec::new(), bones: Box::new(crate::studio::NoBones) }
    }
}

impl core::fmt::Debug for Bodies {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Bodies").field("bodies", &self.bodies).finish_non_exhaustive()
    }
}

impl Bodies {
    /// Sets or frees (`None`) an edict's body. Linking is separate, as in the engine: a freed edict must also be
    /// unlinked from the world's area tree ([`SvWorld::unlink`]).
    pub fn set(&mut self, ent: u32, body: Option<Body>) {
        let i = ent as usize;
        if self.bodies.len() <= i {
            self.bodies.resize(i + 1, None);
        }
        self.bodies[i] = body;
    }

    pub fn get(&self, ent: u32) -> Option<&Body> {
        self.bodies.get(ent as usize).and_then(Option::as_ref)
    }
}

impl Entities for Bodies {
    fn body(&self, ent: u32) -> Option<Body> {
        self.get(ent).cloned()
    }
    fn bones(&self) -> &dyn crate::studio::Bones {
        self.bones.as_ref()
    }
}

fn get<E: Entities + ?Sized>(ents: &E, ent: u32) -> Result<Body, Error> {
    ents.body(ent).ok_or(Error::Malformed("entity not in use"))
}

/// One server world: the map, the area tree, the studio models and hull cache, and the settings that change
/// answers. Entities are read through [`Entities`].
#[derive(Debug)]
pub struct SvWorld {
    pub map: Map,
    pub features: Features,
    /// `FWORLD_SKYSPHERE` (`mod_bmodel.c:2776`): set only by a client build that found Quake sky textures, so
    /// never on a dedicated server; it switches `SV_HullForBsp` to Quake's hull choice.
    pub skysphere: bool,
    /// `sv_clienttrace` (`sv_main.c:43`, default 1; `sv_init.c:1003` forces 1).
    pub clienttrace: f32,
    /// `svs.groupop`, `svs.groupmask` (`pfnSetGroupMask`).
    pub groupop: i32,
    pub groupmask: i32,
    pub area: AreaTree,
    /// Studio models and the engine's studio hull state (shared with the movement queries).
    pub studio: crate::studio::Studio,
    /// The world's PVS, and its PAS once [`SvWorld::build_pas`] ran (task 5c).
    pub vis: crate::vis::Vis,
}

/// The hull chosen for an entity, with its `clip_mins` (box and studio hulls have none: zero).
enum Chosen<'a> {
    Bsp(Hull<'a>, Vec3),
    Box(BoxHull),
    /// Hitbox hulls (`hullcount` > 1, or 1 without a hitgroup).
    Studio(crate::studio::StudioHullSet),
}

impl Chosen<'_> {
    fn clip_mins(&self) -> Vec3 {
        match self {
            Chosen::Bsp(_, m) => *m,
            Chosen::Box(_) | Chosen::Studio(_) => [0.0; 3],
        }
    }

    /// The trace in the hull's frame.
    fn trace(&self, start_l: Vec3, end_l: Vec3, end: Vec3) -> Result<Trace, Error> {
        let mut trace = Trace::init(end);
        match self {
            Chosen::Bsp(h, _) => h.trace(start_l, end_l, &mut trace)?,
            Chosen::Box(b) => b.hull().trace(start_l, end_l, &mut trace)?,
            Chosen::Studio(set) => return set.trace(start_l, end_l, end, false),
        }
        Ok(trace)
    }
}

/// `moveclip_t` (`sv_world.c:22-33`).
struct MoveClip {
    boxmins: Vec3,
    boxmaxs: Vec3,
    mins: Vec3,
    maxs: Vec3,
    mins2: Vec3,
    maxs2: Vec3,
    start: Vec3,
    end: Vec3,
    passedict: u32,
    trace: Trace,
    kind: i32,
    ignoretrans: bool,
    monsterclip: bool,
    trace_flags: i32,
}

/// The end of `SV_ClipMoveToEntity` (`sv_world.c:918-937`): the end point and the plane in world terms.
fn finish(trace: &mut Trace, start: Vec3, end: Vec3, matrix: Option<&crate::math::Matrix4>) {
    if trace.fraction != 1.0 {
        // compute endpos (generic case)
        trace.endpos = lerp(start, trace.fraction, end);
        if let Some(m) = matrix {
            let (n, d) = matrix_transform_positive_plane(m, trace.plane.normal, trace.plane.dist);
            trace.plane.normal = n;
            trace.plane.dist = d;
        } else {
            trace.plane.dist = dot(trace.endpos, trace.plane.normal);
        }
    }
}

/// C's `(int)f` as the SSE2 reference executes it (`cvttss2si`): truncation, and `INT_MIN` for a NaN or a value
/// outside the `int` range (undefined in C; Rust's `as` would saturate instead).
fn c_int(f: f32) -> i32 {
    if f.is_nan() || f >= 2_147_483_648.0 || f < -2_147_483_648.0 {
        i32::MIN
    } else {
        f as i32
    }
}

/// `SV_StudioPlayerBlend` (`sv_world.c:76-98`): the blend value for a client's pitch, and the pitch left for the
/// bones. C conversions kept: `pitch * 3` truncated to an int, compared with the float range.
fn player_blend(seq: &crate::studio::Sequence, pitch: &mut f32) -> i32 {
    let mut blend = c_int(*pitch * 3.0);
    if (blend as f32) < seq.blendstart {
        *pitch -= seq.blendstart / 3.0;
        blend = 0;
    } else if (blend as f32) > seq.blendend {
        *pitch -= seq.blendend / 3.0;
        blend = 255;
    } else {
        if seq.blendend - seq.blendstart < 0.1 {
            blend = 127; // catch qc error
        } else {
            blend = c_int(255.0 * (blend as f32 - seq.blendstart) / (seq.blendend - seq.blendstart));
        }
        *pitch = 0.0;
    }
    blend
}

/// `SphereIntersect` (`public/xash3d_mathlib.c:244-257`).
#[allow(clippy::neg_cmp_op_on_partial_ord)] // the engine's `<=` test negated: NaN must give true
fn sphere_intersect(center: Vec3, radius_sq: f32, pt: Vec3, dir: Vec3) -> bool {
    let p = sub(pt, center);
    let a = dot(dir, dir);
    let b = 2.0 * dot(p, dir);
    let c = dot(p, p) - radius_sq;
    // `if (insideSqr <= 0.000001f) return false;`: a NaN counts as an intersection.
    !(b * b - 4.0 * a * c <= 0.000001)
}

/// `World_MoveBounds` (`engine/common/world.h:33-50`).
fn move_bounds(start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3) -> (Vec3, Vec3) {
    let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
    for i in 0..3 {
        if end[i] > start[i] {
            lo[i] = start[i] + mins[i] - 1.0;
            hi[i] = end[i] + maxs[i] + 1.0;
        } else {
            lo[i] = end[i] + mins[i] - 1.0;
            hi[i] = start[i] + maxs[i] + 1.0;
        }
    }
    (lo, hi)
}

/// `World_CombineTraces` (`engine/common/world.h:52-68`): the entity's trace replaces the total when it is
/// solid at all or nearer; a total that started solid stays marked so.
fn combine(clip: &mut Trace, mut tr: Trace, touch: u32) {
    if tr.allsolid || tr.startsolid || tr.fraction < clip.fraction {
        tr.ent = Some(touch);
        let was = clip.startsolid;
        *clip = tr;
        if was {
            clip.startsolid = true;
        }
    }
}

/// `SV_CheckGroupOp` (`server.h:712-721`); `GROUP_OP_AND` 0, `GROUP_OP_NAND` 1.
fn group_op(op: i32, groupinfo: i32, mask: i32) -> bool {
    !((op == 0 && groupinfo & mask == 0) || (op == 1 && groupinfo & mask != 0))
}

impl SvWorld {
    /// `SV_ClearWorld` for a new map: no entities, an empty area tree over the world model's bounds.
    pub fn new(map: Map) -> SvWorld {
        let (mins, maxs) = map.bsp.models.first().map_or(([0.0; 3], [0.0; 3]), |m| (m.mins, m.maxs));
        let vis = crate::vis::Vis::new(&map.bsp, false);
        SvWorld {
            area: AreaTree::new(mins, maxs),
            map,
            features: Features::default(),
            skysphere: false,
            clienttrace: 1.0,
            groupop: 0,
            groupmask: 0,
            studio: crate::studio::Studio::default(),
            vis,
        }
    }

    /// `Mod_CalcPHS`: the engine builds the PAS only for a server with more than one client slot
    /// (`mod_bmodel.c:4257-4258`); without it, every PAS is full.
    pub fn build_pas(&mut self) {
        self.vis = crate::vis::Vis::new(&self.map.bsp, true);
    }

    /// The leaf part of `SV_LinkEdict` (`sv_world.c:638-659`) for an edict's slot state: see
    /// [`Vis::link_leafs`](crate::vis::Vis::link_leafs). The engine calls it after the abs box and before
    /// [`SvWorld::link`], for every link except the world's and a free edict's; `follow` is the aiment's leaf state
    /// for a `MOVETYPE_FOLLOW` entity with a valid aiment.
    pub fn link_leafs(&self, state: &mut crate::vis::Leafs, absmin: Vec3, absmax: Vec3, has_model: bool, follow: Option<&crate::vis::Leafs>) -> Result<(), Error> {
        self.vis.link_leafs(&self.map.bsp, state, absmin, absmax, has_model, follow)
    }

    /// `pfnSetFatPVS`/`pfnSetFatPAS` (`sv_game.c:4223-4260`) without the portal merge: the set around `org`.
    /// `fullvis` is `sv_novis` (a dedicated server never disables visibility otherwise).
    pub fn fat_set(&self, org: Vec3, kind: crate::vis::SetKind, fullvis: bool) -> Result<crate::vis::VisSet, Error> {
        let mut out = vec![0u8; self.vis.visbytes()];
        self.vis.fat_set(&self.map.bsp, org, crate::vis::FAT_RADIUS, &mut out, false, fullvis, kind)?;
        Ok(crate::vis::VisSet(out))
    }

    /// The cluster of the point's leaf (-1: solid or outside), for a multicast's visibility test.
    pub fn point_cluster(&self, org: Vec3) -> Result<i32, Error> {
        self.vis.point_cluster(&self.map.bsp, org)
    }

    /// `Mod_GetPVSForPoint`: see [`Vis::pvs_for_point`](crate::vis::Vis::pvs_for_point).
    pub fn pvs_for_point(&self, org: Vec3) -> Result<Option<crate::vis::VisSet>, Error> {
        self.vis.pvs_for_point(&self.map.bsp, org)
    }

    /// `pfnCheckVisibility` on a slot's leaf state (after the engine's validity check and beam upcast).
    pub fn check_visibility(&self, state: &mut crate::vis::Leafs, set: Option<&crate::vis::VisSet>) -> Result<crate::vis::Visibility, Error> {
        let r = self.vis.check_visibility(&self.map.bsp, state, set.map(|s| s.0.as_slice()))?;
        Ok(match r {
            0 => crate::vis::Visibility::Hidden,
            1 => crate::vis::Visibility::Leaf,
            _ => crate::vis::Visibility::Headnode,
        })
    }

    /// The area-tree part of `SV_LinkEdict` (`sv_world.c:627-693`), after the game set the absolute box. `b` is
    /// the edict's body as it is now (`None`: free). The world and free edicts are never linked; a non-solid entity
    /// without special contents is only unlinked. The abs box is copied into the tree here, as the engine copies
    /// it into its area links: it stays as it was until the next link, whatever the game writes in between.
    pub fn link(&mut self, ent: u32, b: Option<&Body>) {
        self.area.unlink(ent);
        if ent == 0 {
            return;
        }
        let Some(b) = b else { return };
        if b.solid == solid::NOT && b.skin >= contents::EMPTY {
            return;
        }
        let list = match b.solid {
            solid::TRIGGER => List::Trigger,
            solid::PORTAL => List::Portal,
            _ => List::Solid,
        };
        let (lo, hi) = (b.absmin, b.absmax);
        self.area.link(ent, lo, hi, list);
    }

    pub fn unlink(&mut self, ent: u32) {
        self.area.unlink(ent);
    }

    /// `SV_HullForBsp` (`sv_world.c:174-234`): the clipping hull of a brush entity for a box of `mins`/`maxs`,
    /// chosen by the box's size, and the offset to subtract.
    fn hull_for_bsp(&self, b: &Body, mins: Vec3, maxs: Vec3) -> Result<(Chosen<'_>, Vec3), Error> {
        let Some(ModelRef::Brush(model)) = b.model else {
            return Err(Error::Host("SOLID_BSP with a non bsp model".into()));
        };
        let size = sub(maxs, mins);
        let (num, offset) = if self.skysphere {
            let num = if size[0] < 3.0 || b.solid == solid::PORTAL {
                0
            } else if size[0] <= 32.0 {
                1
            } else {
                2
            };
            (num, sub(self.map.clip_mins(model, num)?, mins))
        } else if size[0] <= 8.0 || b.solid == solid::PORTAL {
            (0, self.map.clip_mins(model, 0)?)
        } else {
            let num = if size[0] <= 36.0 {
                if size[2] <= 36.0 {
                    3
                } else {
                    1
                }
            } else {
                2
            };
            (num, sub(self.map.clip_mins(model, num)?, mins))
        };
        let hull = self.map.hull(model, num)?;
        Ok((Chosen::Bsp(hull, self.map.clip_mins(model, num)?), add(offset, b.origin)))
    }

    /// `SV_HullForEntity` (`sv_world.c:246-271`).
    fn hull_for_entity(&self, b: &Body, mins: Vec3, maxs: Vec3) -> Result<(Chosen<'_>, Vec3), Error> {
        if b.solid == solid::BSP || b.solid == solid::PORTAL {
            if b.solid != solid::PORTAL && b.movetype != movetype::PUSH && b.movetype != movetype::PUSHSTEP {
                return Err(Error::Host("SOLID_BSP without MOVETYPE_PUSH or MOVETYPE_PUSHSTEP".into()));
            }
            return self.hull_for_bsp(b, mins, maxs);
        }
        // create a temp hull from bounding box sizes
        let hmins = sub(b.mins, maxs);
        let hmaxs = sub(b.maxs, mins);
        Ok((Chosen::Box(BoxHull::new(hmins, hmaxs)), b.origin))
    }

    /// `SV_ClipMoveToEntity` (`sv_world.c:821-942`): the move against one entity, in its frame.
    #[allow(clippy::too_many_arguments)]
    pub fn clip_move_to_entity<E: Entities + ?Sized>(&self, ents: &E, ent: u32, start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3, trace_flags: i32) -> Result<Trace, Error> {
        let b = get(ents, ent)?;
        self.clip_move_body(ents, ent, &b, start, mins, maxs, end, trace_flags)
    }

    #[allow(clippy::too_many_arguments)]
    fn clip_move_body<E: Entities + ?Sized>(&self, ents: &E, ent: u32, b: &Body, start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3, trace_flags: i32) -> Result<Trace, Error> {
        let (chosen, mut offset) = match b.model {
            // Hitboxes: the offset is cleared. A SOLID_BSP studio entity with angles still turns the move below.
            Some(ModelRef::Studio(st)) => match self.hull_for_studio_model(ents.bones(), ent, b, st, mins, maxs, trace_flags)? {
                Some(set) => (Chosen::Studio(set), [0.0; 3]),
                None => self.hull_for_entity(b, mins, maxs)?,
            },
            _ => self.hull_for_entity(b, mins, maxs)?,
        };
        let rotated = (b.solid == solid::BSP || b.solid == solid::PORTAL) && !is_null(b.angles);
        // keep untransformed bbox less than 45 degress or train on subtransit.bsp will stop working
        let transform_bbox = self.features.pusher_ext && (check_angles(b.angles[0]) || check_angles(b.angles[2])) && !is_null(mins);
        let mut matrix = None;
        let (start_l, end_l) = if rotated {
            let m = matrix_from_entity(b.angles, if transform_bbox { b.origin } else { offset }, 1.0);
            let (mut s, mut e) = (matrix_itransform(&m, start), matrix_itransform(&m, end));
            if transform_bbox {
                let (out_mins, _) = transform_aabb(&m, mins, maxs);
                offset = sub(chosen.clip_mins(), out_mins); // calc new local offset
                for j in 0..3 {
                    if s[j] >= 0.0 {
                        s[j] -= offset[j];
                    } else {
                        s[j] += offset[j];
                    }
                    if e[j] >= 0.0 {
                        e[j] -= offset[j];
                    } else {
                        e[j] += offset[j];
                    }
                }
            }
            matrix = Some(m);
            (s, e)
        } else {
            (sub(start, offset), sub(end, offset))
        };
        let mut trace = chosen.trace(start_l, end_l, end)?;
        finish(&mut trace, start, end, matrix.as_ref());
        if trace.fraction < 1.0 || trace.startsolid {
            trace.ent = Some(ent);
        }
        Ok(trace)
    }

    /// `SV_HullForStudioModel` (`sv_world.c:279-352`): hitboxes when the model asks for them or the move is a
    /// line without `FTRACE_SIMPLEBOX` (for clients only with `sv_clienttrace` on, and then with a box of
    /// `sv_clienttrace` units); `None`: the entity's box. A client's hitboxes use the engine's own pitch blend and
    /// centred controllers, not the entity's.
    #[allow(clippy::too_many_arguments)]
    fn hull_for_studio_model(&self, bones: &dyn crate::studio::Bones, ent: u32, b: &Body, st: crate::studio::StudioRef, mins: Vec3, maxs: Vec3, trace_flags: i32) -> Result<Option<crate::studio::StudioHullSet>, Error> {
        let mut size = sub(maxs, mins);
        let mut scale = 0.5f32;
        let mut complex = false;
        let client = b.flags & (flags::CLIENT | flags::FAKECLIENT) != 0;
        if is_null(size) && trace_flags & FTRACE_SIMPLEBOX == 0 {
            complex = true;
            if client {
                if self.clienttrace == 0.0 {
                    complex = false; // so no way to trace studiomodels by hitboxes
                } else {
                    scale = self.clienttrace * 0.5;
                    size = [1.0, 1.0, 1.0];
                }
            }
        }
        if st.flags & crate::studio::STUDIO_TRACE_HITBOX == 0 && !complex {
            return Ok(None);
        }
        size = [size[0] * scale, size[1] * scale, size[2] * scale];
        let edict = Some((ent, b.gamestate));
        let set = if client {
            // Legacy defect: the engine indexes the sequences without a range check here.
            let m = self.studio.model(st)?;
            let seq = usize::try_from(b.sequence).ok().and_then(|i| m.sequences.get(i)).ok_or(Error::Malformed("client sequence out of range (the engine would read past the table)"))?;
            let mut angles = b.angles;
            let blend = player_blend(seq, &mut angles[0]);
            self.studio.hull_for_studio(bones, st, b.frame, b.sequence, angles, b.origin, size, [0x7F; 4], [blend as u8, 0], edict)?
        } else {
            self.studio.hull_for_studio(bones, st, b.frame, b.sequence, b.angles, b.origin, size, b.controller, b.blending, edict)?
        };
        Ok(Some(set))
    }

    /// `SV_CheckSphereIntersection` (`sv_world.c:107-139`): clients only, against a sphere around the origin
    /// whose "squared radius" is, as written there, the sum over the axes of the larger of `|bbmin|` and `|bbmax|` of
    /// the current sequence (out of range: sequence 0). Without a studio model: true.
    fn sphere_intersection(&self, b: &Body, start: Vec3, end: Vec3) -> Result<bool, Error> {
        if b.flags & (flags::CLIENT | flags::FAKECLIENT) == 0 {
            return Ok(true);
        }
        let Some(ModelRef::Studio(st)) = b.model else { return Ok(true) };
        let m = self.studio.model(st)?;
        let seq = usize::try_from(b.sequence).ok().filter(|&i| i < m.sequences.len()).unwrap_or(0);
        let Some(sd) = m.sequences.get(seq) else { return Err(Error::Malformed("studio model without sequences")) };
        let mut r = 0.0f32;
        for i in 0..3 {
            let (a, c) = (sd.bbmin[i].abs(), sd.bbmax[i].abs());
            r += if a > c { a } else { c };
        }
        Ok(sphere_intersect(b.origin, r, start, sub(end, start)))
    }

    /// `SV_ClipToEntity` (`sv_world.c:1090-1179`): false stops the walk of the current list (the trace is
    /// all solid).
    fn clip_to_entity<E: Entities + ?Sized>(&self, ents: &E, touch: u32, clip: &mut MoveClip) -> Result<bool, Error> {
        let t = &get(ents, touch)?;
        let pass = ents.body(clip.passedict);
        let pass = pass.as_ref();
        if let Some(p) = pass {
            if t.groupinfo != 0 && p.groupinfo != 0 && !group_op(self.groupop, t.groupinfo, p.groupinfo) {
                return Ok(true);
            }
        }
        if touch == clip.passedict || t.solid == solid::NOT {
            return Ok(true);
        }
        if t.solid == solid::TRIGGER {
            return Err(Error::Host("trigger in clipping list".into()));
        }
        // custom user filter: ReGameDLL has no pfnShouldCollide
        // monsterclip filter (solid custom is a static or dynamic bodies)
        if t.solid == solid::BSP || t.solid == solid::CUSTOM {
            if t.flags & flags::MONSTERCLIP != 0 && !clip.monsterclip {
                return Ok(true);
            }
        } else if clip.kind == move_type::NOMONSTERS && t.movetype != movetype::PUSHSTEP {
            return Ok(true); // ignore all monsters but pushables
        }
        if matches!(t.model, Some(ModelRef::Brush(_))) && clip.ignoretrans && t.rendermode != RENDER_NORMAL && t.flags & flags::WORLDBRUSH == 0 {
            return Ok(true);
        }
        if !bounds_intersect(clip.boxmins, clip.boxmaxs, t.absmin, t.absmax) {
            return Ok(true);
        }
        if t.solid != solid::SLIDEBOX && !self.sphere_intersection(t, clip.start, clip.end)? {
            return Ok(true);
        }
        if let Some(p) = pass {
            // never collide items and player
            if p.solid == solid::TRIGGER && t.flags & (flags::CLIENT | flags::FAKECLIENT) != 0 {
                return Ok(true);
            }
            if !is_null(p.size) && is_null(t.size) {
                return Ok(true); // points never interact
            }
        }
        // might intersect, so do an exact clip
        if clip.trace.allsolid {
            return Ok(false);
        }
        if let Some(p) = pass {
            if t.owner == Some(clip.passedict) {
                return Ok(true); // don't clip against own missiles
            }
            if p.owner == Some(touch) {
                return Ok(true); // don't clip against owner
            }
        }
        if t.solid == solid::PORTAL {
            return Err(Error::Unsupported("SOLID_PORTAL (SV_PortalCSG)"));
        }
        let tr = if t.solid == solid::CUSTOM {
            return Err(Error::Unsupported("SOLID_CUSTOM (game physics callback)"));
        } else if t.flags & flags::MONSTER != 0 {
            self.clip_move_body(ents, touch, t, clip.start, clip.mins2, clip.maxs2, clip.end, clip.trace_flags)?
        } else {
            self.clip_move_body(ents, touch, t, clip.start, clip.mins, clip.maxs, clip.end, clip.trace_flags)?
        };
        combine(&mut clip.trace, tr, touch);
        Ok(true)
    }

    /// `SV_ClipToLinks` and `SV_ClipToPortals` (`sv_world.c:1188-1245`): each node's list in link order, then
    /// the children the box reaches.
    fn clip_to_links<E: Entities + ?Sized>(&self, ents: &E, node: usize, list: List, clip: &mut MoveClip) -> Result<(), Error> {
        let n = &self.area.nodes[node];
        let mut stopped = false;
        for &touch in &n.lists[list as usize] {
            if !self.clip_to_entity(ents, touch, clip)? {
                stopped = true; // trace.allsolid
                break;
            }
        }
        if stopped || n.axis == -1 {
            return Ok(());
        }
        let a = n.axis as usize;
        if clip.boxmaxs[a] > n.dist {
            self.clip_to_links(ents, n.children[0], list, clip)?;
        }
        if clip.boxmins[a] < n.dist {
            self.clip_to_links(ents, n.children[1], list, clip)?;
        }
        Ok(())
    }

    /// `SV_Move` (`sv_world.c:1295-1341`): the world first; if it lets the move start, the entities along
    /// the shortened move, and the fraction scaled back to the whole move. `pass` is the entity to skip
    /// (`None`: the world, as the engine substitutes it). `kind` is the game's `fNoMonsters` value: the low
    /// byte is the move type, the rest `ignoretrans`.
    #[allow(clippy::too_many_arguments)]
    pub fn sv_move<E: Entities + ?Sized>(&self, ents: &E, start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3, kind: i32, pass: Option<u32>, monsterclip: bool, trace_flags: i32) -> Result<Trace, Error> {
        let world = self.clip_move_to_entity(ents, 0, start, mins, maxs, end, trace_flags)?;
        if world.fraction == 0.0 {
            return Ok(world);
        }
        let mut clip = MoveClip {
            boxmins: [0.0; 3],
            boxmaxs: [0.0; 3],
            mins,
            maxs,
            mins2: mins,
            maxs2: maxs,
            start,
            end: world.endpos,
            passedict: pass.unwrap_or(0),
            trace: Trace { fraction: 1.0, ..world },
            kind: kind & 0xFF,
            ignoretrans: kind >> 8 != 0,
            monsterclip: monsterclip && !self.features.quake_compatible,
            trace_flags,
        };
        if clip.kind == move_type::MISSILE {
            clip.mins2 = [-15.0; 3];
            clip.maxs2 = [15.0; 3];
        }
        let (lo, hi) = move_bounds(start, clip.mins2, clip.maxs2, clip.end);
        clip.boxmins = lo;
        clip.boxmaxs = hi;
        self.clip_to_links(ents, 0, List::Solid, &mut clip)?;
        self.clip_to_links(ents, 0, List::Portal, &mut clip)?;
        clip.trace.fraction *= world.fraction;
        Ok(clip.trace)
    }

    /// `pfnTraceLine` (`sv_game.c:2097-2105`): a point move; a missing or freed hit entity becomes the world.
    pub fn trace_line<E: Entities + ?Sized>(&self, ents: &E, v1: Vec3, v2: Vec3, no_monsters: i32, skip: Option<u32>, trace_flags: i32) -> Result<Trace, Error> {
        let mut t = self.sv_move(ents, v1, [0.0; 3], [0.0; 3], v2, no_monsters, skip, false, trace_flags)?;
        if !t.ent.is_some_and(|e| ents.body(e).is_some()) {
            t.ent = Some(0);
        }
        Ok(t)
    }

    /// `pfnTraceHull` (`sv_game.c:2130-2139`): the move with the world model's clipping hull box `hull`
    /// (out of range: 0).
    #[allow(clippy::too_many_arguments)]
    pub fn trace_hull<E: Entities + ?Sized>(&self, ents: &E, v1: Vec3, v2: Vec3, no_monsters: i32, hull: i32, skip: Option<u32>, trace_flags: i32) -> Result<Trace, Error> {
        let h = if (0..=3).contains(&hull) { hull as usize } else { 0 };
        let (mins, maxs) = (self.map.clip_mins(0, h)?, self.map.clip_maxs(0, h)?);
        self.sv_move(ents, v1, mins, maxs, v2, no_monsters, skip, false, trace_flags)
    }

    /// `pfnTraceModel` (`sv_game.c:2170-2210`): one entity alone; a brush model is clipped as a pusher.
    /// `None` when the edict is not valid (the engine leaves the result untouched).
    pub fn trace_model<E: Entities + ?Sized>(&self, ents: &E, v1: Vec3, v2: Vec3, hull: i32, ent: u32, trace_flags: i32) -> Result<Option<Trace>, Error> {
        let Some(b) = ents.body(ent) else { return Ok(None) };
        let h = if (0..=3).contains(&hull) { hull as usize } else { 0 };
        let (mins, maxs) = (self.map.clip_mins(0, h)?, self.map.clip_maxs(0, h)?);
        if b.solid == solid::CUSTOM {
            return Err(Error::Unsupported("SOLID_CUSTOM (game physics callback)"));
        }
        let t = if matches!(b.model, Some(ModelRef::Brush(_))) {
            let mut pusher = b.clone();
            pusher.movetype = movetype::PUSH;
            pusher.solid = solid::BSP;
            self.clip_move_body(ents, ent, &pusher, v1, mins, maxs, v2, trace_flags)?
        } else {
            self.clip_move_body(ents, ent, &b, v1, mins, maxs, v2, trace_flags)?
        };
        Ok(Some(t))
    }

    /// `pfnTraceTexture` -> `SV_TraceSurface` (`sv_world.c:1393-1437`): the surface a line hits on a brush
    /// entity (hull 0's offset), or `None`.
    pub fn trace_texture<E: Entities + ?Sized>(&self, ents: &E, ent: u32, v1: Vec3, v2: Vec3) -> Result<Option<SurfaceId>, Error> {
        let Some(b) = ents.body(ent) else { return Ok(None) };
        let Some(ModelRef::Brush(model)) = b.model else { return Ok(None) };
        self.map.trace_surface(model, b.origin, b.angles, v1, v2)
    }

    /// `SV_PointContents` (`sv_world.c:775-804`): the world's hull 0 from node 0, then the non-solid brush
    /// entities in the area tree (`SV_WaterLinks`), by contents rank. Returns `(contents with currents folded
    /// into water, true contents)`.
    pub fn point_contents<E: Entities + ?Sized>(&self, ents: &E, p: Vec3) -> Result<(i32, i32), Error> {
        let mut c = self.map.hull(0, 0)?.point_contents(0, p)?;
        self.water_links(ents, p, &mut c, 0)?;
        Ok((fold_current(c), c))
    }

    /// The brush-trigger test of `SV_TouchLinks` (`sv_world.c:533-555`): whether a box of size `mins`..`maxs` at
    /// `origin` is inside the trigger's clip hull for that size (the hull's contents at the point are solid). A
    /// trigger that is free or not a brush model answers `true`: the C only tests brush triggers.
    pub fn trigger_contains<E: Entities + ?Sized>(&self, ents: &E, trigger: u32, origin: Vec3, mins: Vec3, maxs: Vec3) -> Result<bool, Error> {
        let Some(t) = ents.body(trigger) else { return Ok(true) };
        let Some(ModelRef::Brush(model)) = t.model else { return Ok(true) };
        let (Chosen::Bsp(hull, _), offset) = self.hull_for_bsp(&t, mins, maxs)? else { unreachable!("hull_for_bsp gives a bsp hull") };
        let test = if crate::consts::model_flags_has_origin(self.map.model(model)?.flags) && !is_null(t.angles) {
            matrix_itransform(&matrix_from_entity(t.angles, offset, 1.0), origin)
        } else {
            sub(origin, offset)
        };
        Ok(hull.point_contents(hull.firstclipnode, test)? == contents::SOLID)
    }

    /// `SV_WaterLinks` (`sv_world.c:702-767`). A point exactly on a node's plane visits neither child.
    fn water_links<E: Entities + ?Sized>(&self, ents: &E, p: Vec3, c: &mut i32, node: usize) -> Result<(), Error> {
        let n = &self.area.nodes[node];
        for &e in &n.lists[List::Solid as usize] {
            let t = &get(ents, e)?;
            if t.solid != solid::NOT {
                continue;
            }
            if t.groupinfo != 0 && !group_op(self.groupop, t.groupinfo, self.groupmask) {
                continue;
            }
            let Some(ModelRef::Brush(model)) = t.model else { continue };
            if !bounds_intersect(p, p, t.absmin, t.absmax) {
                continue;
            }
            let (Chosen::Bsp(hull, _), offset) = self.hull_for_bsp(t, [0.0; 3], [0.0; 3])? else { unreachable!("hull_for_bsp gives a bsp hull") };
            let test = if crate::consts::model_flags_has_origin(self.map.model(model)?.flags) && !is_null(t.angles) {
                matrix_itransform(&matrix_from_entity(t.angles, offset, 1.0), p)
            } else {
                sub(p, offset)
            };
            if hull.point_contents(hull.firstclipnode, test)? == contents::EMPTY {
                continue;
            }
            if rank_for_contents(t.skin) > rank_for_contents(*c) {
                *c = t.skin;
            }
        }
        if n.axis == -1 {
            return Ok(());
        }
        let a = n.axis as usize;
        if p[a] > n.dist {
            self.water_links(ents, p, c, n.children[0])?;
        }
        if p[a] < n.dist {
            self.water_links(ents, p, c, n.children[1])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_blend_converts_as_the_sse2_engine_does() {
        let seq = crate::studio::Sequence { bbmin: [0.0; 3], bbmax: [0.0; 3], blendstart: -90.0, blendend: 90.0 };
        // 10.9 * 3 = 32.7, truncated to 32: 255 * 122 / 180 = 172.83 -> 172, pitch zeroed.
        let mut p = 10.9;
        assert_eq!((player_blend(&seq, &mut p), p), (172, 0.0));
        // Below the range: blend 0, the pitch moved by start / 3.
        let mut p = -40.0;
        assert_eq!((player_blend(&seq, &mut p), p), (0, -10.0));
        // A NaN pitch converts to INT_MIN (cvttss2si), which is below the range, as in the engine.
        let mut p = f32::NAN;
        assert_eq!(player_blend(&seq, &mut p), 0);
        assert!(p.is_nan());
        assert_eq!((c_int(-0.9), c_int(3e9), c_int(-3e9)), (0, i32::MIN, i32::MIN));
    }

    #[test]
    fn sphere_test_keeps_the_engines_comparison() {
        // Through the centre, past it, and a NaN (the engine returns false only for `<= 0.000001`).
        assert!(sphere_intersect([0.0; 3], 4.0, [-10.0, 0.0, 0.0], [20.0, 0.0, 0.0]));
        assert!(!sphere_intersect([0.0; 3], 4.0, [-10.0, 3.0, 0.0], [20.0, 0.0, 0.0]));
        assert!(sphere_intersect([0.0; 3], 4.0, [f32::NAN, 0.0, 0.0], [20.0, 0.0, 0.0]));
    }
}
