// SPDX-License-Identifier: GPL-3.0-or-later
//! Entity physics (`engine/server/sv_phys.c`), ported for the move types of this slice: `NONE`, `NOCLIP`, the
//! toss family (`TOSS`, `BOUNCE`, `FLY`, `FLYMISSILE`, `BOUNCEMISSILE`) and `PUSH`, with their thinks, touches
//! and blocks, and trigger touches through the area tree (`SV_TouchLinks`, `sv_world.c:499-579`).
//!
//! Single precision in the C operation order, as everywhere else. Every game call goes through
//! [`Engine::event`], and after each one the engine re-checks the slot it was working on (rule R6): the game may
//! have freed it (`remove`) or changed any field.

use csrs_game::{EntFlags, EntityStore, Game, MoveType, Record, Solid, TraceResult, Vec3};
use csrs_world::consts::contents;
use csrs_world::math::{matrix_from_entity, matrix_itransform, matrix_transform};
use csrs_world::ModelRef;

use crate::view::StoreView;
use crate::{is_null, trace_result, vec_ma, Cx, Engine, State};

/// `ON_EPSILON` (`common/const.h`).
const ON_EPSILON: f32 = 0.1;
/// `MOVE_*`.
const MOVE_NORMAL: i32 = 0;
const MOVE_NOMONSTERS: i32 = 1;
const MOVE_MISSILE: i32 = 2;
/// `CONTENTS_CURRENT_*` directions (`sv_phys.c:22-30`).
const CURRENT_TABLE: [Vec3; 6] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
/// `MODEL_HAS_ORIGIN` (`common/com_model.h`).
const MODEL_HAS_ORIGIN: u32 = 1 << 1;

/// A world trace through the store's view; a refused query is noted and answered as an empty move. The arguments
/// are `SV_Move`'s.
#[allow(clippy::too_many_arguments)]
fn sv_move<S: EntityStore>(e: &mut Engine<S>, start: Vec3, mins: Vec3, maxs: Vec3, end: Vec3, kind: i32, pass: usize, monsterclip: bool) -> csrs_world::Trace {
    let Some(w) = e.world.as_ref() else {
        return csrs_world::Trace { fraction: 1.0, endpos: end, ..Default::default() };
    };
    match w.sv_move(&StoreView { engine: &*e }, start, mins, maxs, end, kind, Some(pass as u32), monsterclip, 0) {
        Ok(t) => t,
        Err(err) => {
            e.note_world_error("SV_Move", &err);
            csrs_world::Trace { fraction: 1.0, endpos: end, ..Default::default() }
        }
    }
}

fn point_contents<S: EntityStore>(e: &mut Engine<S>, p: Vec3) -> (i32, i32) {
    let Some(w) = e.world.as_ref() else { return (contents::EMPTY, contents::EMPTY) };
    match w.point_contents(&StoreView { engine: &*e }, p) {
        Ok(c) => c,
        Err(err) => {
            e.note_world_error("SV_PointContents", &err);
            (contents::EMPTY, contents::EMPTY)
        }
    }
}

/// `SV_Physics` (`sv_phys.c:1780-1825`): `StartFrame`, then every slot in index order except the clients, the
/// bound re-read on every step (an entity created during the frame runs in it).
pub(crate) fn physics<S, G>(e: &mut Engine<S>, game: &mut G)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    e.globals_time = e.time;
    e.event(game, "dll.StartFrame", None, |g, cx| g.start_frame(cx));
    let mut i = 0;
    while i < e.num_entities {
        let client = i > 0 && i <= usize::from(e.settings.max_clients);
        if e.in_use(i) && !client {
            physics_entity(e, game, i);
        }
        i += 1;
    }
    if e.force_retouch != 0.0 {
        e.force_retouch -= 1.0;
    }
    e.framecount += 1;
}

/// `SV_Physics_Entity` (`sv_phys.c:1692-1752`).
fn physics_entity<S, G>(e: &mut Engine<S>, game: &mut G, i: usize)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    update_base_velocity(e, i);
    let ft = e.frametime as f32;
    let r = e.rec_mut(i);
    if !r.flags().contains(EntFlags::BASEVELOCITY) && !is_null(r.basevelocity()) {
        let v = vec_ma(r.velocity(), 1.0 + ft * 0.5, r.basevelocity());
        r.set_velocity(v);
        r.set_basevelocity([0.0; 3]);
    }
    r.set_flags(r.flags().without(EntFlags::BASEVELOCITY));
    if e.force_retouch != 0.0 {
        e.link_touch(game, i);
        if !e.in_use(i) {
            return;
        }
    }
    let mt = e.rec(i).movetype();
    match mt {
        MoveType::NONE => {
            run_think(e, game, i);
        }
        MoveType::NOCLIP => physics_noclip(e, game, i),
        MoveType::FLY | MoveType::TOSS | MoveType::BOUNCE | MoveType::FLYMISSILE | MoveType::BOUNCEMISSILE => physics_toss(e, game, i),
        MoveType::PUSH => physics_pusher(e, game, i),
        MoveType::WALK => e.messages.push(format!("SV_Physics: bad movetype {} on entity {i}", mt.0)),
        _ => {
            // FOLLOW, STEP, PUSHSTEP, COMPOUND: not in this slice (5c). The C engine would move the entity.
            e.messages.push(format!("SV_Physics: movetype {} not implemented (entity {i})", mt.0));
        }
    }
    if e.state == State::Active && e.in_use(i) && e.rec(i).flags().contains(EntFlags::KILLME) {
        e.free_edict(i, true);
    }
}

/// `SV_UpdateBaseVelocity` (`sv_phys.c:159-177`).
pub(crate) fn update_base_velocity<S: EntityStore>(e: &mut Engine<S>, i: usize) {
    let r = e.rec(i);
    if !r.flags().contains(EntFlags::ONGROUND) {
        return;
    }
    let Some(g) = r.groundentity().and_then(|g| e.resolve(g)) else { return };
    let gr = e.rec(g);
    if !gr.flags().contains(EntFlags::CONVEYOR) {
        return;
    }
    let (speed, dir) = (gr.speed(), gr.movedir());
    let r = e.rec_mut(i);
    if r.flags().contains(EntFlags::BASEVELOCITY) {
        let v = vec_ma(r.basevelocity(), speed, dir);
        r.set_basevelocity(v);
    } else {
        r.set_basevelocity([dir[0] * speed, dir[1] * speed, dir[2] * speed]);
    }
    r.set_flags(r.flags().with(EntFlags::BASEVELOCITY));
}

/// `SV_CheckVelocity` (`sv_phys.c:68-103`).
fn check_velocity<S: EntityStore>(e: &mut Engine<S>, i: usize) {
    let maxv = e.settings.maxvelocity;
    let r = e.rec_mut(i);
    let (mut v, mut o) = (r.velocity(), r.origin());
    for k in 0..3 {
        if v[k].is_nan() {
            v[k] = 0.0;
        }
        if o[k].is_nan() {
            o[k] = 0.0;
        }
    }
    let wishspd = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    let maxspd = maxv * maxv * 1.73;
    if wishspd > maxspd {
        let s = maxv / wishspd.sqrt();
        v = [v[0] * s, v[1] * s, v[2] * s];
    }
    r.set_velocity(v);
    r.set_origin(o);
}

/// `SV_TryThink` (`sv_phys.c:206-226`): `Think` if `nextthink` falls in this frame; time never runs backwards.
fn try_think<S, G>(e: &mut Engine<S>, game: &mut G, i: usize, frametime: f64, time: f64) -> bool
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let thinktime = e.rec(i).nextthink();
    if thinktime <= 0.0 || f64::from(thinktime) > time + frametime {
        return false;
    }
    e.rec_mut(i).set_nextthink(0.0);
    e.globals_time = f64::from(thinktime).max(time);
    e.event(game, "dll.Think", Some(i), |g, cx| {
        let id = cx.e.id_of(i);
        g.think(cx, id)
    });
    true
}

/// `SV_RunThink` (`sv_phys.c:235-247`): false when the entity is gone afterwards.
pub(crate) fn run_think<S, G>(e: &mut Engine<S>, game: &mut G, i: usize) -> bool
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    if !e.rec(i).flags().contains(EntFlags::KILLME) {
        let (ft, t) = (e.frametime, e.time);
        if !try_think(e, game, i, ft, t) {
            return e.in_use(i);
        }
    }
    if e.in_use(i) && e.rec(i).flags().contains(EntFlags::KILLME) {
        e.free_edict(i, true);
    }
    e.in_use(i)
}

/// `SV_PlayerRunThink` (`sv_phys.c:259-275`): a player's `FL_KILLME` is cleared, not obeyed.
pub(crate) fn player_run_think<S, G>(e: &mut Engine<S>, game: &mut G, i: usize, frametime: f64, time: f64) -> bool
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    if !e.rec(i).flags().intersects(EntFlags::KILLME | EntFlags::DORMANT) && !try_think(e, game, i, frametime, time) {
        return e.in_use(i);
    }
    if e.in_use(i) && e.rec(i).flags().contains(EntFlags::KILLME) {
        let r = e.rec_mut(i);
        r.set_flags(r.flags().without(EntFlags::KILLME));
    }
    e.in_use(i)
}

/// `SV_CheckGroupTrace` (`server.h:723-729`) with the default group op (`svs.groupop` 0, AND).
fn group_ok<S: EntityStore>(e: &Engine<S>, a: usize, b: usize) -> bool {
    let (ga, gb) = (e.rec(a).groupinfo(), e.rec(b).groupinfo());
    ga == 0 || gb == 0 || ga & gb != 0
}

/// `SV_Impact` (`sv_phys.c:283-305`): both touches, each with the contact.
pub(crate) fn impact<S, G>(e: &mut Engine<S>, game: &mut G, e1: usize, e2: usize, tr: &TraceResult)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    if !e.in_use(e1) || !e.in_use(e2) {
        return;
    }
    if (e.rec(e1).flags() | e.rec(e2).flags()).contains(EntFlags::KILLME) || !group_ok(e, e1, e2) {
        return;
    }
    e.globals_time = e.time;
    if e.rec(e1).solid() != Solid::NOT {
        e.event(game, "dll.Touch", Some(e1), |g, cx| {
            let (a, b) = (cx.e.id_of(e1), cx.e.id_of(e2));
            g.touch(cx, a, b, tr)
        });
    }
    if e.in_use(e1) && e.in_use(e2) && e.rec(e2).solid() != Solid::NOT {
        e.event(game, "dll.Touch", Some(e2), |g, cx| {
            let (a, b) = (cx.e.id_of(e2), cx.e.id_of(e1));
            g.touch(cx, a, b, tr)
        });
    }
}

/// `SV_TouchLinks` (`sv_world.c:499-579`): every trigger in the area nodes the entity's box reaches, whose box it
/// overlaps (and, for a brush trigger, whose hull holds its origin), gets `Touch(trigger, ent)`.
///
/// The C walks a linked list and saves the next link before each `Touch`, so a trigger the game unlinks or relinks
/// during a touch changes the walk. Here the walk continues from the saved next trigger if it is still in the same
/// node's list (at its current place), and stops that node otherwise: identical unless a touch moves the next
/// trigger out of the node, where the C would follow a stale link [inferred; no measured case].
pub(crate) fn touch_links<S, G>(e: &mut Engine<S>, game: &mut G, ent: usize, node: usize)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let list = csrs_world::area::List::Trigger as usize;
    let mut k = 0;
    loop {
        let Some(w) = e.world.as_ref() else { return };
        let Some(&touch) = w.area.nodes[node].lists[list].get(k) else { break };
        let next = w.area.nodes[node].lists[list].get(k + 1).copied();
        let t = touch as usize;
        if e.in_use(ent) && trigger_hit(e, t, ent) {
            e.globals_time = e.time;
            e.event(game, "dll.Touch", Some(t), |g, cx| {
                let (a, b) = (cx.e.id_of(t), cx.e.id_of(ent));
                g.touch(cx, a, b, &TraceResult::default())
            });
        }
        let Some(next) = next else { break };
        let Some(w) = e.world.as_ref() else { return };
        match w.area.nodes[node].lists[list].iter().position(|&x| x == next) {
            Some(p) => k = p,
            None => break,
        }
    }
    if !e.in_use(ent) {
        return;
    }
    let Some(w) = e.world.as_ref() else { return };
    let n = &w.area.nodes[node];
    if n.axis == -1 {
        return;
    }
    let (axis, dist, children) = (n.axis as usize, n.dist, n.children);
    let r = e.rec(ent);
    let (lo, hi) = (r.absmin(), r.absmax());
    if hi[axis] > dist {
        touch_links(e, game, ent, children[0]);
    }
    if e.in_use(ent) && lo[axis] < dist {
        touch_links(e, game, ent, children[1]);
    }
}

/// The per-trigger tests of `SV_TouchLinks`.
fn trigger_hit<S: EntityStore>(e: &mut Engine<S>, t: usize, ent: usize) -> bool {
    if t == ent || !e.in_use(t) || e.rec(t).solid() != Solid::TRIGGER || !group_ok(e, t, ent) {
        return false;
    }
    let (tr, er) = (e.rec(t), e.rec(ent));
    if !csrs_world::math::bounds_intersect(er.absmin(), er.absmax(), tr.absmin(), tr.absmax()) {
        return false;
    }
    if let Some(ModelRef::Brush(_)) = e.model_of(t) {
        let (origin, mins, maxs) = (er.origin(), er.mins(), er.maxs());
        let Some(w) = e.world.as_ref() else { return false };
        match w.trigger_contains(&StoreView { engine: &*e }, t as u32, origin, mins, maxs) {
            Ok(inside) => inside,
            Err(err) => {
                e.note_world_error("SV_TouchLinks", &err);
                false
            }
        }
    } else {
        true
    }
}

/// `SV_AngularMove` / `SV_LinearMove` (`sv_phys.c:313-377`): integrate, with friction towards rest.
fn friction_move(v: &mut Vec3, frametime: f32, friction: f32, stopspeed: f32, svfriction: f32) {
    if friction == 0.0 {
        return;
    }
    let adjustment = frametime * (stopspeed / 10.0) * svfriction * friction.abs();
    for x in v.iter_mut() {
        if *x > 0.0 {
            *x -= adjustment;
            if *x < 0.0 {
                *x = 0.0;
            }
        } else {
            *x += adjustment;
            if *x > 0.0 {
                *x = 0.0;
            }
        }
    }
}

fn angular_move<S: EntityStore>(e: &mut Engine<S>, i: usize, frametime: f32, friction: f32) {
    let (ss, sf) = (e.settings.stopspeed, e.settings.friction);
    let r = e.rec_mut(i);
    r.set_angles(vec_ma(r.angles(), frametime, r.avelocity()));
    let mut av = r.avelocity();
    friction_move(&mut av, frametime, friction, ss, sf);
    r.set_avelocity(av);
}

fn linear_move<S: EntityStore>(e: &mut Engine<S>, i: usize, frametime: f32, friction: f32) {
    let (ss, sf) = (e.settings.stopspeed, e.settings.friction);
    let r = e.rec_mut(i);
    r.set_origin(vec_ma(r.origin(), frametime, r.velocity()));
    let mut v = r.velocity();
    friction_move(&mut v, frametime, friction, ss, sf);
    r.set_velocity(v);
}

fn in_water(c: i32) -> bool {
    c <= contents::WATER && c > contents::TRANSLUCENT
}

/// `SV_CheckWater` (`sv_phys.c:434-496`): water level 0-3 from three points; currents push the base velocity.
fn check_water<S: EntityStore>(e: &mut Engine<S>, i: usize) -> bool {
    let r = e.rec(i);
    let (lo, hi, view) = (r.absmin(), r.absmax(), r.view_ofs());
    let mut point = [(hi[0] + lo[0]) * 0.5, (hi[1] + lo[1]) * 0.5, lo[2] + 1.0];
    let r = e.rec_mut(i);
    r.set_watertype(contents::EMPTY);
    r.set_waterlevel(0);
    let (cont, _) = point_contents(e, point);
    if in_water(cont) {
        let (_, truecont) = point_contents(e, point);
        e.rec_mut(i).set_watertype(cont);
        e.rec_mut(i).set_waterlevel(1);
        if lo[2] != hi[2] {
            point[2] = (lo[2] + hi[2]) * 0.5;
            let (c2, _) = point_contents(e, point);
            if in_water(c2) {
                e.rec_mut(i).set_waterlevel(2);
                point = [point[0] + view[0], point[1] + view[1], point[2] + view[2]];
                let (c3, _) = point_contents(e, point);
                if in_water(c3) {
                    e.rec_mut(i).set_waterlevel(3);
                }
            }
        } else {
            e.rec_mut(i).set_waterlevel(3);
        }
        if (contents::CURRENT_DOWN..=contents::CURRENT_0).contains(&truecont) {
            let r = e.rec_mut(i);
            let speed = 150.0 * r.waterlevel() as f32 / 3.0;
            let dir = CURRENT_TABLE[(contents::CURRENT_0 - truecont) as usize];
            r.set_basevelocity(vec_ma(r.basevelocity(), speed, dir));
        }
    }
    e.rec(i).waterlevel() > 1
}

/// `SV_CheckWaterTransition` (`sv_phys.c:1332-1402`): entering or leaving water plays a sound (one random draw).
fn check_water_transition<S: EntityStore>(e: &mut Engine<S>, i: usize) {
    let r = e.rec(i);
    let (lo, hi, view) = (r.absmin(), r.absmax(), r.view_ofs());
    let mut point = [(hi[0] + lo[0]) * 0.5, (hi[1] + lo[1]) * 0.5, lo[2] + 1.0];
    let (cont, _) = point_contents(e, point);
    if e.rec(i).watertype() == 0 {
        e.rec_mut(i).set_watertype(cont);
        e.rec_mut(i).set_waterlevel(1);
        return;
    }
    if in_water(cont) {
        if e.rec(i).watertype() == contents::EMPTY {
            e.water_sound(i, true);
            let r = e.rec_mut(i);
            let mut v = r.velocity();
            v[2] *= 0.5;
            r.set_velocity(v);
        }
        e.rec_mut(i).set_watertype(cont);
        e.rec_mut(i).set_waterlevel(1);
        if lo[2] != hi[2] {
            point[2] = (lo[2] + hi[2]) * 0.5;
            let (c2, _) = point_contents(e, point);
            if in_water(c2) {
                e.rec_mut(i).set_waterlevel(2);
                point = [point[0] + view[0], point[1] + view[1], point[2] + view[2]];
                let (c3, _) = point_contents(e, point);
                if in_water(c3) {
                    e.rec_mut(i).set_waterlevel(3);
                }
            }
        } else {
            e.rec_mut(i).set_waterlevel(3);
        }
    } else {
        if e.rec(i).watertype() != contents::EMPTY {
            e.water_sound(i, false);
        }
        e.rec_mut(i).set_watertype(contents::EMPTY);
        e.rec_mut(i).set_waterlevel(0);
    }
}

/// `SV_ClipVelocity` (`sv_phys.c:525-550`).
fn clip_velocity(v: Vec3, normal: Vec3, overbounce: f32) -> Vec3 {
    let backoff = (v[0] * normal[0] + v[1] * normal[1] + v[2] * normal[2]) * overbounce;
    let mut out = [0.0; 3];
    for k in 0..3 {
        let change = normal[k] * backoff;
        out[k] = v[k] - change;
        if out[k] > -1.0 && out[k] < 1.0 {
            out[k] = 0.0;
        }
    }
    out
}

/// `SV_AddGravity` (`sv_phys.c:710-726`): "add gravity incorrectly", as the C says.
fn add_gravity<S: EntityStore>(e: &mut Engine<S>, i: usize) {
    let (g, ft) = (e.settings.gravity, e.frametime as f32);
    let r = e.rec_mut(i);
    let eg = if r.gravity() != 0.0 { r.gravity() } else { 1.0 };
    let mut v = r.velocity();
    let mut bv = r.basevelocity();
    v[2] -= eg * g * ft;
    v[2] += bv[2] * ft;
    bv[2] = 0.0;
    r.set_velocity(v);
    r.set_basevelocity(bv);
    check_velocity(e, i);
}

/// `SV_AllowPushRotate` (`sv_phys.c:741-759`).
fn allow_push_rotate<S: EntityStore>(e: &Engine<S>, i: usize) -> bool {
    match e.model_of(i) {
        Some(ModelRef::Brush(m)) => {
            e.settings.features.pusher_ext && e.world.as_ref().and_then(|w| w.map.model(m).ok()).is_some_and(|m| m.flags & MODEL_HAS_ORIGIN != 0)
        }
        _ => true,
    }
}

/// `SV_PushEntity` (`sv_phys.c:766-823`): move by `lpush` (and turn by `apush`'s yaw), relink with trigger
/// touches, then the impact. Returns the trace and whether the move was blocked.
fn push_entity<S, G>(e: &mut Engine<S>, game: &mut G, i: usize, lpush: Vec3, apush: Vec3) -> (csrs_world::Trace, bool)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let r = e.rec(i);
    let monsterclip = r.flags().contains(EntFlags::MONSTERCLIP);
    let (origin, mins, maxs, mt, solid) = (r.origin(), r.mins(), r.maxs(), r.movetype(), r.solid());
    let end = [origin[0] + lpush[0], origin[1] + lpush[1], origin[2] + lpush[2]];
    let kind = if mt == MoveType::FLYMISSILE {
        MOVE_MISSILE
    } else if solid == Solid::TRIGGER || solid == Solid::NOT {
        MOVE_NOMONSTERS
    } else {
        MOVE_NORMAL
    };
    let trace = sv_move(e, origin, mins, maxs, end, kind, i, monsterclip);
    if trace.fraction != 0.0 {
        let active = e.state == State::Active;
        let rotate = allow_push_rotate(e, i);
        let r = e.rec_mut(i);
        r.set_origin(trace.endpos);
        if active && apush[1] != 0.0 && r.flags().contains(EntFlags::CLIENT) {
            let mut av = r.avelocity();
            av[1] += apush[1];
            r.set_avelocity(av);
            r.set_fixangle(2);
        }
        if rotate {
            let mut a = r.angles();
            a[1] += trace.fraction * apush[1];
            r.set_angles(a);
        }
    }
    e.link_touch(game, i);
    let blocked = if !e.in_use(i) {
        true
    } else {
        let mt = e.rec(i).movetype();
        if mt == MoveType::WALK || mt == MoveType::STEP || mt == MoveType::PUSHSTEP {
            let o = e.rec(i).origin();
            !(0..3).all(|k| (o[k] - end[k]).abs() <= ON_EPSILON)
        } else {
            true
        }
    };
    if let Some(hit) = trace.ent.map(|h| h as usize).filter(|&h| e.in_use(h)) {
        if e.in_use(i) {
            let tr = trace_result(e, &trace);
            impact(e, game, i, hit, &tr);
        }
    }
    (trace, blocked)
}

/// `SV_Physics_Noclip` (`sv_phys.c:1305-1320`): think, water, move freely, relink without touches.
fn physics_noclip<S, G>(e: &mut Engine<S>, game: &mut G, i: usize)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    if !run_think(e, game, i) {
        return;
    }
    check_water(e, i);
    let ft = e.frametime as f32;
    let r = e.rec_mut(i);
    r.set_origin(vec_ma(r.origin(), ft, r.velocity()));
    r.set_angles(vec_ma(r.angles(), ft, r.avelocity()));
    e.link_no_touch(i);
}

/// `SV_Physics_Toss` (`sv_phys.c:1409-1545`).
fn physics_toss<S, G>(e: &mut Engine<S>, game: &mut G, i: usize)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    check_water(e, i);
    if !run_think(e, game, i) {
        return;
    }
    let ground = e.rec(i).groundentity().and_then(|g| e.resolve(g));
    if e.rec(i).velocity()[2] > 0.0 {
        let r = e.rec_mut(i);
        r.set_flags(r.flags().without(EntFlags::ONGROUND));
    }
    if ground.map_or(true, |g| e.rec(g).flags().intersects(EntFlags::MONSTER | EntFlags::CLIENT)) {
        let r = e.rec_mut(i);
        r.set_flags(r.flags().without(EntFlags::ONGROUND));
    }
    let r = e.rec_mut(i);
    if r.flags().contains(EntFlags::ONGROUND) && is_null(r.velocity()) {
        r.set_avelocity([0.0; 3]);
        if is_null(r.basevelocity()) {
            return;
        }
    }
    check_velocity(e, i);
    let mt = e.rec(i).movetype();
    if !matches!(mt, MoveType::FLY | MoveType::FLYMISSILE | MoveType::BOUNCEMISSILE) {
        add_gravity(e, i);
    }
    let ft = e.frametime as f32;
    let friction = if matches!(mt, MoveType::TOSS | MoveType::BOUNCE) { e.rec(i).friction() } else { 0.0 };
    angular_move(e, i, ft, friction);
    let r = e.rec_mut(i);
    let bv = r.basevelocity();
    let v = r.velocity();
    r.set_velocity([v[0] + bv[0], v[1] + bv[1], v[2] + bv[2]]);
    check_velocity(e, i);
    let r = e.rec_mut(i);
    let v = r.velocity();
    let mv = [v[0] * ft, v[1] * ft, v[2] * ft];
    let bv = r.basevelocity();
    r.set_velocity([v[0] - bv[0], v[1] - bv[1], v[2] - bv[2]]);
    let (trace, _) = push_entity(e, game, i, mv, [0.0; 3]);
    if !e.in_use(i) {
        return;
    }
    check_velocity(e, i);
    if trace.allsolid {
        let r = e.rec_mut(i);
        r.set_avelocity([0.0; 3]);
        r.set_velocity([0.0; 3]);
        return;
    }
    if trace.fraction == 1.0 {
        check_water_transition(e, i);
        return;
    }
    let mt = e.rec(i).movetype();
    let backoff = if mt == MoveType::BOUNCE {
        2.0 - e.rec(i).friction()
    } else if mt == MoveType::BOUNCEMISSILE {
        2.0
    } else {
        1.0
    };
    let gft = e.settings.gravity * ft;
    let hit = trace.ent.and_then(|h| e.entity_at(h as u16));
    let r = e.rec_mut(i);
    r.set_velocity(clip_velocity(r.velocity(), trace.plane.normal, backoff));
    if trace.plane.normal[2] > 0.7 {
        let (v, bv) = (r.velocity(), r.basevelocity());
        let m = [v[0] + bv[0], v[1] + bv[1], v[2] + bv[2]];
        let vel = m[0] * m[0] + m[1] * m[1] + m[2] * m[2];
        if v[2] < gft {
            r.set_groundentity(hit);
            r.set_flags(r.flags().with(EntFlags::ONGROUND));
            let mut v = r.velocity();
            v[2] = 0.0;
            r.set_velocity(v);
        }
        if vel < 900.0 || (mt != MoveType::BOUNCE && mt != MoveType::BOUNCEMISSILE) {
            r.set_flags(r.flags().with(EntFlags::ONGROUND));
            r.set_groundentity(hit);
            r.set_avelocity([0.0; 3]);
            r.set_velocity([0.0; 3]);
        } else {
            let f = (1.0 - trace.fraction) * ft * 0.9;
            let v = r.velocity();
            let m = [v[0] * f, v[1] * f, v[2] * f];
            let m = vec_ma(m, f, r.basevelocity());
            push_entity(e, game, i, m, [0.0; 3]);
            if !e.in_use(i) {
                return;
            }
        }
    }
    check_water_transition(e, i);
}

/// `SV_TestEntityPosition` (`sv_phys.c:184-204`): whether the entity is in solid where it stands.
fn test_entity_position<S: EntityStore>(e: &mut Engine<S>, i: usize, blocker: Option<usize>) -> bool {
    let r = e.rec(i);
    if r.flags().intersects(EntFlags::CLIENT | EntFlags::FAKECLIENT) {
        let hull = usize::from(r.flags().contains(EntFlags::DUCKING));
        let (mins, maxs) = (e.hulls.mins[hull], e.hulls.maxs[hull]);
        crate::cx::set_min_max_size(e, i, mins, maxs, true);
    }
    let r = e.rec(i);
    let (o, mins, maxs, mc) = (r.origin(), r.mins(), r.maxs(), r.flags().contains(EntFlags::MONSTERCLIP));
    let trace = sv_move(e, o, mins, maxs, o, MOVE_NORMAL, i, mc);
    if let (Some(b), Some(hit)) = (blocker.filter(|&b| e.in_use(b)), trace.ent.map(|h| h as usize).filter(|&h| e.in_use(h))) {
        if e.rec(hit).movetype() == MoveType::PUSH || hit == b {
            return trace.startsolid;
        }
        return false;
    }
    trace.startsolid
}

/// `SV_CanPushed` (`sv_phys.c:828-845`).
fn can_pushed(mt: MoveType) -> bool {
    !matches!(mt, MoveType::NONE | MoveType::PUSH | MoveType::FOLLOW | MoveType::NOCLIP | MoveType::COMPOUND)
}

/// `SV_CanBlock` (`sv_phys.c:850-867`): a dead body (non-solid) clears its bounds instead of blocking.
fn can_block<S: EntityStore>(e: &mut Engine<S>, i: usize) -> bool {
    let r = e.rec_mut(i);
    if r.mins()[0] == r.maxs()[0] {
        return false;
    }
    if r.solid() == Solid::NOT || r.solid() == Solid::TRIGGER {
        let mut m = r.mins();
        m[0] = 0.0;
        m[1] = 0.0;
        r.set_mins(m);
        r.set_maxs(m);
        return false;
    }
    true
}

struct Pushed {
    ent: usize,
    origin: Vec3,
    angles: Vec3,
    fixangle: i32,
}

/// One push: a move (`lmove`) or a turn (`amove` with the pusher's matrices before and after), the box it sweeps,
/// and the time it took.
struct Push {
    pusher: usize,
    lmove: Option<Vec3>,
    amove: Vec3,
    bounds: (Vec3, Vec3),
    rotate: Option<(csrs_world::math::Matrix4, csrs_world::math::Matrix4)>,
    movetime: f32,
}

/// The candidates of a push, in slot order: what `SV_PushMove`/`SV_PushRotate` test.
fn push_candidates<S, G>(e: &mut Engine<S>, game: &mut G, p: &Push, pushed: &mut Vec<Pushed>) -> Option<usize>
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let Push { pusher, lmove, amove, bounds, ref rotate, movetime } = *p;
    let oldsolid = e.rec(pusher).solid();
    let pusher_id = e.id_of(pusher);
    let mut c = 1;
    while c < e.num_entities {
        let check = c;
        c += 1;
        if !e.in_use(check) || !e.in_use(pusher) || !can_pushed(e.rec(check).movetype()) {
            continue;
        }
        e.rec_mut(pusher).set_solid(Solid::NOT);
        let block = test_entity_position(e, check, Some(pusher));
        e.rec_mut(pusher).set_solid(oldsolid);
        if block {
            continue;
        }
        let r = e.rec(check);
        let on_pusher = r.flags().contains(EntFlags::ONGROUND) && r.groundentity() == Some(pusher_id);
        if !on_pusher {
            let (lo, hi) = (r.absmin(), r.absmax());
            let (mins, maxs) = bounds;
            if lo[0] >= maxs[0] || lo[1] >= maxs[1] || lo[2] >= maxs[2] || hi[0] <= mins[0] || hi[1] <= mins[1] || hi[2] <= mins[2] {
                continue;
            }
            if !test_entity_position(e, check, None) {
                continue;
            }
        }
        let r = e.rec(check);
        pushed.push(Pushed { ent: check, origin: r.origin(), angles: r.angles(), fixangle: r.fixangle() });
        let mut lm = match (lmove, rotate) {
            (Some(l), _) => {
                if r.movetype() != MoveType::WALK {
                    let rm = e.rec_mut(check);
                    rm.set_flags(rm.flags().without(EntFlags::ONGROUND));
                }
                l
            }
            (None, Some((start_l, end_l))) => {
                let org = if matches!(r.movetype(), MoveType::PUSHSTEP | MoveType::STEP) {
                    let (lo, hi) = (r.absmin(), r.absmax());
                    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5]
                } else {
                    r.origin()
                };
                let temp = matrix_itransform(start_l, org);
                let org2 = matrix_transform(end_l, temp);
                [org2[0] - org[0], org2[1] - org[1], org2[2] - org[2]]
            }
            (None, None) => [0.0; 3],
        };
        if lmove.is_none() && e.rec(check).movetype() != MoveType::WALK {
            let dmg = e.rec(pusher).dmg();
            let rm = e.rec_mut(check);
            if lm[2] != 0.0 {
                rm.set_flags(rm.flags().without(EntFlags::ONGROUND));
            }
            if lm[2] < 0.0 && dmg == 0.0 {
                lm[2] = 0.0;
            }
        }
        e.rec_mut(pusher).set_solid(Solid::NOT);
        let (_, block) = push_entity(e, game, check, lm, amove);
        if e.in_use(pusher) {
            e.rec_mut(pusher).set_solid(oldsolid);
        }
        if !e.in_use(check) {
            continue;
        }
        if lmove.is_none() && block && e.rec(check).movetype() != MoveType::WALK {
            let rm = e.rec_mut(check);
            rm.set_flags(rm.flags().without(EntFlags::ONGROUND));
        }
        if test_entity_position(e, check, None) && block {
            if !can_block(e, check) {
                continue;
            }
            let lt = e.rec(pusher).ltime();
            e.rec_mut(pusher).set_ltime(lt - movetime);
            // Move back what was moved, newest first, so an entity pushed twice ends where it started.
            for p in pushed.iter().rev() {
                if !e.in_use(p.ent) {
                    continue;
                }
                let rm = e.rec_mut(p.ent);
                rm.set_origin(p.origin);
                rm.set_angles(p.angles);
                if lmove.is_none() {
                    rm.set_fixangle(p.fixangle);
                }
                if p.ent == check {
                    e.link_touch(game, p.ent);
                } else {
                    e.link_no_touch(p.ent);
                }
            }
            return Some(check);
        }
    }
    None
}

/// `SV_PushMove` (`sv_phys.c:872-981`).
fn push_move<S, G>(e: &mut Engine<S>, game: &mut G, pusher: usize, movetime: f32) -> Option<usize>
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let r = e.rec_mut(pusher);
    if is_null(r.velocity()) {
        r.set_ltime(r.ltime() + movetime);
        return None;
    }
    let v = r.velocity();
    let lmove = [v[0] * movetime, v[1] * movetime, v[2] * movetime];
    let (lo, hi) = (r.absmin(), r.absmax());
    let bounds = ([lo[0] + lmove[0], lo[1] + lmove[1], lo[2] + lmove[2]], [hi[0] + lmove[0], hi[1] + lmove[1], hi[2] + lmove[2]]);
    let mut pushed = vec![Pushed { ent: pusher, origin: r.origin(), angles: r.angles(), fixangle: r.fixangle() }];
    linear_move(e, pusher, movetime, 0.0);
    e.link_no_touch(pusher);
    let r = e.rec_mut(pusher);
    r.set_ltime(r.ltime() + movetime);
    if r.solid() == Solid::NOT {
        return None;
    }
    push_candidates(e, game, &Push { pusher, lmove: Some(lmove), amove: [0.0; 3], bounds, rotate: None, movetime }, &mut pushed)
}

/// `SV_PushRotate` (`sv_phys.c:986-1117`).
fn push_rotate<S, G>(e: &mut Engine<S>, game: &mut G, pusher: usize, movetime: f32) -> Option<usize>
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let r = e.rec_mut(pusher);
    if is_null(r.avelocity()) {
        r.set_ltime(r.ltime() + movetime);
        return None;
    }
    let av = r.avelocity();
    let amove = [av[0] * movetime, av[1] * movetime, av[2] * movetime];
    let start_l = matrix_from_entity(r.angles(), r.origin(), 1.0);
    let mut pushed = vec![Pushed { ent: pusher, origin: r.origin(), angles: r.angles(), fixangle: r.fixangle() }];
    let friction = r.friction();
    angular_move(e, pusher, movetime, friction);
    e.link_no_touch(pusher);
    let r = e.rec_mut(pusher);
    r.set_ltime(r.ltime() + movetime);
    if r.solid() == Solid::NOT {
        return None;
    }
    let end_l = matrix_from_entity(r.angles(), r.origin(), 1.0);
    let bounds = (r.absmin(), r.absmax());
    push_candidates(e, game, &Push { pusher, lmove: None, amove, bounds, rotate: Some((start_l, end_l)), movetime }, &mut pushed)
}

/// `SV_Physics_Pusher` (`sv_phys.c:1124-1190`): move by local time, `Blocked` if something is in the way, then
/// `Think` when the local time reaches `nextthink` (pushers think exactly on time, not at the frame start).
fn physics_pusher<S, G>(e: &mut Engine<S>, game: &mut G, i: usize)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let ft = e.frametime as f32;
    let r = e.rec(i);
    let oldtime = r.ltime();
    let thinktime = r.nextthink();
    let movetime = if thinktime < oldtime + ft { (thinktime - oldtime).max(0.0) } else { ft };
    let mut blocker = None;
    if movetime != 0.0 {
        let r = e.rec(i);
        if !is_null(r.avelocity()) {
            if !is_null(r.velocity()) {
                blocker = push_rotate(e, game, i, movetime);
                if blocker.is_none() && e.in_use(i) {
                    let oldtime2 = e.rec(i).ltime();
                    e.rec_mut(i).set_ltime(oldtime);
                    blocker = push_move(e, game, i, movetime);
                    if e.in_use(i) && e.rec(i).ltime() < oldtime2 {
                        e.rec_mut(i).set_ltime(oldtime2);
                    }
                }
            } else {
                blocker = push_rotate(e, game, i, movetime);
            }
        } else {
            blocker = push_move(e, game, i, movetime);
        }
    }
    if !e.in_use(i) {
        return;
    }
    if let Some(b) = blocker.filter(|&b| e.in_use(b)) {
        e.event(game, "dll.Blocked", Some(i), |g, cx| {
            let (a, o) = (cx.e.id_of(i), cx.e.id_of(b));
            g.blocked(cx, a, o)
        });
        if !e.in_use(i) {
            return;
        }
    }
    let r = e.rec_mut(i);
    let mut a = r.angles();
    for x in a.iter_mut() {
        if *x < -3600.0 || *x > 3600.0 {
            *x %= 3600.0;
        }
    }
    r.set_angles(a);
    let r = e.rec(i);
    if thinktime > oldtime && (r.flags().contains(EntFlags::ALWAYSTHINK) || thinktime <= r.ltime()) {
        e.rec_mut(i).set_nextthink(0.0);
        e.globals_time = e.time;
        e.event(game, "dll.Think", Some(i), |g, cx| {
            let id = cx.e.id_of(i);
            g.think(cx, id)
        });
    }
}
