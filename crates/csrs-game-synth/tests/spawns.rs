// SPDX-License-Identifier: GPL-3.0-or-later
//! Clients are placed at the map's spawn points in turn (S4-CF): `info_player_start` first, then
//! `info_player_deathmatch`, each in map order, so several players do not start inside each other.

mod common;

use common::{engine, map};
use csrs_game::{ClientId, EntityStore, Record};
use csrs_game_synth::Synth;

const LUMP: &str = r#"{ "classname" "worldspawn" }
{ "classname" "info_player_deathmatch" "origin" "-40 -40 40" }
{ "classname" "info_player_start" "origin" "0 0 40" }
{ "classname" "info_player_start" "origin" "40 0 40" }"#;

#[test]
fn clients_spawn_at_the_start_points_in_turn_and_wrap() {
    let mut e = engine(4);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    let mut origins = Vec::new();
    for k in 0..4u8 {
        let p = e.connect(&mut g, ClientId(k), &format!("p{k}")).unwrap();
        origins.push(e.store().get(usize::from(p.index())).unwrap().origin());
    }
    // One unit above each point (the game lifts players off the floor).
    assert_eq!(origins, vec![[0.0, 0.0, 41.0], [40.0, 0.0, 41.0], [-40.0, -40.0, 41.0], [0.0, 0.0, 41.0]]);
}

#[test]
fn a_spawn_point_a_player_would_be_stuck_at_is_passed_over() {
    // The third start is 8 units from the first: a player there would be inside the first player.
    const BLOCKED: &str = r#"{ "classname" "worldspawn" }
{ "classname" "info_player_start" "origin" "0 0 40" }
{ "classname" "info_player_start" "origin" "40 0 40" }
{ "classname" "info_player_start" "origin" "8 0 40" }
{ "classname" "info_player_deathmatch" "origin" "-40 -40 40" }"#;
    let mut e = engine(4);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(BLOCKED)).unwrap();
    let mut origins = Vec::new();
    for k in 0..3u8 {
        let p = e.connect(&mut g, ClientId(k), &format!("p{k}")).unwrap();
        origins.push(e.store().get(usize::from(p.index())).unwrap().origin());
    }
    assert_eq!(origins, vec![[0.0, 0.0, 41.0], [40.0, 0.0, 41.0], [-40.0, -40.0, 41.0]]);
}
