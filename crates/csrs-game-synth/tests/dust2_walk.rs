// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c regression, found by the first browser join: on de_dust2 the player walks from its spawn into the
//! synthetic game's pushable crate (`SOLID_BBOX`, `models/w_backpack.mdl`, a studio model without
//! `STUDIO_TRACE_HITBOX`). Such an entity's physent has neither a brush nor a studio model, and `csrs-world`'s
//! `PM_PlayerTrace` skipped it while `PM_TestPlayerPosition` tested it as a box: the player walked 1 unit into the
//! crate, the stuck check then saw it inside, and every later move was refused. C traces the box
//! (`pm_trace.c:396-401`). The crate is 16 units high, under the step size, so the player must step onto it.
//!
//! Needs `GAME_DATA` (the map and the models must load: a physent needs its model); skipped otherwise. Counts and
//! positions only.

mod common;

use csrs_engine::{Engine, MemResources};
use csrs_game::{ClientId, EntityStore, NativeStore, Record, UserCmd};
use csrs_game_synth::{Synth, CRATE_MODEL, CT_MODEL, MISSILE_MODEL, PLAYER_MODEL};

#[test]
fn the_player_steps_onto_the_crate_instead_of_into_it() {
    let Some(data) = common::game_data() else {
        common::skipped(module_path!(), "GAME_DATA not set");
        return;
    };
    // One 10 ms command per frame, and three per 50 ms as the browser client packs them.
    for batch in [1, 3] {
        walk(&data, batch);
    }
}

fn walk(data: &std::path::Path, batch: u32) {
    let mut res = MemResources::default();
    res.files.insert("sound/materials.txt".into(), std::fs::read(data.join("cstrike/sound/materials.txt")).unwrap());
    for m in [PLAYER_MODEL, CT_MODEL, CRATE_MODEL, MISSILE_MODEL] {
        res.files.insert(m.into(), std::fs::read(data.join("cstrike").join(m)).unwrap());
    }
    let mut e = Engine::new(NativeStore::new(1365), common::settings(4), 7);
    e.set_resources(Box::new(res));
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "de_dust2", &std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).unwrap()).expect("load");
    // The player joins at once, before the bouncing crate lands near the spawn point (a later join can be placed
    // inside it: neither engine checks a spawn spot). The walk stays inside the first second of host time: the
    // client begins at host time 0, which `SV_CheckCmdTimes` reads as an unset `connecttime`, so its first check
    // (at 1 s) would refuse half a second of commands (C's sentinel, kept; a real server never starts a client at 0).
    let c = ClientId(0);
    let p = e.connect(&mut g, c, "walker").expect("connect");
    let pi = usize::from(p.index());
    let va = e.store().get(pi).unwrap().v_angle();
    let crates: Vec<usize> =
        (0..e.slots().len()).filter(|&i| e.entity_at(i as u16).is_some() && e.string(e.store().get(i).unwrap().classname()) == "synth_crate").collect();
    assert_eq!(crates.len(), 4);
    let start = e.store().get(pi).unwrap().origin();
    let (mut seq, mut highest, mut inside) = (0u32, f32::MIN, 0);
    for t in 0..95u32 {
        let cmds: Vec<(ClientId, UserCmd, u32)> = if batch == 1 {
            vec![(c, UserCmd { msec: 10, viewangles: va, forwardmove: 250.0, ..UserCmd::default() }, t)]
        } else if t % 5 == 0 {
            (0..batch)
                .map(|_| {
                    seq += 1;
                    (c, UserCmd { msec: (50 / batch) as u8, viewangles: va, forwardmove: 250.0, ..UserCmd::default() }, seq)
                })
                .collect()
        } else {
            Vec::new()
        };
        e.frame_with(&mut g, &cmds);
        let r = e.store().get(pi).unwrap();
        let (o, mins, maxs) = (r.origin(), r.mins(), r.maxs());
        highest = highest.max(o[2]);
        // The player's box never ends a frame overlapping a crate's (beyond the trace's epsilon).
        for &k in &crates {
            let q = e.store().get(k).unwrap();
            let (qo, qmins, qmaxs) = (q.origin(), q.mins(), q.maxs());
            if (0..3).all(|a| o[a] + mins[a] < qo[a] + qmaxs[a] - 0.1 && o[a] + maxs[a] > qo[a] + qmins[a] + 0.1) {
                inside += 1;
            }
        }
    }
    let end = e.store().get(pi).unwrap().origin();
    eprintln!("batch {batch}: start {start:?} end {end:?} highest z {highest}; frames inside a crate {inside}");
    assert_eq!(inside, 0, "batch {batch}: the player went inside a crate");
    // Standing on the crate: its top (16 above the floor) plus the hull's 36.
    assert!(highest >= -76.5, "batch {batch}: the player never stepped onto the crate (highest z {highest})");
    assert!(end[1] < start[1] - 120.0, "batch {batch}: the player did not get past the crate ({start:?} -> {end:?})");
}
