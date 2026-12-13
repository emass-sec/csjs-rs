// SPDX-License-Identifier: GPL-3.0-or-later
//! Review M5: the same synthetic scenario on the native store and on the C store, with equal per-tick state hashes.
//! The engine is generic over the store (decision G1); the C store must not change what the engine does, including
//! the native abs-box rules the synthetic game sets (kept in the C store's side table).
//!
//! The scenario is `csrs-game-synth`'s `lifecycle.rs` one: the testkit map with doors, a trigger and a spawn point,
//! a client walking a scripted command stream. No game library is hosted: the C store holds data only.

use csrs_engine::{Engine, Settings};
use csrs_game::{ClientId, EntityStore, NativeStore};
use csrs_game_synth::Synth;
use csrs_gamedll::CEdictStore;

const LUMP: &str = r#"
{ "classname" "worldspawn" "wad" "\\halflife.wad" "mapversion" "220" }
{ "classname" "light" "origin" "10 10 10" }
{ "classname" "info_null" "origin" "1 1 1" }
{ "classname" "synth_unknown_thing" "origin" "2 2 2" }
{ "classname" "info_player_start" "origin" "64 64 37" "angle" "90" }
{ "classname" "func_door" "model" "*1" "origin" "8 16 -4" "angle" "-1" "speed" "50" "wait" "1" }
{ "classname" "trigger_multiple" "model" "*1" "origin" "60 60 2" }
{ "classname" "light" "targetname" "lamp" "origin" "5 5 5" }
{ "nothing" "here" }
"#;

fn map() -> Vec<u8> {
    let mut b = csrs_bsp::testkit::Builder::minimal();
    b.entities = LUMP.as_bytes().to_vec();
    b.entities.push(0);
    b.bytes()
}

fn run<S: EntityStore>(store: S, ticks: u32) -> (Vec<u64>, Synth) {
    let mut e = Engine::new(store, Settings { max_clients: 1, ..Settings::default() }, 99);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map()).unwrap();
    let c = ClientId(0);
    e.connect(&mut g, c, "walker").unwrap();
    let mut hashes = Vec::new();
    for t in 0..ticks {
        let cmd = csrs_game_synth::script::command(t, 90.0);
        e.frame_with(&mut g, &[(c, cmd, t)]);
        hashes.push(e.state_hash() ^ g.hash().rotate_left(1));
    }
    (hashes, g)
}

#[test]
fn the_synthetic_scenario_runs_the_same_on_the_c_store() {
    // Fewer ticks under Miri, which is slow; the same comparison.
    let ticks = if cfg!(miri) { 20 } else { 300 };
    let (a, ga) = run(NativeStore::new(1365), ticks);
    let (b, gb) = run(CEdictStore::new(1365, 64 * 1024).unwrap(), ticks);
    let first = a.iter().zip(&b).position(|(x, y)| x != y);
    assert_eq!(first, None, "the hashes part at tick {first:?}");
    assert_eq!(ga.stats, gb.stats);
}
