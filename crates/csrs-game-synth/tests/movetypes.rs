// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: the move types added to the engine (`FOLLOW`, `COMPOUND`, `STEP`, `PUSHSTEP`), each against the
//! rule its C function states (`sv_phys.c`, `sv_move.c`). FOLLOW's rule is also checked against the C engine by
//! `csrs-spy/examples/follow_oracle.rs` (5,270 logged relinks). The hook runs in `StartFrame`, before the physics,
//! so each frame's hook sees the previous frame's result.
//!
//! The falling tests use the standing player box (32 x 32 x 72), which traces in hull 1, on the testkit map with a
//! hull-1 clip plane added at z = 36 (`step_map`). The plain testkit gives every hull the floor plane z = 0, which
//! a compiler never does; on it a box sinks until its origin reaches the floor, as it would in C on such data.

mod common;

use common::{engine, map, FnGame};
use csrs_bsp::testkit::Builder;
use csrs_game::{Context, EntFlags, EntityId, MoveType, Record, Solid, Query};

/// The testkit floor with hull 1 expanded as a compiler would: the floor plane moved up by the standing hull's 36.
fn step_map() -> Vec<u8> {
    let mut b = Builder::minimal();
    b.entities = b"{ \"classname\" \"worldspawn\" }\n\n\n\n\n\n\n\n\0".to_vec();
    b.planes.push(([0.0, 0.0, 1.0], 36.0, 2));
    let plane = (b.planes.len() - 1) as i32;
    b.clipnodes.push((plane, [-1, -2]));
    b.models[0].headnode[1] = (b.clipnodes.len() - 1) as i32;
    // Not the last clip node: the engine treats a hull whose head is the last node as empty
    // (`firstclipnode >= lastclipnode`, `pm_trace.c:217-223`), so one more node follows, as in a compiled map.
    b.clipnodes.push((0, [-1, -2]));
    b.bytes()
}

const PLAYER: ([f32; 3], [f32; 3]) = ([-16.0, -16.0, -36.0], [16.0, 16.0, 36.0]);
const SMALL: ([f32; 3], [f32; 3]) = ([-4.0; 3], [4.0; 3]);

fn spawn_box<C: Context>(cx: &mut C, class: &str, org: [f32; 3], mt: MoveType, solid: Solid) -> EntityId {
    spawn_sized(cx, class, org, mt, solid, SMALL)
}

fn spawn_sized<C: Context>(cx: &mut C, class: &str, org: [f32; 3], mt: MoveType, solid: Solid, size: ([f32; 3], [f32; 3])) -> EntityId {
    let b = cx.create().unwrap();
    let cls = cx.alloc_string(class);
    let r = cx.ent_mut(b).unwrap();
    r.set_classname(cls);
    r.set_movetype(mt);
    r.set_solid(solid);
    cx.set_size(b, size.0, size.1);
    cx.set_origin(b, org);
    cx.link(b);
    b
}

#[test]
fn follow_takes_the_parent_origin_plus_v_angle_and_drops_to_none_when_the_parent_goes() {
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let mut step = 0;
    g.on_frame = Some(Box::new(move |cx, log| {
        step += 1;
        match step {
            1 => {
                let p = spawn_box(cx, "parent", [30.0, 30.0, 20.0], MoveType::NONE, Solid::BBOX);
                cx.ent_mut(p).unwrap().set_angles([0.0, 90.0, 0.0]);
                let c = spawn_box(cx, "child", [0.0; 3], MoveType::FOLLOW, Solid::NOT);
                let r = cx.ent_mut(c).unwrap();
                r.set_aiment(Some(p));
                r.set_v_angle([1.0, 2.0, 3.0]);
            }
            2 => {
                let c = cx.find_by_classname(None, "child").unwrap();
                let r = cx.ent(c).unwrap();
                log.push(format!("child {:?} {:?}", r.origin(), r.angles()));
                let p = cx.find_by_classname(None, "parent").unwrap();
                cx.remove(p).unwrap();
            }
            3 => {
                let c = cx.find_by_classname(None, "child").unwrap();
                log.push(format!("after parent removed: {:?}", cx.ent(c).unwrap().movetype()));
            }
            _ => {}
        }
    }));
    for _ in 0..3 {
        e.frame(&mut g);
    }
    assert!(g.log.contains(&"child [31.0, 32.0, 23.0] [0.0, 90.0, 0.0]".to_string()), "{:?}", g.log);
    assert!(g.log.contains(&format!("after parent removed: {:?}", MoveType::NONE)), "{:?}", g.log);
}

#[test]
fn compound_carries_the_child_with_its_parent_and_starts_on_the_second_frame() {
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let mut step = 0;
    g.on_frame = Some(Box::new(move |cx, log| {
        step += 1;
        match step {
            1 => {
                let p = spawn_box(cx, "parent", [40.0, 40.0, 40.0], MoveType::PUSH, Solid::NOT);
                let c = spawn_box(cx, "child", [56.0, 40.0, 40.0], MoveType::COMPOUND, Solid::BBOX);
                cx.ent_mut(c).unwrap().set_aiment(Some(p));
            }
            2 => {
                // The first frame only remembered the parent (C: `ltime` 0 means "not initialized").
                let c = cx.find_by_classname(None, "child").unwrap();
                let r = cx.ent(c).unwrap();
                log.push(format!("init {:?} {:?} solid {:?}", r.origin(), r.oldorigin(), r.solid()));
                let p = cx.find_by_classname(None, "parent").unwrap();
                cx.ent_mut(p).unwrap().set_origin([50.0, 40.0, 40.0]);
            }
            3 => {
                let c = cx.find_by_classname(None, "child").unwrap();
                log.push(format!("moved {:?}", cx.ent(c).unwrap().origin()));
                let p = cx.find_by_classname(None, "parent").unwrap();
                cx.ent_mut(p).unwrap().set_angles([0.0, 90.0, 0.0]);
            }
            4 => {
                let c = cx.find_by_classname(None, "child").unwrap();
                let r = cx.ent(c).unwrap();
                let (o, a) = (r.origin(), r.angles());
                log.push(format!("turned {:.3} {:.3} {:.3} yaw {:.3}", o[0], o[1], o[2], a[1]));
            }
            _ => {}
        }
    }));
    for _ in 0..4 {
        e.frame(&mut g);
    }
    assert!(g.log.iter().any(|l| l == &format!("init [56.0, 40.0, 40.0] [40.0, 40.0, 40.0] solid {:?}", Solid::NOT)), "{:?}", g.log);
    assert!(g.log.iter().any(|l| l == "moved [66.0, 40.0, 40.0]"), "{:?}", g.log);
    // A quarter turn about the parent at (50, 40, 40): the child 16 units along +x ends 16 units along +y.
    assert!(g.log.iter().any(|l| l == "turned 50.000 56.000 40.000 yaw 90.000"), "{:?}", g.log);
}

#[test]
fn step_falls_lands_and_slides_with_friction() {
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &step_map()).unwrap();
    let mut step = 0;
    let mut pushed = false;
    g.on_frame = Some(Box::new(move |cx, log| {
        step += 1;
        if step == 1 {
            let b = spawn_sized(cx, "monster", [50.0, 50.0, 50.0], MoveType::STEP, Solid::BBOX, PLAYER);
            let r = cx.ent_mut(b).unwrap();
            r.set_health(10.0);
            r.set_friction(1.0);
            return;
        }
        let b = cx.find_by_classname(None, "monster").unwrap();
        let r = cx.ent(b).unwrap();
        let (o, v, ground) = (r.origin(), r.velocity(), r.flags().contains(EntFlags::ONGROUND));
        if step == 2 {
            log.push(format!("fall z {} vz {} ground {ground}", o[2], v[2]));
        }
        if ground && !log.iter().any(|l| l.starts_with("grounded")) {
            log.push(format!("grounded z {} vz {}", o[2], v[2]));
        }
        if pushed {
            log.push(format!("slid vx {} x {} friction {}", v[0], o[0], r.friction()));
            pushed = false;
        } else if ground && v == [0.0; 3] && !log.iter().any(|l| l.starts_with("rest")) {
            log.push(format!("rest z {}", o[2]));
            cx.ent_mut(b).unwrap().set_velocity([100.0, 0.0, 0.0]);
            pushed = true;
        }
    }));
    for _ in 0..80 {
        e.frame(&mut g);
    }
    // One frame of free fall: gravity 800 for 0.01 s, then the move.
    assert!(g.log.iter().any(|l| l == "fall z 49.92 vz -8 ground false"), "{:?}", g.log);
    // `SV_Physics_Step`'s corner probes (`sv_phys.c:1640-1660`) look 1 unit below the box: an entity still falling
    // within 1 unit of the floor is grounded before it touches it, with its velocity kept.
    let grounded = g.log.iter().find(|l| l.starts_with("grounded")).expect("grounded");
    let z: f32 = grounded.split(' ').nth(2).unwrap().parse().unwrap();
    assert!((36.0..37.0).contains(&z), "{grounded}");
    let rest = g.log.iter().find(|l| l.starts_with("rest")).expect("rest");
    // A trace stops `DIST_EPSILON` (1/32) short of the plane it hits.
    assert_eq!(rest, "rest z 36.03125", "{:?}", g.log);
    // On the ground with health: 100 - 0.01 * max(100, stopspeed 100) * sv_friction 4 * friction 1 = 96, then the
    // move covers 0.96. The entity's friction is reset to 1 ("g-cont. ???" in the C).
    let slid = g.log.iter().find(|l| l.starts_with("slid")).expect("slid");
    assert_eq!(slid, "slid vx 96 x 50.96 friction 1", "{:?}", g.log);
}

#[test]
fn pushstep_uses_the_step_physics_and_is_a_floor_for_others() {
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &step_map()).unwrap();
    let mut step = 0;
    g.on_frame = Some(Box::new(move |cx, log| {
        step += 1;
        if step == 1 {
            spawn_sized(cx, "crate", [50.0, 50.0, 36.0], MoveType::PUSHSTEP, Solid::BBOX, PLAYER);
            spawn_sized(cx, "monster", [50.0, 50.0, 140.0], MoveType::STEP, Solid::BBOX, PLAYER);
            return;
        }
        let m = cx.find_by_classname(None, "monster").unwrap();
        let k = cx.find_by_classname(None, "crate");
        let r = cx.ent(m).unwrap();
        if r.flags().contains(EntFlags::ONGROUND) && r.velocity() == [0.0; 3] && !log.iter().any(|l| l.starts_with("on")) {
            let crate_z = cx.ent(k.unwrap()).unwrap().origin()[2];
            log.push(format!("on crate {} z {} crate z {crate_z}", r.groundentity() == k, r.origin()[2]));
        }
    }));
    for _ in 0..80 {
        e.frame(&mut g);
    }
    // `SV_FlyMove` grounds a mover on a `PUSHSTEP` entity it lands on (`sv_phys.c:633-640`); the crate itself rests
    // on the floor through the same step physics.
    let on = g.log.iter().find(|l| l.starts_with("on")).expect("landed");
    // The crate started on the plane and stays there; the monster stops 1/32 above the crate's top (36 + 36 + 36).
    assert_eq!(on, "on crate true z 108.03125 crate z 36", "{:?}", g.log);
}

#[test]
fn the_find_services_never_answer_the_world() {
    // S4 task 9: both C loops start after slot 0 when given no start edict (`sv_game.c:1475-1492`, `:1553-1560`).
    // A sphere around a point near the origin (inside its radius of the world's box) and a search for the class
    // `worldspawn` must go past the world to the first other match, or find nothing.
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let mut found = None;
    g.on_frame = Some(Box::new(move |cx, log| {
        if found.is_some() {
            return;
        }
        let near = spawn_box(cx, "near", [40.0, 0.0, 0.0], MoveType::NONE, Solid::BBOX);
        found = Some(near);
        let world = cx.find_by_string(None, csrs_game::StrField::Classname, b"worldspawn");
        let sphere = cx.find_in_sphere(None, [10.0, 10.0, 10.0], 500.0);
        log.push(format!("worldspawn {world:?} sphere {sphere:?} near {near:?}"));
        assert_eq!(world, None, "the world found by class");
        assert_eq!(sphere, Some(near), "the sphere must skip the world and find the box");
    }));
    e.frame(&mut g);
    assert!(g.log.iter().any(|l| l.starts_with("worldspawn None")), "{:?}", g.log);
}
