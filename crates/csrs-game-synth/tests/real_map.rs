// SPDX-License-Identifier: GPL-3.0-or-later
//! The scenario on a real map's entity lump (de_nuke: 16 sliding doors, a rotating door, triggers), when
//! `GAME_DATA` names a game data folder; skipped otherwise. Only counts are asserted and printed.

mod common;

use csrs_engine::{Engine, MemResources};
use csrs_game::{ClientId, EntFlags, EntityStore, NativeStore, Record};
use csrs_game_synth::{script, Synth};

#[test]
fn de_nuke_scenario() {
    let Some(data) = common::game_data() else {
        common::skipped(module_path!(), "GAME_DATA not set");
        return;
    };
    let bsp = std::fs::read(data.join("cstrike/maps/de_nuke.bsp")).expect("de_nuke.bsp");
    let mut res = MemResources::default();
    if let Ok(m) = std::fs::read(data.join("cstrike/sound/materials.txt")) {
        res.files.insert("sound/materials.txt".into(), m);
    }
    let mut e = Engine::new(NativeStore::new(1365), common::settings(1), 7);
    e.set_resources(Box::new(res));
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "de_nuke", &bsp).expect("load");
    let c = ClientId(0);
    let p = e.connect(&mut g, c, "walker").expect("connect");
    let pi = usize::from(p.index());
    let start = e.store().get(pi).unwrap().origin();
    let yaw = e.store().get(pi).unwrap().v_angle()[1];
    let mut path = 0.0f32;
    let mut last = start;
    for t in 0..1500 {
        e.frame_with(&mut g, &[(c, script::command(t, yaw), t)]);
        let o = e.store().get(pi).unwrap().origin();
        path += ((o[0] - last[0]).powi(2) + (o[1] - last[1]).powi(2)).sqrt();
        last = o;
    }
    let s = &g.stats;
    eprintln!("{s:?}");
    eprintln!("path {path:.0} units, world errors {}, sounds {}", e.world_errors().len(), e.sound_events().len());
    assert!(e.world_errors().is_empty(), "{:?}", e.world_errors());
    assert_eq!(s.move_errors, 0);
    assert_eq!(s.stale_resolved, 0);
    assert_eq!(s.double_freed, 0);
    assert_eq!(s.child_order_violations, 0);
    assert!(s.door_moves >= 17, "every door opened at least once");
    assert!(path > 1000.0, "the player walked");
    // The tossed crates came to rest on something.
    let crates: Vec<usize> = (0..e.slots().len()).filter(|&i| e.entity_at(i as u16).is_some() && e.string(e.store().get(i).unwrap().classname()) == "synth_crate").collect();
    assert!(!crates.is_empty());
    let resting = crates.iter().filter(|&&i| e.store().get(i).unwrap().flags().contains(EntFlags::ONGROUND)).count();
    eprintln!("crates {} resting {resting}", crates.len());
    assert!(resting >= 1);
}
