// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit tests on synthetic files (`testkit`). Real maps are checked against the engine's own dump by
//! `csrs-spy`'s `bsp_parity` example.

use crate::testkit::{self, name16, Builder, DFace, CS_HULLS};
use crate::*;

fn opts() -> LoadOptions<'static> {
    LoadOptions { world: true, hulls: CS_HULLS, entities: None }
}

fn load_b(b: &Builder) -> Result<Bsp, Error> {
    load(&b.bytes(), &opts())
}

#[test]
fn the_minimal_world_loads_with_the_engine_derivations() {
    let m = load_b(&Builder::minimal()).unwrap();
    m.check_ids().unwrap();
    // Planes: sign bits from negative components, the type cut to a byte.
    assert_eq!((m.planes[2].signbits, m.planes[2].kind), (0b001, 3));
    // Submodel bounds widened by a unit; origin from the func_door.
    assert_eq!(m.submodels[0].mins, [-1.0, -1.0, -17.0]);
    assert_eq!(m.submodels[1].origin, [8.0, 16.0, -4.0]);
    assert_eq!(m.vertex_bounds, Some(([-1.0, -1.0, -1.0], [129.0, 129.0, 2.0])));
    // Textures lowercased; texinfo flags; surfaces.
    assert_eq!(m.textures[0].name(), b"floor_a");
    let floor = &m.surfaces[0];
    assert_eq!((floor.texturemins, floor.extents), ([0, -128], [128, 128]));
    assert_eq!(floor.light_offset, Some(0));
    assert_eq!((floor.mins, floor.maxs, floor.origin), ([0.0; 3], [128.0, 128.0, 0.0], [64.0, 64.0, 0.0]));
    let water = &m.surfaces[1];
    assert_eq!(water.flags, surf::DRAWTURB | surf::DRAWTILED | surf::UNDERWATER);
    assert_eq!(water.light_offset, None);
    assert_eq!(water.bevel.as_ref().unwrap().contents, contents::WATER);
    // Lighting: three bytes per sample (version 30 default), coloured.
    assert_eq!(m.lightmap_samples, 3);
    assert_eq!(m.models[0].flags, model_flags::COLORED_LIGHTING | model_flags::WORLD);
    assert_eq!(m.models[1].flags, model_flags::COLORED_LIGHTING | model_flags::HAS_ORIGIN | model_flags::LIQUID);
    // Leafs: clusters for the world's first visleafs, vis offsets, parents only under node 0.
    let clusters: Vec<i32> = m.leafs.iter().map(|l| l.cluster).collect();
    assert_eq!(clusters, [-1, 0, -1, -1]);
    assert_eq!((m.leafs[0].vis, m.leafs[1].vis), (None, Some(0)));
    assert_eq!((m.leafs[1].parent, m.leafs[3].parent, m.nodes[1].parent), (Some(NodeId(0)), None, None));
    assert_eq!(m.nodes[0].children, [Child::Leaf(LeafId(1)), Child::Leaf(LeafId(0))]);
    // Hull 0 from the nodes: leaf children become contents.
    assert_eq!(m.hull0[0], ClipNode { planenum: 0, children: [-1, -2] });
    // Hulls: hull 0 counts the reachable nodes from the head node; hulls 1-3 share the clip nodes with the
    // player hull sizes in the engine's order.
    let w = &m.models[0];
    assert_eq!((w.hulls[0].firstclipnode, w.hulls[0].lastclipnode, w.hulls[0].clipnodes), (0, 1, ClipSource::Hull0));
    assert_eq!((w.hulls[1].clipnodes, w.hulls[1].planes, w.hulls[1].lastclipnode), (ClipSource::ClipNodes, true, 1));
    assert_eq!(w.hulls[1].clip_mins, [-16.0, -16.0, -36.0]);
    assert_eq!(w.hulls[2].clip_maxs, [32.0; 3]);
    assert_eq!(w.hulls[3].clip_maxs, [16.0, 16.0, 32.0]);
    assert_eq!((m.models[1].hulls[0].firstclipnode, m.models[1].hulls[0].lastclipnode), (1, 2));
    assert_eq!(w.radius, math::radius_from_bounds([-1.0, -1.0, -17.0], [129.0, 129.0, 17.0]));
    assert_eq!(m.entity_text().last(), Some(&b'\n'));
}

#[test]
fn bevels_follow_the_face_edges() {
    let m = load_b(&Builder::minimal()).unwrap();
    let b = m.surfaces[0].bevel.as_ref().unwrap();
    assert_eq!(b.edges.len(), 4);
    // Edge (0,0,0)->(128,0,0) with the normal up: cross gives +y, distance 0.
    assert_eq!((b.edges[0].normal, b.edges[0].dist, b.edges[0].kind), ([0.0, 1.0, 0.0], 0.0, 1));
    assert_eq!((b.edges[1].normal, b.edges[1].dist), ([-1.0, 0.0, 0.0], -128.0));
    assert_eq!(b.origin, [64.0, 64.0, 0.0]);
    assert_eq!(b.radius, 64.0 * 64.0 * 2.0);
    assert_eq!(b.contents, contents::SOLID);
    // A back-facing face negates the normal first.
    let mut bb = Builder::minimal();
    bb.faces[0].side = 1;
    let m = load_b(&bb).unwrap();
    let e = m.surfaces[0].bevel.as_ref().unwrap().edges[0];
    assert_eq!(e.normal, [0.0, -1.0, 0.0]);
}

#[test]
fn surface_flags_come_from_texture_names_and_flags() {
    let cases: [(&str, i16, u32); 9] = [
        ("sky", 0, surf::DRAWSKY),
        ("!lava", 0, surf::DRAWTURB),
        ("*default", 0, 0),
        ("water1", 0, surf::DRAWTURB),
        ("LASERBEAM", 0, surf::DRAWTURB),
        ("scrollwall", 0, surf::CONVEYOR),
        ("{scrollfence", 0, surf::CONVEYOR | surf::TRANSPARENT),
        ("{fence", 0, surf::TRANSPARENT),
        ("plain", 1 | 64, surf::DRAWTILED | surf::CONVEYOR),
    ];
    for (name, flags, want) in cases {
        let mut b = Builder::minimal();
        b.textures[0] = Some((name16(name), 16, 16));
        b.texinfo[0].flags = flags;
        let m = load_b(&b).unwrap();
        assert_eq!(m.surfaces[0].flags, want, "{name}");
    }
    // Bevel contents by name, without case.
    for (name, c) in [("SKYbox", contents::SKY), ("*lava1", contents::LAVA), ("!slime", contents::SLIME), ("*x", contents::WATER), ("Water", contents::WATER)] {
        let mut b = Builder::minimal();
        b.textures[0] = Some((name16(name), 16, 16));
        assert_eq!(load_b(&b).unwrap().surfaces[0].bevel.as_ref().unwrap().contents, c, "{name}");
    }
}

#[test]
fn textures_get_defaults_names_and_animation_chains() {
    let mut b = Builder::minimal();
    b.textures = vec![
        Some((name16("+0Lava"), 16, 16)),
        None,
        Some((name16(""), 8, 8)),
        Some((name16("+1lava"), 16, 16)),
        Some((name16("+alava"), 16, 16)),
        Some((name16("ABCDEFGHIJKLMNOPQ"), 1, 1)),
    ];
    let m = load_b(&b).unwrap();
    let names: Vec<&[u8]> = m.textures.iter().map(|t| t.name()).collect();
    assert_eq!(names, [b"+0lava".as_slice(), b"*default", b"miptex_2", b"+1lava", b"+alava", b"abcdefghijklmno"]);
    assert_eq!((m.textures[1].width, m.textures[1].height), (0, 0));
    let t0 = &m.textures[0];
    assert_eq!((t0.anim_total, t0.anim_min, t0.anim_max, t0.anim_next, t0.alternate_anims), (4, 0, 2, Some(TextureId(3)), Some(TextureId(4))));
    let t3 = &m.textures[3];
    assert_eq!((t3.anim_min, t3.anim_max, t3.anim_next), (2, 4, Some(TextureId(0))));
    let t4 = &m.textures[4];
    assert_eq!((t4.anim_total, t4.anim_next, t4.alternate_anims), (2, Some(TextureId(4)), Some(TextureId(0))));
    // A missing frame: the base's total is reset after the frames before the gap are linked.
    let mut b = Builder::minimal();
    b.textures = vec![Some((name16("+0x"), 1, 1)), Some((name16("+2x"), 1, 1))];
    let m = load_b(&b).unwrap();
    assert_eq!((m.textures[0].anim_total, m.textures[0].anim_next), (0, None));
    assert!(m.warnings.iter().any(|w| w.contains("missing frame 1")));
    // texinfo with a texture out of range points at texture 0.
    let mut b = Builder::minimal();
    b.texinfo[0].miptex = 99;
    assert_eq!(load_b(&b).unwrap().texinfo[0].texture, TextureId(0));
}

#[test]
fn clip_node_children_follow_the_aguirre_fix_then_16_bits() {
    let mut b = Builder::minimal();
    // 3 clip nodes: 65535 -> -1; 40000 -> -25536; 5 (>= 3) -> 5 - 65536, which 16 bits bring back to 5.
    b.clipnodes = vec![(0, [-1, 40000u16 as i16]), (0, [5, 2]), (0, [-2, -2])];
    let m = load_b(&b).unwrap();
    assert_eq!(m.clipnodes[0].children, [-1, -25536]);
    assert_eq!(m.clipnodes[1].children, [5, 2]);
}

#[test]
fn hulls_with_a_head_node_out_of_range_keep_the_previous_array() {
    let mut b = Builder::minimal();
    b.models[1].headnode = [1, 7, 1, 1];
    let m = load_b(&b).unwrap();
    let h = m.models[1].hulls[1];
    assert_eq!((h.planes, h.firstclipnode, h.lastclipnode, h.clipnodes), (false, 0, 0, ClipSource::ClipNodes));
    // Without the world's hull 1, every later hull has no array.
    let mut b = Builder::minimal();
    b.models[0].headnode = [0, 9, 0, 0];
    let m = load_b(&b).unwrap();
    assert_eq!(m.models[0].hulls[1].clipnodes, ClipSource::None);
    assert_eq!((m.models[0].hulls[2].clipnodes, m.models[0].hulls[2].planes), (ClipSource::None, true));
    assert_eq!(m.models[1].hulls[3].clipnodes, ClipSource::None);
    // A null player hull leaves the engine hull as it was (here: as the world's).
    let mut o = opts();
    o.hulls.mins[3] = [0.0; 3];
    o.hulls.maxs[3] = [0.0; 3];
    let m = load(&Builder::minimal().bytes(), &o).unwrap();
    assert_eq!((m.models[0].hulls[2].planes, m.models[0].hulls[2].clip_maxs), (false, [0.0; 3]));
}

#[test]
fn model_origins_flags_and_the_last_entity_quirk() {
    let mut b = Builder::minimal();
    // Nobody names *1: the origin is the last entity's.
    b.entities = b"{ \"classname\" \"worldspawn\" } { \"classname\" \"light\" \"origin\" \"1 2 3\" } { \"classname\" \"x\" \"origin\" \"-5 0 0\" }".to_vec();
    let m = load_b(&b).unwrap();
    assert_eq!(m.submodels[1].origin, [-5.0, 0.0, 0.0]);
    assert!(m.models[1].flags & model_flags::HAS_ORIGIN != 0);
    // An entity patch replaces the lump for a world.
    let patch = b"{ \"classname\" \"worldspawn\" } { \"model\" \"*1\" }";
    let m = load(&Builder::minimal().bytes(), &LoadOptions { entities: Some(patch), ..opts() }).unwrap();
    assert_eq!((m.entities.as_slice(), m.submodels[1].origin), (patch.as_slice(), [0.0; 3]));
    assert_eq!(m.models[1].flags & model_flags::HAS_ORIGIN, 0);
    // A transparent or conveyor face sets the model's flags; the world never gets them.
    let mut b = Builder::minimal();
    b.textures[1] = Some((name16("{scroll"), 16, 16));
    b.textures[0] = Some((name16("{a"), 16, 16));
    let m = load_b(&b).unwrap();
    assert_eq!(m.models[1].flags & (model_flags::CONVEYOR | model_flags::TRANSPARENT), model_flags::CONVEYOR | model_flags::TRANSPARENT);
    assert_eq!(m.models[0].flags & model_flags::TRANSPARENT, 0);
}

#[test]
fn mark_surfaces_leafs_and_visibility_follow_the_engine() {
    let mut b = Builder::minimal();
    b.marksurfaces = vec![0xffff, 1];
    let m = load_b(&b).unwrap();
    assert_eq!(m.marksurfaces[0], SurfaceId(0));
    assert!(m.warnings.iter().any(|w| w.contains("fixing up")));
    let mut b = Builder::minimal();
    b.marksurfaces = vec![2, 1];
    assert!(matches!(load_b(&b), Err(Error::Host(_))));
    // Leaf 0 must be solid in a world, not in another brush model.
    let mut b = Builder::minimal();
    b.leafs[0].contents = -1;
    assert!(matches!(load_b(&b), Err(Error::Host(_))));
    assert!(load(&b.bytes(), &LoadOptions { world: false, ..opts() }).is_ok());
    // Without visibility data, offset 0 is the null pointer; -1 always is; other offsets are kept unchecked.
    let mut b = Builder::minimal();
    b.visibility.clear();
    b.leafs[2].visofs = 77;
    let m = load_b(&b).unwrap();
    assert_eq!((m.leafs[1].vis, m.leafs[2].vis), (None, Some(77)));
    // Not a world: no clusters, no vertex bounds, no MODEL_WORLD.
    let m = load(&Builder::minimal().bytes(), &LoadOptions { world: false, ..opts() }).unwrap();
    assert!(m.leafs.iter().all(|l| l.cluster == -1));
    assert_eq!((m.vertex_bounds, m.models[0].flags & model_flags::WORLD), (None, 0));
}

#[test]
fn the_light_sample_count_is_detected_from_two_offsets() {
    // Two lit floor faces, 81 samples x 1 style apart: 1 byte per sample (monochrome).
    let mut b = Builder::minimal();
    b.faces.push(DFace { lightofs: 81, ..b.faces[0].clone() });
    b.models[0].numfaces = 1;
    let m = load_b(&b).unwrap();
    assert_eq!(m.lightmap_samples, 1);
    assert_eq!(m.surfaces[2].light_offset, Some(81 * 3));
    assert_eq!(m.models[0].flags & model_flags::COLORED_LIGHTING, 0);
    // 243 apart: 3 bytes.
    b.faces[2].lightofs = 243;
    let m = load_b(&b).unwrap();
    assert_eq!((m.lightmap_samples, m.surfaces[2].light_offset), (3, Some(243)));
    // No light lump: no offsets and no colour.
    let mut b = Builder::minimal();
    b.lighting.clear();
    let m = load_b(&b).unwrap();
    assert_eq!((m.surfaces[0].light_offset, m.models[0].flags & model_flags::COLORED_LIGHTING), (None, 0));
}

#[test]
fn blue_shift_files_swap_the_first_two_lumps() {
    let mut b = Builder::minimal();
    let normal = load_b(&b).unwrap();
    b.blue_shift = true;
    let swapped = load_b(&b).unwrap();
    assert!(swapped.blue_shift);
    assert_eq!(Bsp { blue_shift: false, ..swapped }, normal);
}

#[test]
fn the_lump_checks_refuse_as_the_engine_does() {
    let base = Builder::minimal().bytes();
    let dir = |l: usize| (i32::from_le_bytes(base[4 + l * 8..8 + l * 8].try_into().unwrap()), i32::from_le_bytes(base[8 + l * 8..12 + l * 8].try_into().unwrap()));
    // Size not a multiple of the record.
    let mut f = base.clone();
    let (o, l) = dir(Lump::Planes as usize);
    testkit::set_directory(&mut f, 1, o, l - 1);
    assert!(matches!(load(&f, &opts()), Err(Error::Lumps(_))));
    // An entity lump under 32 bytes is an error; an absent one (offset 0) is not checked at all.
    let mut b = Builder::minimal();
    b.entities = b"{ }".to_vec();
    assert!(matches!(load_b(&b), Err(Error::Lumps(_))));
    let mut f = base.clone();
    testkit::set_directory(&mut f, 0, 0, 0);
    let m = load(&f, &opts()).unwrap();
    // A zero offset still reads the header as entities for the Blue Shift test, but the lump is absent.
    assert!(m.entities.is_empty());
    // A missing leaf lump (length 0) is an error for a record lump with a minimum.
    let mut f = base.clone();
    let (o, _) = dir(Lump::Leafs as usize);
    testkit::set_directory(&mut f, Lump::Leafs as usize, o, 0);
    assert!(matches!(load(&f, &opts()), Err(Error::Lumps(_))));
    // A lump past the end of the file.
    let mut f = base.clone();
    testkit::set_directory(&mut f, Lump::Edges as usize, base.len() as i32, 8);
    assert!(matches!(load(&f, &opts()), Err(Error::OutOfRange(_))));
    // Versions.
    let mut f = base.clone();
    f[0] = 29;
    assert!(matches!(load(&f, &opts()), Err(Error::Unsupported(_))));
    f[0] = 31;
    assert_eq!(load(&f, &opts()), Err(Error::Version(31)));
    assert_eq!(load(&base[..10], &opts()), Err(Error::Truncated));
}

#[test]
fn indices_the_engine_trusts_are_refused_when_out_of_range() {
    let bad: [fn(&mut Builder); 7] = [
        |b| b.nodes[0].children[0] = -9,
        |b| b.nodes[0].children[0] = 5,
        |b| b.nodes[0].plane = 3,
        |b| b.faces[0].texinfo = 2,
        |b| b.faces[0].plane = 3,
        |b| b.edges[1][0] = 99,
        |b| b.models[1].numfaces = 5,
    ];
    for (k, f) in bad.iter().enumerate() {
        let mut b = Builder::minimal();
        f(&mut b);
        assert!(matches!(load_b(&b), Err(Error::OutOfRange(_))), "case {k}: {:?}", load_b(&b).err());
    }
    // Leaf contents that hull 0's 16 bits would wrap into a node index (found by the bsp_load fuzz target).
    let mut b = Builder::minimal();
    b.leafs[1].contents = -55_298;
    assert!(matches!(load_b(&b), Err(Error::OutOfRange(_))));
    b.leafs[1].contents = -32_768;
    assert_eq!(load_b(&b).unwrap().hull0[0].children, [-32_768, -2]);
    // A surfedge naming a missing edge stops the engine.
    let mut b = Builder::minimal();
    b.surfedges[0] = 9;
    assert!(matches!(load_b(&b), Err(Error::Host(_))));
    // A face without edges may start anywhere: it reads nothing (found by the bsp_load fuzz target).
    let mut b = Builder::minimal();
    b.faces[1].firstedge = -5;
    b.faces[1].numedges = 0;
    let m = load_b(&b).unwrap();
    m.check_ids().unwrap();
    assert_eq!((m.surfaces[1].firstedge, m.surfaces[1].bevel.as_ref().unwrap().edges.len()), (-5, 0));
    b.faces[1].numedges = -1;
    assert!(matches!(load_b(&b), Err(Error::OutOfRange(_))));
    // A face whose edges run past the surfedges is skipped, as the engine does.
    let mut b = Builder::minimal();
    b.faces[1].firstedge = 6;
    let m = load_b(&b).unwrap();
    assert_eq!((m.surfaces[1].plane, m.surfaces[1].bevel.is_some()), (None, false));
}

/// Every one of many corrupted files either loads or is refused: never a panic.
#[test]
fn corrupted_files_never_panic() {
    let base = Builder::minimal().bytes();
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for _ in 0..20_000 {
        let mut f = base.clone();
        for _ in 0..1 + next() % 4 {
            let at = (next() % f.len() as u64) as usize;
            f[at] = match next() % 4 {
                0 => 0xff,
                1 => 0,
                2 => f[at] ^ (1 << (next() % 8)),
                _ => next() as u8,
            };
        }
        if next() % 8 == 0 {
            f.truncate((next() % f.len() as u64) as usize);
        }
        for o in [opts(), LoadOptions { world: false, ..opts() }] {
            if let Ok(m) = load(&f, &o) {
                m.check_ids().unwrap();
            }
        }
    }
}

#[test]
fn surfedge_zero_takes_the_second_vertex_in_bevels_only() {
    // Edge 0 now runs from vertex 3 to vertex 0. The bounds read v[0] for surfedge 0 (vertex 3, already in the
    // face); the bevels, with `lindex > 0`, read v[1] (vertex 0, the vertex the original first edge started at).
    let mut b = Builder::minimal();
    b.edges[0] = [3, 0];
    b.surfedges[0] = 0;
    let m = load_b(&b).unwrap();
    let orig = load_b(&Builder::minimal()).unwrap();
    assert_eq!(m.surfaces[0].bevel, orig.surfaces[0].bevel);
    assert_eq!((m.surfaces[0].mins, m.surfaces[0].maxs), (orig.surfaces[0].mins, orig.surfaces[0].maxs));
}

#[test]
fn a_node_reached_twice_keeps_its_last_parent_and_counts_twice() {
    // node 0 -> (node 1, node 2); node 1 -> (node 2, leaf 2); node 2 -> (leaf 1, leaf 0).
    let mut b = Builder::minimal();
    b.nodes.push(testkit::DNode { plane: 2, children: [-2, -1], ..Default::default() });
    b.nodes[0].children = [1, 2];
    b.nodes[1].children = [2, -3];
    b.models[0].headnode = [0, 0, 0, 0];
    let m = load_b(&b).unwrap();
    // Depth first, child 0 first: node 2 is reached under node 1, then again under node 0.
    let parents: Vec<Option<NodeId>> = m.nodes.iter().map(|n| n.parent).collect();
    assert_eq!(parents, [None, Some(NodeId(0)), Some(NodeId(0))]);
    assert_eq!((m.leafs[0].parent, m.leafs[2].parent), (Some(NodeId(2)), Some(NodeId(1))));
    // Hull 0 of the world counts nodes 0, 1, 2, 2; of model 1, nodes 1, 2.
    assert_eq!(m.models[0].hulls[0].lastclipnode, 4);
    assert_eq!((m.models[1].hulls[0].firstclipnode, m.models[1].hulls[0].lastclipnode), (1, 3));
}

#[test]
fn small_conversions_keep_the_engine_types() {
    let mut b = Builder::minimal();
    // -0.0 is not below zero: no sign bit.
    b.planes[2].0 = [-0.0, -1.0, 0.0];
    // texinfo flags are a signed 16-bit field.
    b.texinfo[1].flags = -1;
    let m = load_b(&b).unwrap();
    assert_eq!(m.planes[2].signbits, 0b010);
    assert_eq!(m.texinfo[1].flags, -1);
}

#[test]
fn the_mark_surface_fixup_stops_at_32767_surfaces() {
    // 32768 faces (edge-less, so no bevel arithmetic matters): an index that is negative as 16 bits is no
    // longer fixed up but refused.
    let mut b = Builder::minimal();
    b.faces.resize(32_768, DFace { numedges: 0, lightofs: -1, ..b.faces[1].clone() });
    b.marksurfaces = vec![0xffff, 1];
    assert!(matches!(load_b(&b), Err(Error::Host(_))));
    b.faces.truncate(32_767);
    assert_eq!(load_b(&b).unwrap().marksurfaces[0], SurfaceId(0));
    // Without any surface the fix-up has nothing to point at (found by the bsp_load fuzz target).
    let mut b = Builder::minimal();
    b.faces.clear();
    b.models.iter_mut().for_each(|m| m.numfaces = 0);
    b.marksurfaces = vec![0xffff];
    b.leafs[1].nummarks = 1;
    b.leafs[3].nummarks = 0;
    assert!(matches!(load_b(&b), Err(Error::OutOfRange(_))));
}
