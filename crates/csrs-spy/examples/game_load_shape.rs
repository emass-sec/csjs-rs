// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5b: the map-load **shape** of `csrs-engine` against a ReGameDLL call log (`docs/calllog-format.md`).
//!
//! The C log records what the game library decided while the C engine loaded the map: which entities it created
//! and removed inside a `Spawn` (`UTIL_PrecacheOther`, lights removing themselves), which spawns it rejected. A
//! replay game makes the same decisions on the native engine, which loads the same BSP; then the engine's side is
//! compared: the order of the lump entities, the slot and serial each one gets (the reuse rule, `freetime`), the
//! number of key/value pairs each receives (key filtering, the `angle` conversion), and the slots and serials of
//! the entities created inside `Spawn`. Values the game computes (origins, models) are not compared: this is the
//! engine's bookkeeping, not the game.
//!
//! Usage: `game_load_shape --log <calllog.jsonl> --bsp <map.bsp>`. Prints counts only.

use std::collections::HashMap;

use csrs_engine::{Cx, Engine, Settings};
use csrs_game::{ClientId, Context, EntityId, NativeStore, PlayerMoveState, Record, Spawned};
use serde_json::Value;

/// What the game library did for one lump entity, from the C log.
#[derive(Clone, Debug, Default)]
struct CEnt {
    id: String,
    class: String,
    kv: usize,
    spawned: bool,
    /// Inside its Spawn: entities created (their C id) and removed (C ids), in order.
    inner: Vec<Inner>,
    /// The engine freed it after Spawn (rejected).
    rejected: bool,
}

#[derive(Clone, Debug)]
enum Inner {
    Create { class: String, id: String },
    Remove { id: String },
}

fn id_of(e: &str) -> &str {
    e.split(':').next().unwrap_or(e)
}

fn read_log(path: &str) -> (Vec<CEnt>, usize) {
    let text = std::fs::read_to_string(path).expect("call log");
    let mut ents: Vec<CEnt> = Vec::new();
    let mut in_spawn = false;
    let mut first_alloc: Option<usize> = None;
    let mut last_spawn_exit: Option<String> = None;
    for line in text.lines() {
        let v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let k = v["k"].as_str().unwrap_or("");
        let f = v["fn"].as_str().unwrap_or("");
        let d = v["d"].as_u64().unwrap_or(99);
        let a = &v["a"];
        if f == "dll.ServerActivate" {
            break;
        }
        let ent_index = |s: &str| id_of(s).split('.').next().and_then(|x| x.parse::<usize>().ok());
        match (f, k, d) {
            ("dll.KeyValue", "enter" | "call", 0) => {
                if a["key"].as_str() == Some("classname") {
                    let e = a["e"].as_str().unwrap_or("").to_owned();
                    if let Some(i) = ent_index(&e).filter(|&i| i > 0) {
                        first_alloc.get_or_insert(i);
                    }
                    ents.push(CEnt { id: id_of(&e).to_owned(), class: a["val"].as_str().unwrap_or("").to_owned(), ..CEnt::default() });
                } else if let Some(x) = ents.last_mut() {
                    x.kv += 1;
                }
                last_spawn_exit = None;
            }
            ("dll.Spawn", "enter" | "call", 0) => {
                in_spawn = k == "enter";
                if let Some(x) = ents.last_mut() {
                    x.spawned = true;
                }
                if k == "call" {
                    last_spawn_exit = ents.last().map(|x| x.id.clone());
                }
            }
            ("dll.Spawn", "exit", 0) => {
                in_spawn = false;
                last_spawn_exit = ents.last().map(|x| x.id.clone());
            }
            ("eng.CreateNamedEntity" | "eng.CreateEntity", "exit" | "call", 1) if in_spawn => {
                let r = v["r"]["r"].as_str().or(v["r"].as_str()).unwrap_or("");
                if let Some(i) = ent_index(r) {
                    first_alloc.get_or_insert(i);
                }
                let class = r.split(':').nth(1).unwrap_or("").to_owned();
                if let Some(x) = ents.last_mut() {
                    x.inner.push(Inner::Create { class, id: id_of(r).to_owned() });
                }
            }
            ("eng.RemoveEntity", "enter" | "call", 1) if in_spawn => {
                if let Some(x) = ents.last_mut() {
                    x.inner.push(Inner::Remove { id: id_of(a["e"].as_str().unwrap_or("")).to_owned() });
                }
            }
            ("new.OnFreeEntPrivateData", "call", 0) => {
                // The engine freeing an entity on its own, right after its Spawn: a rejected spawn.
                let e = id_of(a["e"].as_str().unwrap_or("")).to_owned();
                if last_spawn_exit.as_deref() == Some(e.as_str()) {
                    if let Some(x) = ents.last_mut() {
                        x.rejected = true;
                    }
                }
            }
            _ => {}
        }
    }
    let max_clients = first_alloc.map_or(1, |i| i - 1);
    (ents, max_clients)
}

/// Replays the game library's decisions, entity by entity in lump order.
struct Replay {
    script: Vec<CEnt>,
    next: usize,
    current: Option<usize>,
    /// The native id of each lump entity, and of each entity created inside a Spawn, by its C id.
    native_of: HashMap<String, EntityId>,
    /// (C id, native id) of entities created inside Spawn, in order.
    inner_pairs: Vec<(String, EntityId)>,
    lump_pairs: Vec<(String, EntityId)>,
}

impl<'a> csrs_game::Game<Cx<'a, NativeStore>> for Replay {
    fn create(&mut self, _cx: &mut Cx<'a, NativeStore>, e: EntityId, classname: &str) -> bool {
        let i = self.next;
        self.next += 1;
        self.current = Some(i);
        if let Some(c) = self.script.get(i) {
            if c.class != classname {
                eprintln!("lump order differs at {i}: C {} native {classname}", c.class);
            }
            self.native_of.insert(c.id.clone(), e);
            self.lump_pairs.push((c.id.clone(), e));
            // A class the C game had no spawn function for never reaches Spawn.
            return c.spawned;
        }
        true
    }
    fn spawn(&mut self, cx: &mut Cx<'a, NativeStore>, e: EntityId) -> Spawned {
        let Some(c) = self.current.and_then(|i| self.script.get(i)).cloned() else { return Spawned::Keep };
        for step in &c.inner {
            match step {
                Inner::Create { class, id } => {
                    if let Ok(n) = cx.create() {
                        let s = cx.alloc_string(class);
                        if let Some(r) = cx.ent_mut(n) {
                            r.set_classname(s);
                        }
                        self.native_of.insert(id.clone(), n);
                        self.inner_pairs.push((id.clone(), n));
                    }
                }
                Inner::Remove { id } => {
                    let target = if *id == c.id { Some(e) } else { self.native_of.get(id).copied() };
                    if let Some(t) = target {
                        let _ = cx.remove(t);
                    }
                }
            }
        }
        if c.rejected {
            Spawned::Reject
        } else {
            Spawned::Keep
        }
    }
    fn player_move(&mut self, _cx: &mut Cx<'a, NativeStore>, _c: ClientId, _mv: &mut PlayerMoveState) {}
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| panic!("missing {k}"));
    let (script, max_clients) = read_log(&arg("--log"));
    let bsp = std::fs::read(arg("--bsp")).expect("bsp");
    let name = std::path::Path::new(&arg("--bsp")).file_stem().and_then(|s| s.to_str()).unwrap_or("map").to_owned();
    let mut e = Engine::new(NativeStore::new(1365), Settings { max_clients: max_clients as u8, ..Settings::default() }, 1);
    e.set_calllog(true);
    let mut g = Replay { script: script.clone(), next: 0, current: None, native_of: HashMap::new(), inner_pairs: Vec::new(), lump_pairs: Vec::new() };
    e.init(&mut g);
    e.load_map(&mut g, &name, &bsp).expect("load");

    // Key/value counts per lump entity, from the engine's own log.
    let mut native_kv: Vec<usize> = Vec::new();
    for l in &e.calllog().lines {
        if l.depth == 0 && l.name == "dll.create" {
            native_kv.push(0);
        } else if l.depth == 0 && l.name == "dll.KeyValue" {
            if let Some(x) = native_kv.last_mut() {
                *x += 1;
            }
        }
    }
    let fmt = |n: &EntityId| format!("{}.{}", n.index(), n.serial());
    let lump_equal = g.lump_pairs.iter().filter(|(c, n)| *c == fmt(n)).count();
    let inner_equal = g.inner_pairs.iter().filter(|(c, n)| *c == fmt(n)).count();
    let kv_equal = script.iter().zip(&native_kv).filter(|(c, n)| c.kv == **n).count();
    let removed_in_spawn = script.iter().filter(|c| c.inner.iter().any(|s| matches!(s, Inner::Remove { id } if *id == c.id))).count();
    let rejected = script.iter().filter(|c| c.rejected).count();
    println!("max_clients (inferred) {max_clients}");
    println!("lump entities: C {} native {}; same slot.serial {lump_equal}", script.len(), g.lump_pairs.len());
    println!("key/value counts equal: {kv_equal} of {}", script.len().min(native_kv.len()));
    println!("created inside Spawn: {}; same slot.serial {inner_equal}", g.inner_pairs.len());
    println!("removed themselves in Spawn: {removed_in_spawn}; rejected by Spawn: {rejected}");
    for (c, n) in g.lump_pairs.iter().chain(&g.inner_pairs).filter(|(c, n)| *c != fmt(n)).take(5) {
        println!("DIFF C {c} native {}", fmt(n));
    }
    for (i, (c, n)) in script.iter().zip(&native_kv).enumerate().filter(|(_, (c, n))| c.kv != **n).take(5) {
        println!("DIFF kv at {i} ({}): C {} native {n}", c.class, c.kv);
    }
    let ok = lump_equal == script.len() && g.lump_pairs.len() == script.len() && inner_equal == g.inner_pairs.len() && kv_equal == script.len();
    println!("{}", if ok { "shape: equal" } else { "shape: DIFFERENT" });
    if !ok {
        std::process::exit(1);
    }
}
