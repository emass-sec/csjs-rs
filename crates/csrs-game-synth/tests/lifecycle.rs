// SPDX-License-Identifier: GPL-3.0-or-later
//! The interface invariants of `docs/game-interface.md` as tests, on the testkit map (no game data needed): load
//! order and slot reuse, stale handles after reuse and after a map change, notification order, an entity created
//! during a frame running in it, no re-entry from services, rule F1 for direct field writes, a second store
//! representation, and determinism.

mod common;

use common::{engine, map, ChunkedStore, FnGame};
use csrs_engine::Engine;
use csrs_game::{Context, EntFlags, EntityId, EntityStore, MoveType, NativeStore, Record, Solid, Query};
use csrs_game_synth::Synth;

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

fn loaded(max_clients: u8) -> (Engine<NativeStore>, Synth) {
    let mut e = engine(max_clients);
    let mut g = Synth::default();
    g.trace_enabled = true;
    e.set_calllog(true);
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).expect("load");
    (e, g)
}

fn class_at<S: EntityStore>(e: &Engine<S>, i: u16) -> Option<String> {
    let id = e.entity_at(i)?;
    let r = e.store().get(usize::from(id.index()))?;
    Some(e.string(r.classname()).into_owned())
}

#[test]
fn load_order_and_slot_reuse_follow_the_c_engine() {
    let (e, g) = loaded(4);
    // Worldspawn's probes reuse slot 5 (max_clients + 1) with rising serials (`freetime` 1.0 < 2.0), as the C
    // call log shows for UTIL_PrecacheOther (5.0, 5.1, ...).
    let probes: Vec<&String> = g.trace.iter().filter(|l| l.starts_with("probe")).collect();
    assert_eq!(probes, ["probe #5.0", "probe #5.1", "probe #5.2", "probe #5.3"]);
    // Then each lump entity takes the lowest reusable slot: the light (removed in its Spawn) at 5.4, info_null
    // (rejected) at 5.5, the unknown class (freed at once) at 5.6, the start at 5.7.
    let creates: Vec<&String> = g.trace.iter().filter(|l| l.starts_with("create")).collect();
    assert_eq!(creates[0], "create #0.0 worldspawn");
    assert_eq!(creates[1], "create #5.4 light");
    assert_eq!(creates[2], "create #5.5 info_null");
    assert_eq!(creates[3], "create #5.6 synth_unknown_thing");
    assert_eq!(creates[4], "create #5.7 info_player_start");
    assert_eq!(creates[5], "create #6.0 func_door");
    assert_eq!(creates[6], "create #7.0 trigger_multiple");
    assert_eq!(creates[7], "create #8.0 light");
    assert_eq!(g.stats.removed_in_spawn, 1);
    assert_eq!(g.stats.rejected, 1);
    assert_eq!(g.stats.unknown, 1);
    // The entity without a class name keeps its slot, allocated and empty (`SV_ParseEdict` returns false).
    assert_eq!(class_at(&e, 9).as_deref(), Some(""));
    assert!(e.messages().iter().any(|m| m == "1 entities inhibited"));
    // The class-name conversion: "angle" "-1" became "angles" "-90 0 0", so the door moves up.
    let door = e.entity_at(6).unwrap();
    let r = e.store().get(6).unwrap();
    // AngleVectors of pitch -90 in single precision: cos(-pi/2) is -4.37e-8, not 0, in C too.
    let d = r.movedir();
    assert!(d[0].abs() < 1e-7 && d[1].abs() < 1e-7 && d[2] == 1.0, "{door}: {d:?}");
    // The world's origin and angles are cleared after the lump.
    assert_eq!(e.store().get(0).unwrap().origin(), [0.0; 3]);
}

#[test]
fn engine_log_has_the_c_shape_for_map_load() {
    let (e, _g) = loaded(4);
    let lines = &e.calllog().lines;
    // A removal during Spawn: worldspawn's Spawn holds CreateEntity/RemoveEntity pairs one level down.
    let spawn = lines.iter().position(|l| l.name == "dll.Spawn" && l.ent.map(|x| x.index()) == Some(0)).unwrap();
    let inner: Vec<&str> = lines[spawn + 1..].iter().take_while(|l| l.depth > lines[spawn].depth).filter(|l| l.depth == lines[spawn].depth + 1).map(|l| l.name).collect();
    let pairs = inner.iter().filter(|n| **n == "eng.CreateEntity").count();
    assert_eq!(pairs, 4);
    assert_eq!(inner.iter().filter(|n| **n == "eng.RemoveEntity").count(), 4);
    // Per lump entity: create, then key values, then Spawn, in lump order.
    let door = lines.iter().position(|l| l.name == "dll.create" && l.class.as_deref() == Some("func_door")).unwrap();
    let names: Vec<&str> = lines[door..].iter().filter(|l| l.depth == 0).take(6).map(|l| l.name).collect();
    assert_eq!(names, ["dll.create", "dll.KeyValue", "dll.KeyValue", "dll.KeyValue", "dll.KeyValue", "dll.KeyValue"]);
    let next_top = lines[door..].iter().filter(|l| l.depth == 0).nth(6).unwrap();
    assert_eq!(next_top.name, "dll.Spawn");
}

#[test]
fn stale_handles_do_not_resolve_after_reuse_or_a_map_change() {
    let (mut e, mut g) = loaded(4);
    let probe = EntityId::new(5, 0);
    assert!(e.resolve(probe).is_none());
    assert_eq!(e.entity_at(5), Some(EntityId::new(5, 7)));
    let door = e.entity_at(6).unwrap();
    let player_slot = e.entity_at(1).unwrap();
    for _ in 0..50 {
        e.frame(&mut g);
    }
    assert!(e.resolve(door).is_some());
    // A map change frees every slot (world and clients too) and bumps every serial, as the C engine does.
    e.load_map(&mut g, "synth", &map(LUMP)).expect("reload");
    assert!(e.resolve(door).is_none());
    assert!(e.resolve(player_slot).is_none());
    assert!(e.resolve(EntityId::new(0, 0)).is_none());
    assert_eq!(e.entity_at(0), Some(EntityId::new(0, 1)));
    assert_eq!(e.entity_at(6).map(|x| x.serial()), Some(door.serial() + 1));
    for _ in 0..50 {
        e.frame(&mut g);
    }
    assert_eq!(g.stats.stale_resolved, 0, "{:?}", g.trace.iter().filter(|l| l.starts_with("stale")).collect::<Vec<_>>());
    assert_eq!(g.stats.double_freed, 0);
}

#[test]
fn engine_frees_are_notified_in_order_at_top_level() {
    let (mut e, mut g) = loaded(1);
    for _ in 0..100 {
        e.frame(&mut g);
    }
    // The KILLME entity: its think sets the flag, the engine frees it after the think, and the game hears of it
    // before the next event, not during one.
    let think = g.trace.iter().position(|l| l.starts_with("think") && l.contains("#")).unwrap();
    assert!(think > 0);
    let killme = e.calllog().lines.iter().find(|l| l.class.as_deref() == Some("synth_killme")).and_then(|l| l.ent).unwrap();
    let t = g.trace.iter().position(|l| *l == format!("think {killme}")).unwrap();
    let f = g.trace.iter().position(|l| *l == format!("freed {killme}")).unwrap();
    assert_eq!(f, t + 1, "the notification is the next thing the game sees: {:?}", &g.trace[t..t + 3]);
    // The notification is delivered with nothing on the engine's call stack.
    let freed = e.calllog().lines.iter().filter(|l| l.name == "dll.entity_freed").collect::<Vec<_>>();
    assert!(!freed.is_empty() && freed.iter().all(|l| l.depth == 0));
    assert!(e.resolve(killme).is_none());
    assert_eq!(g.stats.double_freed, 0);
}

#[test]
fn an_entity_created_during_a_frame_thinks_in_that_frame() {
    let (mut e, mut g) = loaded(1);
    for _ in 0..100 {
        e.frame(&mut g);
    }
    assert_eq!(g.stats.child_order_violations, 0);
    assert_eq!((g.stats.child_same_frame, g.stats.child_next_frame), (1, 1), "{:?}", g.stats);
    assert_eq!(g.stats.self_removed, 1);
}

#[test]
fn services_never_call_the_game() {
    // A think that moves an entity into a trigger with set_origin and link: no Touch may happen inside it (rule
    // R2); the engine's own physics touches it later.
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.set_calllog(true);
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    g.on_frame = Some(Box::new(|cx, log| {
        if cx.find_by_classname(None, "box").is_some() {
            return;
        }
        let trig = cx.create().unwrap();
        let cls = cx.alloc_string("trig");
        cx.ent_mut(trig).unwrap().set_classname(cls);
        cx.ent_mut(trig).unwrap().set_solid(Solid::TRIGGER);
        cx.set_size(trig, [0.0; 3], [32.0; 3]);
        cx.set_origin(trig, [40.0, 40.0, 1.0]);
        let b = cx.create().unwrap();
        let cls = cx.alloc_string("box");
        cx.ent_mut(b).unwrap().set_classname(cls);
        cx.ent_mut(b).unwrap().set_solid(Solid::BBOX);
        cx.ent_mut(b).unwrap().set_movetype(MoveType::TOSS);
        cx.set_size(b, [-4.0; 3], [4.0; 3]);
        cx.set_origin(b, [50.0, 50.0, 10.0]);
        cx.link(b);
        log.push("hook done".into());
    }));
    e.frame(&mut g);
    let done = g.log.iter().position(|l| l == "hook done").unwrap();
    let start = g.log[..done].iter().rposition(|l| l == "start_frame").unwrap();
    assert!(!g.log[start..done].iter().any(|l| l.starts_with("touch")));
    // The box's own physics (toss: relink with touches) touches the trigger in the same frame, after the hook.
    assert!(g.log[done..].iter().any(|l| l.starts_with("touch")), "{:?}", g.log);
}

#[test]
fn direct_field_writes_follow_rule_f1() {
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    g.on_frame = Some(Box::new(|cx, log| {
        let b = match cx.find_by_classname(None, "box") {
            Some(b) => b,
            None => {
                let b = cx.create().unwrap();
                let cls = cx.alloc_string("box");
                cx.ent_mut(b).unwrap().set_classname(cls);
                cx.ent_mut(b).unwrap().set_solid(Solid::BBOX);
                cx.set_size(b, [-4.0; 3], [4.0; 3]);
                cx.set_origin(b, [20.0, 20.0, 10.0]);
                b
            }
        };
        let before = cx.ent(b).unwrap().absmin();
        // A plain write: visible at the next read, but the abs box (and so the area link) waits for a relink.
        cx.ent_mut(b).unwrap().set_origin([100.0, 100.0, 10.0]);
        assert_eq!(cx.ent(b).unwrap().origin(), [100.0, 100.0, 10.0]);
        assert_eq!(cx.ent(b).unwrap().absmin(), before);
        // A query reads the record at query time: a line through the new origin hits the box... only where the
        // area tree finds it. Its link is still at the old place, so this line, far from it, misses.
        let t = cx.trace_line([100.0, 100.0, 30.0], [100.0, 100.0, 1.0], Default::default());
        log.push(format!("before link: {}", t.hit == Some(b)));
        cx.link(b);
        assert_eq!(cx.ent(b).unwrap().absmin(), [95.0, 95.0, 5.0]);
        let t = cx.trace_line([100.0, 100.0, 30.0], [100.0, 100.0, 1.0], Default::default());
        log.push(format!("after link: {}", t.hit == Some(b)));
        // The abs box rule is hook data, read at link time.
        cx.ent_mut(b).unwrap().set_abs_box_rule(csrs_game::AbsBoxRule::Offsets { mins: [-24.0, -24.0, 0.0], maxs: [24.0, 24.0, 16.0] });
        assert_eq!(cx.ent(b).unwrap().absmin(), [95.0, 95.0, 5.0]);
        cx.link(b);
        assert_eq!(cx.ent(b).unwrap().absmin(), [76.0, 76.0, 10.0]);
        // Back for the next frame.
        cx.ent_mut(b).unwrap().set_abs_box_rule(csrs_game::AbsBoxRule::Standard);
        cx.set_origin(b, [20.0, 20.0, 10.0]);
    }));
    e.frame(&mut g);
    assert!(g.log.contains(&"before link: false".to_string()), "{:?}", g.log);
    assert!(g.log.contains(&"after link: true".to_string()), "{:?}", g.log);
}

#[test]
fn removing_a_client_or_the_world_is_refused() {
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    g.on_frame = Some(Box::new(|cx, log| {
        let w = cx.world();
        log.push(format!("world: {:?}", cx.remove(w).is_err()));
        let c = cx.entity_at(1).unwrap();
        log.push(format!("client: {:?}", cx.remove(c).is_err()));
        let x = cx.create().unwrap();
        cx.remove(x).unwrap();
        log.push(format!("twice: {:?}", cx.remove(x).is_err()));
        log.push(format!("stale write: {:?}", cx.ent_mut(x).is_none()));
    }));
    e.frame(&mut g);
    for l in ["world: true", "client: true", "twice: true", "stale write: true"] {
        assert!(g.log.iter().any(|x| x == l), "{l}: {:?}", g.log);
    }
}

#[test]
fn killme_set_by_the_game_is_freed_after_the_event_and_notified() {
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    g.on_frame = Some(Box::new(|cx, log| {
        if cx.find_by_classname(None, "doomed").is_some() || log.iter().any(|l| l.starts_with("freed")) {
            return;
        }
        let x = cx.create().unwrap();
        let cls = cx.alloc_string("doomed");
        let t = cx.time() as f32;
        let r = cx.ent_mut(x).unwrap();
        r.set_classname(cls);
        r.set_nextthink(t);
        log.push(format!("made {x}"));
    }));
    g.on_think = Some(Box::new(|cx, e, _log| {
        let r = cx.ent_mut(e).unwrap();
        r.set_flags(r.flags().with(EntFlags::KILLME));
        // Still alive inside the event.
        assert!(cx.resolve(e));
    }));
    e.frame(&mut g);
    e.frame(&mut g);
    let made = g.log.iter().find(|l| l.starts_with("made")).unwrap().trim_start_matches("made ").to_owned();
    let think = g.log.iter().position(|l| *l == format!("think {made}")).unwrap();
    assert_eq!(g.log[think + 1], format!("freed {made}"));
}

fn run_scenario<S: EntityStore>(store: S, ticks: u32) -> (Vec<u64>, Synth) {
    let mut e = Engine::new(store, common::settings(1), 99);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    let c = csrs_game::ClientId(0);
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
fn the_engine_runs_the_same_on_a_second_store_representation() {
    let (a, ga) = run_scenario(NativeStore::new(1365), 300);
    let (b, gb) = run_scenario(ChunkedStore::new(1365), 300);
    assert_eq!(a, b);
    assert_eq!(ga.stats, gb.stats);
}

#[test]
fn runs_are_deterministic_and_the_seed_matters() {
    let (a, _) = run_scenario(NativeStore::new(1365), 200);
    let (b, _) = run_scenario(NativeStore::new(1365), 200);
    assert_eq!(a, b);
    let mut e = Engine::new(NativeStore::new(1365), common::settings(1), 100);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    let mut e2 = Engine::new(NativeStore::new(1365), common::settings(1), 99);
    let mut g2 = Synth::default();
    e2.init(&mut g2);
    e2.load_map(&mut g2, "synth", &map(LUMP)).unwrap();
    assert_ne!(e.rng(), e2.rng(), "the crates' random velocities drew from different generators");
}

#[test]
fn a_pusher_that_cannot_move_its_rider_is_blocked_and_moved_back() {
    // A door (SOLID_BSP, MOVETYPE_PUSH, model *1) moving down onto a small tossed box on the floor. The testkit's
    // brush hull is solid below the model's plane (z = 1 in its frame), so once the door's box reaches the box, the
    // box is inside it; SV_PushMove pushes the box down, the floor stops it, so the door goes back to where it was
    // this frame (and its local time with it) and the game gets Blocked.
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    g.on_frame = Some(Box::new(|cx, log| {
        if cx.find_by_classname(None, "door").is_some() {
            let d = cx.find_by_classname(None, "door").unwrap();
            let r = cx.ent(d).unwrap();
            log.push(format!("door z={} ltime={}", r.origin()[2], r.ltime()));
            return;
        }
        cx.precache_model("*1").ok();
        let d = cx.create().unwrap();
        let cls = cx.alloc_string("door");
        cx.ent_mut(d).unwrap().set_classname(cls);
        cx.ent_mut(d).unwrap().set_solid(Solid::BSP);
        cx.ent_mut(d).unwrap().set_movetype(MoveType::PUSH);
        cx.set_model(d, "*1").unwrap();
        cx.set_origin(d, [60.0, 60.0, 30.0]);
        let r = cx.ent_mut(d).unwrap();
        r.set_velocity([0.0, 0.0, -100.0]);
        r.set_nextthink(100.0);
        let b = cx.create().unwrap();
        let cls = cx.alloc_string("box");
        cx.ent_mut(b).unwrap().set_classname(cls);
        cx.ent_mut(b).unwrap().set_solid(Solid::BBOX);
        cx.ent_mut(b).unwrap().set_movetype(MoveType::TOSS);
        cx.set_size(b, [-2.0, -2.0, 0.0], [2.0, 2.0, 4.0]);
        cx.set_origin(b, [61.0, 61.0, 0.5]);
    }));
    g.on_blocked = true;
    for _ in 0..60 {
        e.frame(&mut g);
    }
    let blocked = g.log.iter().filter(|l| l.starts_with("blocked")).count();
    assert!(blocked > 0, "{:?}", g.log);
    // Once blocked, the door stays where it was: each frame it moves, fails and is moved back.
    let zs: Vec<&String> = g.log.iter().filter(|l| l.starts_with("door z=")).collect();
    assert_eq!(zs[zs.len() - 1], zs[zs.len() - 2], "{zs:?}");
    assert!(e.world_errors().is_empty(), "{:?}", e.world_errors());
}

#[test]
fn visibility_follows_links_upcasts_beams_and_hides_stale_handles() {
    use csrs_game::{ModelIndex, SetKind, VisSet, Visibility};
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    g.on_frame = Some(Box::new(|cx, log| {
        // A box above the testkit's floor plane touches its one open leaf: cluster 0.
        let a = cx.create().unwrap();
        cx.ent_mut(a).unwrap().set_modelindex(ModelIndex::WORLD);
        cx.set_size(a, [-4.0; 3], [4.0; 3]);
        cx.set_origin(a, [20.0, 20.0, 8.0]);
        // No model: no leafs.
        let n = cx.create().unwrap();
        cx.set_origin(n, [20.0, 20.0, 8.0]);
        // FOLLOW with a valid aiment: the aiment's state, whatever its own box.
        let f = cx.create().unwrap();
        cx.ent_mut(f).unwrap().set_movetype(MoveType::FOLLOW);
        cx.ent_mut(f).unwrap().set_aiment(Some(a));
        cx.set_origin(f, [100.0, 100.0, -50.0]);
        let full = cx.fat_set([20.0, 20.0, 8.0], SetKind::Pvs);
        log.push(format!("full: {:?}", full.0));
        let none = VisSet(vec![0]);
        log.push(format!("a: {:?} {:?}", cx.check_visibility(a, Some(&full)), cx.check_visibility(a, Some(&none))));
        log.push(format!("n: {:?}", cx.check_visibility(n, Some(&full))));
        log.push(format!("f: {:?}", cx.check_visibility(f, Some(&full))));
        log.push(format!("no set: {:?}", cx.check_visibility(n, None)));
        // A beam owned by a client is tested as the client: here the linked entity without a model (no leafs), given
        // FL_CLIENT. (A never-linked edict would not do: its zeroed state has headnode 0, not -1, so the engine takes
        // the headnode path, reads slot 0 as cluster 0 and answers visible.)
        let c = n;
        let fl = cx.ent(c).unwrap().flags() | EntFlags::CLIENT;
        cx.ent_mut(c).unwrap().set_flags(fl);
        let fl = cx.ent(a).unwrap().flags() | EntFlags::CUSTOMENTITY;
        cx.ent_mut(a).unwrap().set_flags(fl);
        cx.ent_mut(a).unwrap().set_owner(Some(c));
        log.push(format!("beam: {:?}", cx.check_visibility(a, Some(&full))));
        cx.remove(a).unwrap();
        log.push(format!("stale: {:?}", cx.check_visibility(a, None)));
        let _ = Visibility::Headnode;
    }));
    e.frame(&mut g);
    for l in ["full: [1]", "a: Leaf Hidden", "n: Hidden", "f: Leaf", "no set: Leaf", "beam: Hidden", "stale: Hidden"] {
        assert!(g.log.iter().any(|x| x == l), "{l}: {:?}", g.log);
    }
    // The slot state: one leaf (cluster 0), no headnode; the FOLLOW entity holds a copy.
    let a = &e.slots()[2].leafs;
    assert_eq!((a.headnode, a.num_leafs, a.leafnums[0]), (-1, 1, 0));
    assert_eq!(e.slots()[4].leafs, *a);
    assert_eq!((e.slots()[3].leafs.headnode, e.slots()[3].leafs.num_leafs), (-1, 0));
}

#[test]
fn host_frames_drive_simulation_time_with_the_c_timestep() {
    use csrs_engine::time::{HostTimer, ManualClock, Clock};
    let mut e = engine(1);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    g.on_frame = Some(Box::new(|cx, log| log.push(format!("t {} {}", cx.time(), cx.frame_time()))));
    g.log.clear();
    // A host that polls every millisecond for 0.2 s of wall time, with a sys_ticrate of 100.
    let mut clock = ManualClock(1000.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let start = e.time();
    let (mut frames, mut host_sum, mut last) = (0u32, 0.0f64, 0.0f64);
    for _ in 0..200 {
        clock.advance(0.001);
        if let Some(f) = timer.poll(clock.now()) {
            e.server_frame(&mut g, f, &[]);
            frames += 1;
            host_sum += f.frametime;
            last = f.realtime;
        }
    }
    // The first frame carries the launch offset (0.1 s), then one frame every 10 ms (the first poll past 1/101 s).
    assert_eq!(frames, 20);
    // Simulation time is the sum of the host frames' lengths, nothing else.
    assert!((e.time() - start - host_sum).abs() < 1e-12);
    // Transport time is host time as of the frame, separate from simulation time (which began at map load).
    assert_eq!(e.realtime(), last);
    assert!(e.realtime() <= timer.realtime());
    // The game sees C floats: `globals->time` and `->frametime` rounded through f32, the frame length 10 ms.
    let ts: Vec<(f64, f64)> = g.log.iter().filter_map(|l| l.strip_prefix("t ")).map(|l| {
        let mut it = l.split(' ').map(|x| x.parse::<f64>().unwrap());
        (it.next().unwrap(), it.next().unwrap())
    }).collect();
    assert_eq!(ts.len(), 20);
    for (t, ft) in &ts[2..] {
        assert_eq!(*t, f64::from(*t as f32));
        assert!((ft - 0.010).abs() < 1e-6, "{ft}");
    }
}

#[test]
fn sv_fps_steps_fixed_frames_from_an_accumulator_and_effects_last_one_frame() {
    let mut e = engine(1);
    e.load_map(&mut FnGame::new(), "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let mut g = FnGame::new();
    g.on_frame = Some(Box::new(|cx, log| {
        log.push(format!("ft {}", cx.frame_time()));
        // One-frame effects (EF_MUZZLEFLASH 2, EF_NOINTERP 32) and a lasting one (EF_BRIGHTLIGHT 8) on entity 2.
        if let Some(x) = cx.entity_at(2) {
            let fx = cx.ent(x).unwrap().effects() | 2 | 32 | 8;
            cx.ent_mut(x).unwrap().set_effects(fx);
        }
    }));
    e.frame(&mut g);
    // An entity to carry effects.
    {
        let mut g2 = FnGame::new();
        g2.on_frame = Some(Box::new(|cx, _| {
            if cx.entity_at(2).is_none() {
                let x = cx.create().unwrap();
                cx.set_origin(x, [1.0, 1.0, 1.0]);
            }
        }));
        e.frame(&mut g2);
    }
    e.frame(&mut g);
    let fx = e.store().get(2).map(|r| r.effects()).unwrap();
    assert_eq!(fx, 8, "EF_MUZZLEFLASH and EF_NOINTERP cleared at the frame's end, others kept");
    // sv_fps 50 with 10 ms host frames: one physics step every other frame, each 1/(50 - 0.01) long.
    e.set_sv_fps(50.0);
    g.log.clear();
    for _ in 0..10 {
        e.frame(&mut g);
    }
    let steps: Vec<&String> = g.log.iter().filter(|l| l.starts_with("ft ")).collect();
    assert!(steps.len() == 4 || steps.len() == 5, "{steps:?}");
    let step = f64::from((1.0f64 / f64::from(50.0f32 - 0.01f32)) as f32);
    assert!(steps.iter().skip(1).all(|l| **l == format!("ft {step}")), "{steps:?}");
}

#[test]
fn client_moves_run_with_the_c_rules_for_losses_splits_and_the_clock_window() {
    use csrs_engine::client::{ClientMove, CmdClock};
    use csrs_game::{ClientId, UserCmd};
    let mut e = engine(2);
    let mut g = FnGame::new();
    e.load_map(&mut g, "synth", &map(r#"{ "classname" "worldspawn" }"#)).unwrap();
    let c = ClientId(0);
    e.connect(&mut g, c, "p").unwrap();
    e.frame(&mut g);
    let cmd = |msec: u8, fwd: f32| UserCmd { msec, forwardmove: fwd, ..UserCmd::default() };
    let mv = |backup: &[UserCmd], new: &[UserCmd]| ClientMove {
        packet_loss: 0,
        numbackup: backup.len() as u8,
        numcmds: new.len() as u8,
        cmds: backup.iter().chain(new).copied().collect(),
        checksum_ok: true,
    };
    g.log.clear();
    // A first packet; then one after two lost packets carrying one backup; then a 120 ms command.
    e.client_move(&mut g, c, &mv(&[], &[cmd(10, 1.0)]), 0, 50);
    e.client_move(&mut g, c, &mv(&[cmd(10, 2.0)], &[cmd(10, 3.0)]), 3, 53);
    e.client_move(&mut g, c, &mv(&[], &[cmd(120, 4.0)]), 0, 54);
    let cmds: Vec<String> = g.log.iter().filter(|l| l.starts_with("cmd ")).map(|l| l.rsplit_once(" t ").unwrap().0.to_owned()).collect();
    assert_eq!(
        cmds,
        vec![
            "cmd 0 msec 10 fwd 1 seed 50",
            // net_drop 3: the previous packet's last command repeated (seed 0) twice, the backup, the new command.
            "cmd 0 msec 10 fwd 1 seed 0",
            "cmd 0 msec 10 fwd 1 seed 0",
            "cmd 0 msec 10 fwd 2 seed 52",
            "cmd 0 msec 10 fwd 3 seed 53",
            // 120 ms: two halves of 60, each split again into 30 + 30.
            "cmd 0 msec 30 fwd 4 seed 54",
            "cmd 0 msec 30 fwd 4 seed 54",
            "cmd 0 msec 30 fwd 4 seed 54",
            "cmd 0 msec 30 fwd 4 seed 54",
        ]
    );
    // The time base: the last packet's commands end exactly at sv.time + sv.frametime.
    let end = e.time() + e.settings().frame_time;
    assert!((e.clients()[0].timebase - end).abs() < 1e-12);
    // A client whose command clock runs ahead is refused for the window, only its cmdtime advancing.
    e.set_cmd_clock(c, CmdClock { connecttime: e.realtime(), ignorecmdtime: e.realtime() + 0.5, ..CmdClock::default() });
    g.log.clear();
    e.client_move(&mut g, c, &mv(&[], &[cmd(10, 5.0)]), 0, 55);
    assert!(!g.log.iter().any(|l| l.starts_with("cmd ")));
    assert!((e.clients()[0].cmd_clock.cmdtime - 0.010).abs() < 1e-12);
    // Too many commands drops the client.
    e.client_move(&mut g, c, &ClientMove { packet_loss: 0, numbackup: 60, numcmds: 3, cmds: vec![UserCmd::default(); 63], checksum_ok: true }, 0, 56);
    assert!(g.log.iter().any(|l| l == "disconnect 0"));
    assert!(!e.clients()[0].active);
}
