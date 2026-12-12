// SPDX-License-Identifier: GPL-3.0-or-later
//! Server world queries on the synthetic map of `csrs_bsp::testkit::Builder::minimal`: a floor at z = 0 (solid
//! below, in hull 0 and in the clip hulls) and an inline model `*1` whose hull 0 is water above its plane
//! z = 1 and solid below, and whose clip hulls are solid below z = 1. The cases are the edges the recorded
//! oracle exercises only by chance: surface boundaries, start in solid, zero-length moves, each hull, the
//! box hull's half-open faces, transformed brush models, water links, and the engine's fatal errors.

use csrs_bsp::testkit::{Builder, CS_HULLS};
use csrs_bsp::LoadOptions;
use csrs_world::consts::{contents, movetype, solid, DIST_EPSILON};
mod common;

use common::W;
use csrs_world::{Body, Error, Map, ModelRef, SvWorld, Trace};

fn world() -> W {
    let mut b = Builder::minimal();
    // Wind the floor clockwise seen from its front (above), as compilers do: the face bevels that
    // `TraceTexture` tests then face outward. The testkit's winding is the reverse.
    b.surfedges[..4].copy_from_slice(&[-4, -3, -2, -1]);
    let bsp = csrs_bsp::load(&b.bytes(), &LoadOptions { world: true, hulls: CS_HULLS, entities: None }).unwrap();
    let mut w = W::new(SvWorld::new(Map::new(bsp)));
    w.set_body(0, Some(Body { solid: solid::BSP, movetype: movetype::PUSH, model: Some(ModelRef::Brush(0)), ..Body::default() }));
    w
}

/// A line that also hits monsters and boxes (`no_monsters` 0).
fn line(w: &W, a: [f32; 3], b: [f32; 3]) -> Trace {
    w.trace_line(a, b, 0, None, 0).unwrap()
}

/// A brush entity with model `*1` at `origin`, turned by `angles`, linked with a generous box.
fn brush(w: &mut W, ent: u32, origin: [f32; 3], angles: [f32; 3], solid_kind: i32, skin: i32) {
    let b = Body {
        origin,
        angles,
        mins: [-200.0; 3],
        maxs: [200.0; 3],
        absmin: [origin[0] - 200.0, origin[1] - 200.0, origin[2] - 200.0],
        absmax: [origin[0] + 200.0, origin[1] + 200.0, origin[2] + 200.0],
        size: [400.0; 3],
        solid: solid_kind,
        movetype: if solid_kind == solid::BSP { movetype::PUSH } else { movetype::NONE },
        skin,
        model: Some(ModelRef::Brush(1)),
        ..Body::default()
    };
    w.set_body(ent, Some(b));
    w.link(ent);
}

#[test]
fn point_contents_on_and_off_the_floor_plane() {
    let w = world();
    assert_eq!(w.point_contents([10.0, 10.0, 1.0]).unwrap().0, contents::EMPTY);
    assert_eq!(w.point_contents([10.0, 10.0, -1.0]).unwrap().0, contents::SOLID);
    // On the plane: the distance is 0, not negative, so the front (empty) side.
    assert_eq!(w.point_contents([10.0, 10.0, 0.0]).unwrap().0, contents::EMPTY);
    assert_eq!(w.point_contents([10.0, 10.0, -1e-6]).unwrap().0, contents::SOLID);
}

#[test]
fn line_onto_the_floor_stops_one_epsilon_short() {
    let w = world();
    let t = line(&w, [10.0, 10.0, 10.0], [10.0, 10.0, -10.0]);
    assert!(!t.allsolid && !t.startsolid && t.inopen);
    assert_eq!(t.fraction, (10.0 - DIST_EPSILON) / 20.0);
    assert_eq!(t.endpos[2], 10.0 + t.fraction * -20.0);
    // The plane's distance is recomputed through the end point (`sv_world.c`, SV_ClipMoveToEntity): the
    // end's distance, not the plane's own 0.
    assert_eq!((t.plane.normal, t.plane.dist), ([0.0, 0.0, 1.0], t.endpos[2]));
    assert_eq!(t.plane.dist, DIST_EPSILON);
    assert_eq!(t.ent, Some(0));
}

#[test]
fn starting_on_the_plane_moving_in_is_fraction_zero_not_startsolid() {
    // Legacy behaviour kept as is: the start lies on the front side, the clamped split is 0.
    let w = world();
    let t = line(&w, [10.0, 10.0, 0.0], [10.0, 10.0, -10.0]);
    assert!(!t.allsolid && !t.startsolid);
    assert_eq!(t.fraction, 0.0);
    assert_eq!(t.endpos, [10.0, 10.0, 0.0]);
}

#[test]
fn starting_inside_solid() {
    let w = world();
    // Stays in: all solid; the fraction stays 1 and the end is the requested end.
    let t = line(&w, [10.0, 10.0, -5.0], [10.0, 10.0, -10.0]);
    assert!(t.allsolid && t.startsolid);
    assert_eq!((t.fraction, t.endpos), (1.0, [10.0, 10.0, -10.0]));
    // Comes out: start solid only, and the move is not stopped.
    let t = line(&w, [10.0, 10.0, -5.0], [10.0, 10.0, 10.0]);
    assert!(!t.allsolid && t.startsolid);
    assert_eq!(t.fraction, 1.0);
}

#[test]
fn zero_length_moves() {
    let w = world();
    let t = line(&w, [10.0, 10.0, 5.0], [10.0, 10.0, 5.0]);
    assert!(!t.allsolid && !t.startsolid && t.inopen);
    assert_eq!((t.fraction, t.endpos), (1.0, [10.0, 10.0, 5.0]));
    let t = line(&w, [10.0, 10.0, -5.0], [10.0, 10.0, -5.0]);
    assert!(t.allsolid && t.startsolid);
}

#[test]
fn every_hull_and_out_of_range_hull_numbers() {
    let w = world();
    // The synthetic clip hulls are the bare plane z = 0, so the box sizes show only through the offset.
    for hull in [0, 1, 2] {
        let t = w.trace_hull([10.0, 10.0, 10.0], [10.0, 10.0, -10.0], 1, hull, None, 0).unwrap();
        assert_eq!(t.fraction, (10.0 - DIST_EPSILON) / 20.0, "hull {hull}");
    }
    // Hull 3 is Counter-Strike's ducked box, 50 units tall. SV_HullForBsp picks by size (x <= 36, z > 36):
    // the standing hull 1, offset by the difference of the boxes' mins (18 units up in the hull's frame).
    let t = w.trace_hull([10.0, 10.0, 10.0], [10.0, 10.0, -10.0], 1, 3, None, 0).unwrap();
    assert_eq!(t.fraction, 1.0);
    let t = w.trace_hull([10.0, 10.0, 10.0], [10.0, 10.0, -30.0], 1, 3, None, 0).unwrap();
    assert_eq!(t.fraction, (28.0 - DIST_EPSILON) / 40.0);
    // `pfnTraceHull` clamps a bad number to hull 0.
    let a = w.trace_hull([10.0, 10.0, 10.0], [10.0, 10.0, -10.0], 1, 7, None, 0).unwrap();
    let b = w.trace_hull([10.0, 10.0, 10.0], [10.0, 10.0, -10.0], 1, 0, None, 0).unwrap();
    assert_eq!(a, b);
}

#[test]
fn box_entity_faces_are_half_open() {
    let mut w = world();
    let b = Body {
        origin: [64.0, 64.0, 20.0],
        mins: [-8.0; 3],
        maxs: [8.0; 3],
        absmin: [55.0, 55.0, 11.0],
        absmax: [73.0, 73.0, 29.0],
        size: [16.0; 3],
        solid: solid::BBOX,
        movetype: movetype::NONE,
        ..Body::default()
    };
    w.set_body(1, Some(b));
    w.link(1);
    let t = line(&w, [64.0, 64.0, 40.0], [64.0, 64.0, 20.0]);
    assert_eq!(t.ent, Some(1));
    assert_eq!(t.fraction, (12.0 - DIST_EPSILON) / 20.0);
    assert_eq!(t.plane.normal, [0.0, 0.0, 1.0]);
    assert_eq!(t.plane.dist, t.endpos[2]);
    // A zero-length move exactly on the maxs face is outside; on the mins face, inside.
    let t = line(&w, [64.0, 64.0, 28.0], [64.0, 64.0, 28.0]);
    assert!(!t.startsolid);
    let t = line(&w, [64.0, 64.0, 12.0], [64.0, 64.0, 12.0]);
    assert!(t.startsolid && t.ent == Some(1));
    // NOMONSTERS (1) skips boxes, and the passed entity is skipped; a trace that hits nothing reports the
    // world (`pfnTraceLine`).
    assert_eq!(w.trace_line([64.0, 64.0, 40.0], [64.0, 64.0, 20.0], 1, None, 0).unwrap().ent, Some(0));
    assert_eq!(w.trace_line([64.0, 64.0, 40.0], [64.0, 64.0, 20.0], 0, Some(1), 0).unwrap().ent, Some(0));
}

#[test]
fn an_unturned_brush_entity_is_offset_by_its_origin() {
    let mut w = world();
    brush(&mut w, 1, [0.0, 0.0, 40.0], [0.0; 3], solid::BSP, 0);
    // Model *1 is solid below its plane z = 1, so below z = 41 here.
    let t = line(&w, [10.0, 10.0, 60.0], [10.0, 10.0, 30.0]);
    assert_eq!(t.ent, Some(1));
    assert_eq!(t.fraction, (19.0 - DIST_EPSILON) / 30.0);
    assert_eq!((t.plane.normal, t.plane.dist), ([0.0, 0.0, 1.0], t.endpos[2]));
}

#[test]
fn a_rolled_brush_model_turns_its_planes_into_the_world() {
    let mut w = world();
    // Roll 90: the model's z axis lies along the world's y axis, so its solid half-space is one side of a
    // plane y = const. Whichever side it is, exactly one of the two moves along y starts solid, and the other
    // hits a plane facing back along its move.
    brush(&mut w, 1, [64.0, 64.0, 64.0], [0.0, 0.0, 90.0], solid::BSP, 0);
    let up = line(&w, [64.0, -100.0, 64.0], [64.0, 200.0, 64.0]);
    let down = line(&w, [64.0, 200.0, 64.0], [64.0, -100.0, 64.0]);
    assert!(up.startsolid != down.startsolid);
    let (hit, dir) = if up.startsolid { (down, -1.0) } else { (up, 1.0) };
    assert_eq!(hit.ent, Some(1));
    assert!(hit.fraction > 0.0 && hit.fraction < 1.0);
    assert!((hit.plane.normal[1] + dir).abs() < 1e-6, "normal {:?} faces the move", hit.plane.normal);
    assert!((hit.plane.dist - (hit.plane.normal[1] * hit.endpos[1])).abs() < 0.05);
    // The same model yawed only keeps its plane horizontal.
    let mut w = world();
    brush(&mut w, 1, [0.0, 0.0, 40.0], [0.0, 90.0, 0.0], solid::BSP, 0);
    let t = line(&w, [10.0, 10.0, 60.0], [10.0, 10.0, 30.0]);
    assert_eq!(t.ent, Some(1));
    assert!((t.plane.normal[2] - 1.0).abs() < 1e-6 && (t.endpos[2] - (41.0 + DIST_EPSILON)).abs() < 1e-3);
}

#[test]
fn trace_model_forces_a_brush_model_to_clip_as_a_pusher() {
    let mut w = world();
    // A non-solid brush entity (as a func_illusionary): the world's traces ignore it, TraceModel does not.
    brush(&mut w, 1, [0.0, 0.0, 40.0], [0.0; 3], solid::NOT, contents::EMPTY);
    assert_eq!(line(&w, [10.0, 10.0, 60.0], [10.0, 10.0, 30.0]).ent, Some(0));
    let t = w.trace_model([10.0, 10.0, 60.0], [10.0, 10.0, 30.0], 0, 1, 0).unwrap().unwrap();
    assert_eq!(t.ent, Some(1));
    assert_eq!(t.fraction, (19.0 - DIST_EPSILON) / 30.0);
    // Hull 0 of *1 is water above its plane: the trace says it ended in water.
    assert!(t.inwater && !t.inopen);
    // Legacy: the engine counts a hull as empty when its first clip node is not below the lump's last
    // (`pm_trace.c:217`). Model *1's clip hulls start at node 1, the last of two, so they never collide.
    let t = w.trace_model([10.0, 10.0, 60.0], [10.0, 10.0, 30.0], 2, 1, 0).unwrap().unwrap();
    assert_eq!((t.fraction, t.ent, t.inopen), (1.0, None, true));
    assert_eq!(w.trace_model([0.0; 3], [1.0; 3], 0, 9, 0).unwrap(), None, "a free edict leaves the result alone");
}

#[test]
fn water_links_raise_point_contents_inside_the_entity_box_only() {
    let mut w = world();
    brush(&mut w, 1, [0.0, 0.0, 40.0], [0.0; 3], solid::NOT, contents::WATER);
    assert_eq!(w.point_contents([10.0, 10.0, 30.0]).unwrap().0, contents::WATER);
    // Above the plane its hull 0 is water too (leaf contents -3), so still not empty.
    assert_eq!(w.point_contents([10.0, 10.0, 50.0]).unwrap().0, contents::WATER);
    // Outside its absolute box: the world's own contents.
    assert_eq!(w.point_contents([10.0, 10.0, 300.0]).unwrap().0, contents::EMPTY);
    // A higher-ranked world content wins: solid outranks water.
    assert_eq!(w.point_contents([10.0, 10.0, -5.0]).unwrap().0, contents::SOLID);
}

#[test]
fn trace_texture_names_the_floor() {
    let w = world();
    let s = w.trace_texture(0, [10.0, 10.0, 5.0], [10.0, 10.0, -5.0]).unwrap().unwrap();
    // The loader keeps texture names lower case.
    assert_eq!(w.map.surface_texture(s), Some(&b"floor_a"[..]));
    // Off the face's square: no surface.
    assert_eq!(w.trace_texture(0, [300.0, 10.0, 5.0], [300.0, 10.0, -5.0]).unwrap(), None);
}

#[test]
fn the_engines_fatal_errors_are_errors_not_crashes() {
    let mut w = world();
    // SOLID_BSP without MOVETYPE_PUSH: Host_Error in the engine.
    w.set_body(1, Some(Body { solid: solid::BSP, movetype: movetype::NONE, model: Some(ModelRef::Brush(1)), absmin: [-1e4; 3], absmax: [1e4; 3], ..Body::default() }));
    w.link(1);
    assert!(matches!(w.trace_line([10.0, 10.0, 10.0], [10.0, 10.0, 5.0], 0, None, 0), Err(Error::Host(_))));
    // SOLID_BSP whose model is not a brush model.
    w.set_body(1, Some(Body { solid: solid::BSP, movetype: movetype::PUSH, model: Some(ModelRef::Other), absmin: [-1e4; 3], absmax: [1e4; 3], ..Body::default() }));
    w.link(1);
    assert!(matches!(w.trace_line([10.0, 10.0, 10.0], [10.0, 10.0, 5.0], 0, None, 0), Err(Error::Host(_))));
    // A brush model index past the map's models.
    w.set_body(1, Some(Body { solid: solid::BSP, movetype: movetype::PUSH, model: Some(ModelRef::Brush(99)), absmin: [-1e4; 3], absmax: [1e4; 3], ..Body::default() }));
    w.link(1);
    assert!(w.trace_line([10.0, 10.0, 10.0], [10.0, 10.0, 5.0], 0, None, 0).is_err());
}

#[test]
fn link_order_decides_ties() {
    // Two equal boxes, both holding the start. A move that leaves them: each entity's trace starts solid and
    // replaces the total, so the later one in the node's list is reported. A move that stays inside: the
    // first is all solid, which stops the walk (`SV_ClipToEntity`), so the earlier one is reported.
    let mut w = world();
    for e in [1, 2] {
        let b = Body {
            origin: [64.0, 64.0, 20.0],
            mins: [-8.0; 3],
            maxs: [8.0; 3],
            absmin: [55.0, 55.0, 11.0],
            absmax: [73.0, 73.0, 29.0],
            size: [16.0; 3],
            solid: solid::BBOX,
            ..Body::default()
        };
        w.set_body(e, Some(b));
        w.link(e);
    }
    let out = |w: &W| line(w, [64.0, 64.0, 20.0], [64.0, 64.0, 40.0]).ent;
    let stay = |w: &W| line(w, [64.0, 64.0, 20.0], [64.0, 64.0, 21.0]).ent;
    assert_eq!((out(&w), stay(&w)), (Some(2), Some(1)));
    // Relinking moves entity 1 to the tail.
    w.link(1);
    assert_eq!((out(&w), stay(&w)), (Some(1), Some(2)));
}
