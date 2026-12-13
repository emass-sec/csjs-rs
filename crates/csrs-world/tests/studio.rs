// SPDX-License-Identifier: GPL-3.0-or-later
//! Studio hitbox queries on the synthetic map (a floor at z = 0) with a synthetic model: two 8-unit hitboxes on
//! two bones the test's bone source places at (64, 64, 20) and (64, 64, 40), hitgroups 7 and 9. The recorded
//! oracle (`world_parity --session`) covers real models; these cases pin the engine's rules one by one: which
//! traces use hitboxes, the client blend and sphere test, the cache, the shield rule and the movement paths.

use std::cell::RefCell;
use std::rc::Rc;

use csrs_bsp::testkit::{Builder, CS_HULLS};
use csrs_bsp::LoadOptions;
use csrs_world::consts::{flags, movetype, pm_flags, solid, Features, DIST_EPSILON};
use csrs_world::pm::{PhysEnt, PlayerHulls, PmWorld};
use csrs_world::studio::{BoneMatrix, BoneRequest, Bones, Hitbox, Sequence, Studio, StudioModel, StudioRef, STUDIO_TRACE_HITBOX};
use csrs_world::{Body, Error, Map, ModelRef, SvWorld, Trace};

mod common;
use common::W;

type Log = Rc<RefCell<Vec<BoneRequest>>>;

/// Fixed bones, every request logged.
struct Fixed(Log);
impl Bones for Fixed {
    fn setup_bones(&self, q: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
        self.0.borrow_mut().push(*q);
        let at = |z: f32| [[1.0, 0.0, 0.0, 64.0], [0.0, 1.0, 0.0, 64.0], [0.0, 0.0, 1.0, z]];
        Ok(vec![at(20.0), at(40.0)])
    }
}

fn model(hitboxes: usize) -> StudioModel {
    let hb = |bone, group| Hitbox { bone, group, bbmin: [-4.0; 3], bbmax: [4.0; 3] };
    StudioModel {
        flags: 0,
        numbones: 2,
        body_variations: 1,
        hitboxes: [hb(0, 7), hb(1, 9)].into_iter().take(hitboxes).collect(),
        sequences: vec![Sequence { bbmin: [-16.0, -16.0, 0.0], bbmax: [16.0, 16.0, 72.0], blendstart: -90.0, blendend: 90.0 }],
    }
}

fn world(m: StudioModel) -> (W, Log) {
    let mut b = Builder::minimal();
    b.surfedges[..4].copy_from_slice(&[-4, -3, -2, -1]);
    let bsp = csrs_bsp::load(&b.bytes(), &LoadOptions { world: true, hulls: CS_HULLS, entities: None }).unwrap();
    let mut w = W::new(SvWorld::new(Map::new(bsp)));
    w.set_body(0, Some(Body { solid: solid::BSP, movetype: movetype::PUSH, model: Some(ModelRef::Brush(0)), ..Body::default() }));
    let log = Log::default();
    w.studio = Studio { models: vec![m], ..Studio::default() };
    w.set_bones(Fixed(log.clone()));
    (w, log)
}

/// A studio entity at (64, 64, 0) with a 32 x 32 x 72 box.
fn body(flags_: i32, model_flags: u32, gamestate: i32) -> Body {
    Body {
        origin: [64.0, 64.0, 0.0],
        mins: [-16.0, -16.0, 0.0],
        maxs: [16.0, 16.0, 72.0],
        absmin: [47.0, 47.0, -1.0],
        absmax: [81.0, 81.0, 73.0],
        size: [32.0, 32.0, 72.0],
        solid: solid::SLIDEBOX,
        flags: flags_,
        model: Some(ModelRef::Studio(StudioRef { id: 0, flags: model_flags })),
        gamestate,
        ..Body::default()
    }
}

fn place(w: &mut W, b: Body) {
    w.set_body(1, Some(b));
    w.link(1);
}

fn down(w: &W, x: f32, from: f32, to: f32) -> Trace {
    w.trace_line([x, 64.0, from], [x, 64.0, to], 0, None, 0).unwrap()
}

#[test]
fn a_line_meets_the_nearest_hitbox_and_reports_its_group() {
    let (mut w, log) = world(model(2));
    place(&mut w, body(0, 0, 0));
    // A line is a "complex" trace: hitboxes for a non-client. The top of hitbox 1 is z = 44.
    let t = down(&w, 64.0, 100.0, 0.0);
    assert_eq!((t.ent, t.hitgroup, t.fraction), (Some(1), 9, (56.0 - DIST_EPSILON) / 100.0));
    assert_eq!((t.plane.normal, t.plane.dist), ([0.0, 0.0, 1.0], t.endpos[2]));
    // Between the boxes: none hit, the floor is.
    let t = down(&w, 64.0, 34.0, 30.0);
    assert_eq!((t.ent, t.fraction), (Some(0), 1.0));
    // A hull trace with a size uses the entity's box, so no bones were asked for it.
    let n = log.borrow().len();
    let t = w.trace_hull([64.0, 64.0, 100.0], [64.0, 64.0, 80.0], 0, 3, None, 0).unwrap();
    assert_eq!((t.ent, t.hitgroup), (Some(1), 0));
    assert_eq!(log.borrow().len(), n);
}

#[test]
fn studio_trace_hitbox_widens_the_boxes_by_half_the_trace_size() {
    let (mut w, _) = world(model(2));
    place(&mut w, body(0, STUDIO_TRACE_HITBOX, 0));
    // BSP hull 3 (the duck hull, 32 x 32 x 50: half is 16, 16, 25): the +z plane of hitbox 1 is at 44 + 25 = 69,
    // and the trace is not offset (the box's centre is traced).
    let t = w.trace_hull([64.0, 64.0, 100.0], [64.0, 64.0, 50.0], 0, 3, None, 0).unwrap();
    assert_eq!((t.ent, t.hitgroup, t.fraction), (Some(1), 9, (31.0 - DIST_EPSILON) / 50.0));
}

#[test]
fn the_cache_answers_a_repeated_key_without_the_game() {
    let (mut w, log) = world(model(2));
    place(&mut w, body(0, 0, 0));
    let a = down(&w, 64.0, 100.0, 0.0);
    let b = down(&w, 64.0, 90.0, 0.0);
    assert_eq!((a.hitgroup, b.hitgroup, log.borrow().len()), (9, 9, 1));
    // The pitch reaches the game negated; the cache key keeps it as given.
    assert_eq!(log.borrow()[0].angles, [-0.0, 0.0, 0.0]);
    let mut moved = body(0, 0, 0);
    moved.angles = [5.0, 0.0, 0.0];
    place(&mut w, moved);
    down(&w, 64.0, 100.0, 0.0);
    assert_eq!((log.borrow().len(), log.borrow()[1].angles), (2, [-5.0, 0.0, 0.0]));
    // With the cache off, every trace asks again.
    w.studio.hulls.borrow_mut().cache_enabled = false;
    down(&w, 64.0, 100.0, 0.0);
    down(&w, 64.0, 100.0, 0.0);
    assert_eq!(log.borrow().len(), 4);
}

#[test]
fn clients_use_hitboxes_only_with_sv_clienttrace_and_the_engines_blend() {
    let (mut w, log) = world(model(2));
    let mut c = body(flags::CLIENT, 0, 0);
    c.angles = [10.0, 0.0, 0.0];
    c.controller = [1, 2, 3, 4];
    c.blending = [5, 6];
    place(&mut w, c);
    // sv_clienttrace 0: the client's box (top at z = 72).
    w.clienttrace = 0.0;
    let t = down(&w, 64.0, 100.0, 0.0);
    assert_eq!((t.hitgroup, t.fraction, log.borrow().len()), (0, (28.0 - DIST_EPSILON) / 100.0, 0));
    // sv_clienttrace 1: hitboxes widened by 0.5 on every axis; the bones are asked with the centred controllers
    // and the blend for pitch 10 (3 * 10 = 30 in [-90, 90]: 255 * 120 / 180 = 170), the pitch then zeroed.
    w.clienttrace = 1.0;
    let t = down(&w, 64.0, 100.0, 0.0);
    assert_eq!((t.hitgroup, t.fraction), (9, (55.5 - DIST_EPSILON) / 100.0));
    let q = log.borrow()[0];
    assert_eq!((q.controller, q.blending, q.angles, q.edict, q.ibone), ([0x7F; 4], [170, 0], [-0.0, 0.0, 0.0], Some(1), -1));
}

#[test]
fn a_client_that_is_not_a_slidebox_is_skipped_outside_its_sequence_sphere() {
    // The sphere test applies to clients that are not SOLID_SLIDEBOX (`sv_world.c:1138`). Its "squared radius" is
    // the sum of the larger |bound| per axis: 16 + 16 + 72 = 104, so a radius of about 10.2. A line 12 units from
    // the origin crosses the client's box (top at z = 72) but not the sphere: it reaches the floor.
    let (mut w, _) = world(model(2));
    w.clienttrace = 0.0;
    let mut c = body(flags::CLIENT, 0, 0);
    c.solid = solid::BBOX;
    place(&mut w, c.clone());
    let t = down(&w, 76.0, 100.0, -10.0);
    assert_eq!(t.ent, Some(0));
    // Through the sphere: the box.
    let t = down(&w, 70.0, 100.0, -10.0);
    assert_eq!((t.ent, t.fraction), (Some(1), (28.0 - DIST_EPSILON) / 110.0));
    // A slide box (a live player) is not sphere-tested: the same line hits its box.
    c.solid = solid::SLIDEBOX;
    place(&mut w, c);
    let t = down(&w, 76.0, 100.0, -10.0);
    assert_eq!(t.ent, Some(1));
}

#[test]
fn gamestate_one_drops_the_last_hitbox() {
    // ReGameDLL's "no shield" state: the engine skips hitbox 21 and counts one hitbox less. With two hitboxes,
    // one hull is left (hitbox 0): a plain trace, without a hitgroup.
    let (mut w, _) = world(model(2));
    place(&mut w, body(0, 0, 1));
    let t = down(&w, 64.0, 100.0, 0.0);
    assert_eq!((t.ent, t.hitgroup, t.fraction), (Some(1), 0, (76.0 - DIST_EPSILON) / 100.0));
}

#[test]
fn no_hitboxes_left_is_an_all_solid_trace() {
    // One hitbox and gamestate 1: no hull. The server's trace stays as initialised (all solid, fraction 1).
    let (mut w, _) = world(model(1));
    place(&mut w, body(0, 0, 1));
    let t = w.clip_move_to_entity(1, [64.0, 64.0, 100.0], [0.0; 3], [0.0; 3], [64.0, 64.0, 0.0], 0).unwrap();
    assert!(t.allsolid && !t.startsolid);
    assert_eq!((t.fraction, t.ent, t.hitgroup), (1.0, None, 7));
}

#[test]
fn hitbox_traces_need_a_bone_source() {
    let (mut w, _) = world(model(2));
    w.set_bones(csrs_world::studio::NoBones);
    place(&mut w, body(0, 0, 0));
    assert!(matches!(w.trace_line([64.0, 64.0, 100.0], [64.0, 64.0, 0.0], 0, None, 0), Err(Error::Unsupported(_))));
}

const HULLS: PlayerHulls = PlayerHulls { mins: CS_HULLS.mins, maxs: CS_HULLS.maxs };

fn physents(model_flags: u32) -> Vec<PhysEnt> {
    vec![
        PhysEnt { solid: solid::BSP, model: Some(ModelRef::Brush(0)), ..PhysEnt::default() },
        PhysEnt {
            origin: [64.0, 64.0, 0.0],
            mins: [-16.0, -16.0, 0.0],
            maxs: [16.0, 16.0, 72.0],
            solid: solid::SLIDEBOX,
            studio: Some(StudioRef { id: 0, flags: model_flags }),
            ..PhysEnt::default()
        },
    ]
}

#[test]
fn movement_uses_hitboxes_for_the_point_hull_or_when_the_model_asks() {
    let (w, log) = world(model(2));
    let ents = physents(0);
    let pm = |usehull| PmWorld { map: &w.map, hulls: &HULLS, ents: &ents, usehull, features: Features::default(), studio: Some(&w.studio), bones: w.ents.bones.as_ref() };
    let t = pm(2).player_trace([64.0, 64.0, 100.0], [64.0, 64.0, 0.0], pm_flags::NORMAL, -1).unwrap();
    assert_eq!((t.ent, t.hitgroup, t.fraction), (Some(1), 9, (56.0 - DIST_EPSILON) / 100.0));
    // Without an entity: no shield rule, and the request has no edict.
    assert_eq!(log.borrow()[0].edict, None);
    // PM_STUDIO_BOX: the box (top at 72); PM_STUDIO_IGNORE: the entity is skipped.
    let t = pm(2).player_trace([64.0, 64.0, 100.0], [64.0, 64.0, 0.0], pm_flags::STUDIO_BOX, -1).unwrap();
    assert_eq!((t.ent, t.hitgroup, t.fraction), (Some(1), 0, (28.0 - DIST_EPSILON) / 100.0));
    let t = pm(2).player_trace([64.0, 64.0, 100.0], [64.0, 64.0, 50.0], pm_flags::STUDIO_IGNORE, -1).unwrap();
    assert_eq!((t.ent, t.fraction), (None, 1.0));
    // Another hull and a model without STUDIO_TRACE_HITBOX: the box, without bones.
    let n = log.borrow().len();
    let t = pm(0).player_trace([64.0, 64.0, 200.0], [64.0, 64.0, 100.0], pm_flags::NORMAL, -1).unwrap();
    assert_eq!((t.ent, t.hitgroup), (Some(1), 0));
    assert_eq!(log.borrow().len(), n);
    // The position test: inside hitbox 1, between the boxes.
    assert_eq!(pm(2).test_player_position([64.0, 64.0, 40.0], [0.0; 3]).unwrap().0, 1);
    assert_eq!(pm(2).test_player_position([64.0, 64.0, 30.0], [0.0; 3]).unwrap().0, -1);
}

/// A physent with neither a brush nor a studio model (a `SOLID_BBOX` entity whose model lacks
/// `STUDIO_TRACE_HITBOX`) is a box to traces as well as to position tests (`pm_trace.c:396-401`, `:567-575`).
/// Task 4 part 2 had misread the trace as skipping it; S4 task 5c found that a player walking into such a box (the
/// synthetic game's crate, on de_dust2) went inside it and then stayed stuck, since the position test saw it.
#[test]
fn a_physent_without_any_model_is_a_box_to_traces_and_position_tests() {
    let (w, _) = world(model(2));
    let mut ents = physents(0);
    ents[1].studio = None;
    let pm = PmWorld { map: &w.map, hulls: &HULLS, ents: &ents, usehull: 2, features: Features::default(), studio: Some(&w.studio), bones: w.ents.bones.as_ref() };
    let t = pm.player_trace([64.0, 64.0, 100.0], [64.0, 64.0, 50.0], pm_flags::NORMAL, -1).unwrap();
    assert_eq!((t.ent, t.fraction), (Some(1), (28.0 - DIST_EPSILON) / 50.0));
    assert_eq!(pm.test_player_position([64.0, 64.0, 50.0], [0.0; 3]).unwrap().0, 1);
}

#[test]
fn malformed_studio_data_is_an_error() {
    // A bone source that returns fewer bones than the hitboxes use, and a client whose sequence is out of range
    // (the engine reads past the sequence table there).
    struct Short;
    impl Bones for Short {
        fn setup_bones(&self, _: &BoneRequest) -> Result<Vec<BoneMatrix>, Error> {
            Ok(vec![[[0.0; 4]; 3]])
        }
    }
    let (mut w, _) = world(model(2));
    w.set_bones(Short);
    place(&mut w, body(0, 0, 0));
    assert!(matches!(w.trace_line([64.0, 64.0, 100.0], [64.0, 64.0, 0.0], 0, None, 0), Err(Error::Malformed(_))));
    let (mut w, _) = world(model(2));
    w.clienttrace = 1.0;
    let mut c = body(flags::CLIENT, 0, 0);
    c.sequence = 5;
    place(&mut w, c);
    assert!(matches!(w.trace_line([64.0, 64.0, 100.0], [64.0, 64.0, 0.0], 0, None, 0), Err(Error::Malformed(_))));
}
