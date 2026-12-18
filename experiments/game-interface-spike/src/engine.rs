// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine core of the spike: slots with serials and the engine's reuse rule, the services the game calls
//! ([`Cx`]), and a physics frame that thinks in slot order. Generic over the store: the same code serves both games.

use crate::{EntityId, EntityStore, Game, Hooks, Record, Vec3};

/// Engine-owned bookkeeping per slot (not entity fields).
#[derive(Clone, Copy, Debug, Default)]
pub struct Slot {
    pub free: bool,
    pub serial: u32,
    pub freetime: f64,
    pub linked: bool,
}

/// What the engine did, in order, with nesting depth: the spike's call log.
pub type Log = Vec<(usize, String)>;

/// The services a game callback may use. Holds the store mutably; the game's own state is not in here.
pub struct Cx<'a, S: EntityStore, H: Hooks<S>> {
    store: &'a mut S,
    slots: &'a mut Vec<Slot>,
    hooks: &'a H,
    pub time: f64,
    /// Slots below this are never handed out by `create` (world and players).
    pub reserved: u32,
    pub log: &'a mut Log,
    pub depth: usize,
}

impl<'a, S: EntityStore, H: Hooks<S>> Cx<'a, S, H> {
    fn note(&mut self, s: String) {
        self.log.push((self.depth, s));
    }

    /// The handle of a slot in use; `None` for a free or missing slot.
    pub fn id(&self, i: u32) -> Option<EntityId> {
        let s = self.slots.get(i as usize)?;
        (!s.free).then_some(EntityId { index: i, serial: s.serial })
    }

    /// The slot of a live handle; `None` when the handle is stale (freed, or freed and reused).
    pub fn resolve(&self, e: EntityId) -> Option<u32> {
        let s = self.slots.get(e.index as usize)?;
        (!s.free && s.serial == e.serial).then_some(e.index)
    }

    pub fn ent(&self, e: EntityId) -> Option<&S::Rec> {
        let i = self.resolve(e)?;
        Some(self.store.rec(i))
    }

    pub fn ent_mut(&mut self, e: EntityId) -> Option<&mut S::Rec> {
        let i = self.resolve(e)?;
        Some(self.store.rec_mut(i))
    }

    /// `SV_AllocEdict`: the first free slot past the reserved ones whose free time is under 2 s or older than 0.5 s,
    /// else a new slot.
    pub fn create(&mut self) -> Option<EntityId> {
        let n = self.store.len() as u32;
        let mut found = None;
        for i in self.reserved..n {
            let s = self.slots[i as usize];
            if s.free && (s.freetime < 2.0 || self.time - s.freetime > 0.5) {
                found = Some(i);
                break;
            }
        }
        let i = match found {
            Some(i) => i,
            None => {
                if !self.store.grow() {
                    return None;
                }
                self.slots.push(Slot { free: true, ..Slot::default() });
                n
            }
        };
        self.store.rec_mut(i).clear();
        self.slots[i as usize].free = false;
        let id = EntityId { index: i, serial: self.slots[i as usize].serial };
        self.note(format!("create {}.{}", id.index, id.serial));
        Some(id)
    }

    /// `pfnSetOrigin`: writes the field, then relinks (which calls the game's abs box hook, re-entering the game).
    pub fn set_origin(&mut self, e: EntityId, v: Vec3) {
        let Some(i) = self.resolve(e) else { return };
        self.store.rec_mut(i).set_origin(v);
        self.note(format!("set_origin {i}"));
        self.link(i);
    }

    pub fn set_size(&mut self, e: EntityId, mins: Vec3, maxs: Vec3) {
        let Some(i) = self.resolve(e) else { return };
        self.store.rec_mut(i).set_size(mins, maxs);
        self.note(format!("set_size {i}"));
        self.link(i);
    }

    /// `SV_LinkEdict` without the area tree: the abs box comes from the game. A record reference held across this
    /// call would not compile: `abs_box` needs the store mutably.
    fn link(&mut self, i: u32) {
        self.depth += 1;
        self.note(format!("abs_box {i}"));
        self.hooks.abs_box(self.store, i);
        self.depth -= 1;
        self.slots[i as usize].linked = true;
    }

    /// `pfnRemoveEntity` / `SV_FreeEdict`: unlink, tell the game (re-entry), bump the serial, clear.
    pub fn remove(&mut self, e: EntityId) {
        let Some(i) = self.resolve(e) else { return };
        if i < self.reserved {
            return;
        }
        self.note(format!("remove {i}"));
        self.slots[i as usize].linked = false;
        self.depth += 1;
        self.note(format!("on_free {i}"));
        self.hooks.on_free(self.store, i);
        self.depth -= 1;
        let s = &mut self.slots[i as usize];
        s.free = true;
        s.freetime = self.time;
        s.serial = s.serial.wrapping_add(1);
        self.store.rec_mut(i).clear();
    }
}

/// The server: owns the store, slots, hooks and the clock, and drives a game it does not own.
pub struct Server<S: EntityStore, H: Hooks<S>> {
    pub store: S,
    pub slots: Vec<Slot>,
    pub hooks: H,
    pub time: f64,
    pub reserved: u32,
    pub log: Log,
}

impl<S: EntityStore, H: Hooks<S>> Server<S, H> {
    pub fn new(store: S, hooks: H, reserved: u32) -> Self {
        let mut s = Server { store, slots: Vec::new(), hooks, time: 0.0, reserved, log: Vec::new() };
        for _ in 0..reserved {
            assert!(s.store.grow());
            s.slots.push(Slot::default());
        }
        s
    }

    /// Borrows the engine's parts for one game call. The game itself is a separate argument everywhere, so the
    /// engine never needs a reference to it while the game runs.
    pub fn cx(&mut self) -> Cx<'_, S, H> {
        Cx {
            store: &mut self.store,
            slots: &mut self.slots,
            hooks: &self.hooks,
            time: self.time,
            reserved: self.reserved,
            log: &mut self.log,
            depth: 0,
        }
    }

    /// Creates and spawns one entity (the map load's `KeyValue`... `Spawn` without key/values).
    pub fn spawn<G: Game<S, H>>(&mut self, game: &mut G) -> Option<EntityId> {
        let mut cx = self.cx();
        let e = cx.create()?;
        cx.depth = 0;
        cx.note(format!("spawn {}", e.index));
        cx.depth = 1;
        game.spawn(&mut cx, e);
        Some(e)
    }

    /// One physics frame: thinks in slot order. The slot count is read again on every step, so an entity created
    /// during the frame runs in the same frame (`SV_Physics` tests `i < numEntities` on each step).
    pub fn frame<G: Game<S, H>>(&mut self, game: &mut G, dt: f64) {
        self.time += dt;
        let mut i = self.reserved;
        while (i as usize) < self.store.len() {
            let due = {
                let s = self.slots[i as usize];
                let t = self.store.rec(i).nextthink();
                !s.free && t > 0.0 && f64::from(t) <= self.time
            };
            if due {
                let serial = self.slots[i as usize].serial;
                self.store.rec_mut(i).set_nextthink(0.0);
                let mut cx = self.cx();
                cx.note(format!("think {i}"));
                cx.depth = 1;
                game.think(&mut cx, EntityId { index: i, serial });
            }
            i += 1;
        }
    }
}
