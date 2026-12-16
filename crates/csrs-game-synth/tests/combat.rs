// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 M3 (task 6d): the engine services combat needs, through the native interface, on a real map. Needs `GAME_DATA`;
//! skipped otherwise. The algorithms themselves were checked against the C engine's recorded answers earlier
//! (`csrs-spy/examples/world_parity.rs`: `pfnTraceTexture` and the hitbox traces); these tests check the path from a
//! game event to them.

mod common;

use csrs_engine::{Engine, MemResources};
use csrs_game::{Context, NativeStore, Query};
use common::FnGame;

/// `TraceTexture`: a line down from a spawn point names the floor's texture on the world; an entity that is not a
/// brush model, and a line that hits no face, answer `None` (C: NULL).
#[test]
fn trace_texture_names_the_face_a_line_hits() {
    let Some(data) = common::game_data() else {
        common::skipped(module_path!(), "GAME_DATA not set");
        return;
    };
    let mut e = Engine::new(NativeStore::new(1365), common::settings(2), 7);
    e.set_resources(Box::new(MemResources::default()));
    let mut g = FnGame::new();
    e.init(&mut g);
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).unwrap();
    let o = spawn_origin(&bsp, b"info_player_start");
    e.load_map(&mut g, "de_dust2", &bsp).expect("load");
    g.on_frame = Some(Box::new(move |cx, log| {
        let world = cx.world();
        // `FnGame` keeps the lump's entities without their keys, so the spawn's origin comes from the lump.
        let spawn = cx.find_by_classname(None, "info_player_start").expect("a counter-terrorist spawn");
        let floor = cx.trace_texture(world, o, [o[0], o[1], o[2] - 200.0]);
        let up = cx.trace_texture(world, o, [o[0], o[1], o[2] + 1.0]);
        let not_brush = cx.trace_texture(spawn, o, [o[0], o[1], o[2] - 200.0]);
        let name = |t: Option<Vec<u8>>| t.map_or_else(|| "none".to_string(), |n| String::from_utf8_lossy(&n).into_owned());
        log.push(format!("floor {} up {} not_brush {}", name(floor), name(up), name(not_brush)));
    }));
    e.frame(&mut g);
    let line = g.log.iter().find(|l| l.starts_with("floor ")).expect("the hook ran").clone();
    eprintln!("{line}");
    let f: Vec<&str> = line.split(' ').collect();
    assert_ne!(f[1], "none", "the floor has a texture: {line}");
    assert!(f[1].len() <= 16, "a texture name is at most 16 bytes: {line}");
    assert_eq!((f[3], f[5]), ("none", "none"), "{line}");
}

/// The origin of the first entity of `class` in the BSP's entity lump (lump 0: offset and length after the version).
fn spawn_origin(bsp: &[u8], class: &[u8]) -> [f32; 3] {
    let word = |at: usize| u32::from_le_bytes(bsp[at..at + 4].try_into().unwrap()) as usize;
    let (ofs, len) = (word(4), word(8));
    let ents = csrs_bsp::entities::spawn_pairs(&bsp[ofs..ofs + len]).expect("entity lump");
    let e = ents.iter().find(|p| p.iter().any(|(k, v)| k == b"classname" && v == class)).expect("the class");
    let (_, v) = e.iter().find(|(k, _)| k == b"origin").expect("an origin");
    let f: Vec<f32> = std::str::from_utf8(v).unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();
    [f[0], f[1], f[2]]
}
