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
}

/// One server world: the map, the entities by edict number, the area tree, and the settings that change
/// answers.
#[derive(Clone, Debug)]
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
    bodies: Vec<Option<Body>>,
    pub area: AreaTree,
}

/// The hull chosen for an entity, with its `clip_mins` (box hulls have none: zero).
enum Chosen<'a> {
    Bsp(Hull<'a>, Vec3),
    Box(BoxHull),
}

impl Chosen<'_> {
    fn hull(&self) -> Hull<'_> {
        match self {
            Chosen::Bsp(h, _) => *h,
            Chosen::Box(b) => b.hull(),
        }
    }
    fn clip_mins(&self) -> Vec3 {
        match self {
            Chosen::Bsp(_, m) => *m,
            Chosen::Box(_) => [0.0; 3],
        }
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
        SvWorld {
            area: AreaTree::new(mins, maxs),
            map,
            features: Features::default(),
            skysphere: false,
            clienttrace: 1.0,
            groupop: 0,
            groupmask: 0,
            bodies: Vec::new(),
        }
    }

    /// Sets or frees (`None`) an edict's body. Linking is separate, as in the engine.
    pub fn set_body(&mut self, ent: u32, body: Option<Body>) {
        let i = ent as usize;
        if self.bodies.len() <= i {
            self.bodies.resize(i + 1, None);
        }
        if body.is_none() {
            self.area.unlink(ent);
        }
        self.bodies[i] = body;
    }

    /// `SV_IsValidEdict`: in use (not free).
    pub fn body(&self, ent: u32) -> Option<&Body> {
        self.bodies.get(ent as usize).and_then(Option::as_ref)
    }

    fn valid(&self, ent: u32) -> bool {
        self.body(ent).is_some()
    }

    fn get(&self, ent: u32) -> Result<&Body, Error> {
        self.body(ent).ok_or(Error::Malformed("entity not in use"))
    }

    /// The area-tree part of `SV_LinkEdict` (`sv_world.c:627-693`), after the game set the absolute box: the
    /// world and free edicts are never linked, a non-solid entity without special contents is only unlinked.
    pub fn link(&mut self, ent: u32) {
        self.area.unlink(ent);
        if ent == 0 {
            return;
        }
        let Some(b) = self.body(ent) else { return };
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
    pub fn clip_move_to_entity(&self, ent: u32, start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3, trace_flags: i32) -> Result<Trace, Error> {
        let b = self.get(ent)?;
        self.clip_move_body(ent, b, start, mins, maxs, end, trace_flags)
    }

    #[allow(clippy::too_many_arguments)]
    fn clip_move_body(&self, ent: u32, b: &Body, start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3, trace_flags: i32) -> Result<Trace, Error> {
        let mut trace = Trace::init(end);
        let (chosen, mut offset) = match b.model {
            Some(ModelRef::Studio(st)) => {
                // SV_HullForStudioModel (`:279-352`)
                let size = sub(maxs, mins);
                let mut complex = false;
                if is_null(size) && trace_flags & FTRACE_SIMPLEBOX == 0 {
                    complex = true;
                    if b.flags & (flags::CLIENT | flags::FAKECLIENT) != 0 && self.clienttrace == 0.0 {
                        complex = false; // no hitboxes for clients: their box
                    }
                }
                if st.flags & crate::studio::STUDIO_TRACE_HITBOX != 0 || complex {
                    return Err(Error::Unsupported("studio hitbox trace (task 4, last step)"));
                }
                self.hull_for_entity(b, mins, maxs)?
            }
            _ => self.hull_for_entity(b, mins, maxs)?,
        };
        let rotated = (b.solid == solid::BSP || b.solid == solid::PORTAL) && !is_null(b.angles);
        // keep untransformed bbox less than 45 degress or train on subtransit.bsp will stop working
        let transform_bbox = self.features.pusher_ext && (check_angles(b.angles[0]) || check_angles(b.angles[2])) && !is_null(mins);
        let hull = chosen.hull();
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
        hull.trace(start_l, end_l, &mut trace)?;
        if trace.fraction != 1.0 {
            // compute endpos (generic case)
            trace.endpos = lerp(start, trace.fraction, end);
            if let Some(m) = &matrix {
                let (n, d) = matrix_transform_positive_plane(m, trace.plane.normal, trace.plane.dist);
                trace.plane.normal = n;
                trace.plane.dist = d;
            } else {
                trace.plane.dist = dot(trace.endpos, trace.plane.normal);
            }
        }
        if trace.fraction < 1.0 || trace.startsolid {
            trace.ent = Some(ent);
        }
        Ok(trace)
    }

    /// `SV_CheckSphereIntersection` (`sv_world.c:107-139`): only clients are tested, against a sphere from
    /// their studio sequence's box.
    fn sphere_intersection(&self, b: &Body) -> Result<bool, Error> {
        if b.flags & (flags::CLIENT | flags::FAKECLIENT) == 0 {
            return Ok(true);
        }
        match b.model {
            Some(ModelRef::Studio(_)) => Err(Error::Unsupported("sphere test against a client's studio sequence")),
            _ => Ok(true), // no model, or not a studio model: no extradata
        }
    }

    /// `SV_ClipToEntity` (`sv_world.c:1090-1179`): false stops the walk of the current list (the trace is
    /// all solid).
    fn clip_to_entity(&self, touch: u32, clip: &mut MoveClip) -> Result<bool, Error> {
        let t = self.get(touch)?;
        let pass = self.body(clip.passedict);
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
        if t.solid != solid::SLIDEBOX && !self.sphere_intersection(t)? {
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
            self.clip_move_body(touch, t, clip.start, clip.mins2, clip.maxs2, clip.end, clip.trace_flags)?
        } else {
            self.clip_move_body(touch, t, clip.start, clip.mins, clip.maxs, clip.end, clip.trace_flags)?
        };
        combine(&mut clip.trace, tr, touch);
        Ok(true)
    }

    /// `SV_ClipToLinks` and `SV_ClipToPortals` (`sv_world.c:1188-1245`): each node's list in link order, then
    /// the children the box reaches.
    fn clip_to_links(&self, node: usize, list: List, clip: &mut MoveClip) -> Result<(), Error> {
        let n = &self.area.nodes[node];
        let mut stopped = false;
        for &touch in &n.lists[list as usize] {
            if !self.clip_to_entity(touch, clip)? {
                stopped = true; // trace.allsolid
                break;
            }
        }
        if stopped || n.axis == -1 {
            return Ok(());
        }
        let a = n.axis as usize;
        if clip.boxmaxs[a] > n.dist {
            self.clip_to_links(n.children[0], list, clip)?;
        }
        if clip.boxmins[a] < n.dist {
            self.clip_to_links(n.children[1], list, clip)?;
        }
        Ok(())
    }

    /// `SV_Move` (`sv_world.c:1295-1341`): the world first; if it lets the move start, the entities along
    /// the shortened move, and the fraction scaled back to the whole move. `pass` is the entity to skip
    /// (`None`: the world, as the engine substitutes it). `kind` is the game's `fNoMonsters` value: the low
    /// byte is the move type, the rest `ignoretrans`.
    #[allow(clippy::too_many_arguments)]
    pub fn sv_move(&self, start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3, kind: i32, pass: Option<u32>, monsterclip: bool, trace_flags: i32) -> Result<Trace, Error> {
        let world = self.clip_move_to_entity(0, start, mins, maxs, end, trace_flags)?;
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
        self.clip_to_links(0, List::Solid, &mut clip)?;
        self.clip_to_links(0, List::Portal, &mut clip)?;
        clip.trace.fraction *= world.fraction;
        Ok(clip.trace)
    }

    /// `pfnTraceLine` (`sv_game.c:2097-2105`): a point move; a missing or freed hit entity becomes the world.
    pub fn trace_line(&self, v1: Vec3, v2: Vec3, no_monsters: i32, skip: Option<u32>, trace_flags: i32) -> Result<Trace, Error> {
        let mut t = self.sv_move(v1, [0.0; 3], [0.0; 3], v2, no_monsters, skip, false, trace_flags)?;
        if !t.ent.is_some_and(|e| self.valid(e)) {
            t.ent = Some(0);
        }
        Ok(t)
    }

    /// `pfnTraceHull` (`sv_game.c:2130-2139`): the move with the world model's clipping hull box `hull`
    /// (out of range: 0).
    pub fn trace_hull(&self, v1: Vec3, v2: Vec3, no_monsters: i32, hull: i32, skip: Option<u32>, trace_flags: i32) -> Result<Trace, Error> {
        let h = if (0..=3).contains(&hull) { hull as usize } else { 0 };
        let (mins, maxs) = (self.map.clip_mins(0, h)?, self.map.clip_maxs(0, h)?);
        self.sv_move(v1, mins, maxs, v2, no_monsters, skip, false, trace_flags)
    }

    /// `pfnTraceModel` (`sv_game.c:2170-2210`): one entity alone; a brush model is clipped as a pusher.
    /// `None` when the edict is not valid (the engine leaves the result untouched).
    pub fn trace_model(&self, v1: Vec3, v2: Vec3, hull: i32, ent: u32, trace_flags: i32) -> Result<Option<Trace>, Error> {
        let Some(b) = self.body(ent) else { return Ok(None) };
        let h = if (0..=3).contains(&hull) { hull as usize } else { 0 };
        let (mins, maxs) = (self.map.clip_mins(0, h)?, self.map.clip_maxs(0, h)?);
        if b.solid == solid::CUSTOM {
            return Err(Error::Unsupported("SOLID_CUSTOM (game physics callback)"));
        }
        let t = if matches!(b.model, Some(ModelRef::Brush(_))) {
            let mut pusher = b.clone();
            pusher.movetype = movetype::PUSH;
            pusher.solid = solid::BSP;
            self.clip_move_body(ent, &pusher, v1, mins, maxs, v2, trace_flags)?
        } else {
            self.clip_move_body(ent, b, v1, mins, maxs, v2, trace_flags)?
        };
        Ok(Some(t))
    }

    /// `pfnTraceTexture` -> `SV_TraceSurface` (`sv_world.c:1393-1437`): the surface a line hits on a brush
    /// entity (hull 0's offset), or `None`.
    pub fn trace_texture(&self, ent: u32, v1: Vec3, v2: Vec3) -> Result<Option<SurfaceId>, Error> {
        let Some(b) = self.body(ent) else { return Ok(None) };
        let Some(ModelRef::Brush(model)) = b.model else { return Ok(None) };
        self.map.trace_surface(model, b.origin, b.angles, v1, v2)
    }

    /// `SV_PointContents` (`sv_world.c:775-804`): the world's hull 0 from node 0, then the non-solid brush
    /// entities in the area tree (`SV_WaterLinks`), by contents rank. Returns `(contents with currents folded
    /// into water, true contents)`.
    pub fn point_contents(&self, p: Vec3) -> Result<(i32, i32), Error> {
        let mut c = self.map.hull(0, 0)?.point_contents(0, p)?;
        self.water_links(p, &mut c, 0)?;
        Ok((fold_current(c), c))
    }

    /// `SV_WaterLinks` (`sv_world.c:702-767`). A point exactly on a node's plane visits neither child.
    fn water_links(&self, p: Vec3, c: &mut i32, node: usize) -> Result<(), Error> {
        let n = &self.area.nodes[node];
        for &e in &n.lists[List::Solid as usize] {
            let t = self.get(e)?;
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
            let (chosen, offset) = self.hull_for_bsp(t, [0.0; 3], [0.0; 3])?;
            let hull = chosen.hull();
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
            self.water_links(p, c, n.children[0])?;
        }
        if p[a] < n.dist {
            self.water_links(p, c, n.children[1])?;
        }
        Ok(())
    }
}
