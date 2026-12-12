// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S4 (task 5b): a minimal native engine behind `csrs-game` (`docs/game-interface.md`, section 14).
//!
//! What it has, each ported from the Xash3D server with the file and lines named where it is done:
//! - **slots** with serials and the engine's reuse rule (`SV_AllocEdict`, `SV_FreeEdict`, `sv_game.c:990-1052`),
//!   serials kept across maps;
//! - the **store** (generic, decision G1), a string pool, and the model and sound precache tables;
//! - the **map load** from a real BSP's entity lump (`SV_SpawnEntities`, `SV_LoadFromFile`, `SV_ParseEdict`,
//!   `sv_game.c:4860-5150`) and activation with its settle frames (`SV_ActivateServer`, `sv_init.c:578`);
//! - the **physics frame** for `NONE`, `NOCLIP`, the toss family and `PUSH` (`sv_phys.c`), with think timing,
//!   touches, `Blocked`, `FL_KILLME`, and trigger touches through the area tree;
//! - **player commands** (`SV_RunCmd`, `sv_pmove.c:878-1003`) with the physent lists gathered from the area tree.
//!
//! What it does not have yet (5c): the scheduler and transport, client sign-on, PVS/PAS, network frames, cvars,
//! `FOLLOW`/`STEP`/`COMPOUND` physics. A frame is advanced by the host calling [`Engine::frame`].
//!
//! Rules it keeps: no `unsafe`, no C ABI (D21: no dependency on `csrs-abi`), no OS, no globals; the game is a
//! separate value passed into each call, never stored; an event is never called while another runs (checked in
//! debug builds); notifications of engine-initiated frees are delivered at top level, in order (R5).
#![forbid(unsafe_code)]

mod cx;
mod hash;
mod lump;
mod phys;
mod pmove;
mod resources;
mod view;

pub mod log;

use csrs_bsp::LoadOptions;
use csrs_game::{ClientId, EntFlags, EntityId, EntityStore, Game, ModelIndex, MoveSound, MoveType, MoveVars, Record, Solid, StrId, Vec3, XashRng};
use csrs_world::studio::{Bones, NoBones};
use csrs_world::{Map, ModelRef, PlayerHulls, SvWorld};

pub use cx::Cx;
pub use hash::Fnv;
pub use resources::{MemResources, NoResources, Resources};
pub use view::StoreView;

/// What the engine's C counterpart takes from cvars and the game info (5b: fixed values, cvars come in 5c).
#[derive(Clone, Debug)]
pub struct Settings {
    pub max_clients: u8,
    /// `GI->max_edicts`.
    pub max_edicts: usize,
    /// `sv.frametime` of a normal frame.
    pub frame_time: f64,
    /// `sv_gravity`, `sv_stopspeed`, `sv_friction`, `sv_maxvelocity` (`sv_main.c:86-98`).
    pub gravity: f32,
    pub stopspeed: f32,
    pub friction: f32,
    pub maxvelocity: f32,
    pub movevars: MoveVars,
    /// `host.features` bits the physics reads.
    pub features: csrs_world::consts::Features,
    /// `sv_novis` (`sv_main.c`): every fat set is full.
    pub novis: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            max_clients: 32,
            max_edicts: 1365,
            frame_time: 0.01,
            gravity: 800.0,
            stopspeed: 100.0,
            friction: 4.0,
            maxvelocity: 2000.0,
            movevars: MoveVars {
                gravity: 800.0,
                stopspeed: 100.0,
                maxspeed: 320.0,
                spectatormaxspeed: 500.0,
                accelerate: 10.0,
                airaccelerate: 10.0,
                wateraccelerate: 10.0,
                friction: 4.0,
                edgefriction: 2.0,
                waterfriction: 1.0,
                entgravity: 1.0,
                bounce: 1.0,
                stepsize: 18.0,
                maxvelocity: 2000.0,
                zmax: 4096.0,
                wave_height: 0.0,
                footsteps: true,
                rollangle: 0.0,
                rollspeed: 0.0,
            },
            features: csrs_world::consts::Features::default(),
            novis: false,
        }
    }
}

/// `sv.state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Dead,
    Loading,
    Active,
}

/// The engine's part of a slot (section 5: slot bookkeeping is the engine's alone).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    pub free: bool,
    pub serial: u32,
    /// `edict_t::freetime`, a float in C.
    pub freetime: f32,
    /// `edict_t::headnode`, `num_leafs`, `leafnums`: set at each link, kept across frees and map changes (the engine
    /// allocates its edicts once and clears only `v` when it reuses one), read and cached into by visibility tests.
    pub leafs: csrs_world::vis::Leafs,
}

/// A connected client (5b: what the command path needs).
#[derive(Clone, Debug, Default)]
pub struct Client {
    pub active: bool,
    pub name: String,
    /// `cl->timebase`: the client's own clock, advanced by its commands.
    pub timebase: f64,
    pub physinfo: String,
}

/// A sound a game or the movement code started, kept for the network frame (5c) and for tests.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundEvent {
    pub ent: EntityId,
    pub channel: i32,
    pub sample: String,
    pub volume: f32,
    pub attenuation: f32,
    pub flags: i32,
    pub pitch: i32,
}

/// The default sound list's water groups (`common/sounds.c:306-323`; no `scripts/sounds.lst` in the game data).
const PLAYER_WATER_ENTER: &[&str] = &["player/pl_wade1.wav"];
const PLAYER_WATER_EXIT: &[&str] = &["player/pl_wade2.wav"];

#[derive(Debug, Default)]
pub(crate) struct Strings {
    pool: Vec<String>,
}

impl Strings {
    fn clear(&mut self) {
        self.pool.clear();
        self.pool.push(String::new());
    }
    pub(crate) fn alloc(&mut self, s: &str) -> StrId {
        if s.is_empty() {
            return StrId::EMPTY;
        }
        self.pool.push(s.to_owned());
        StrId((self.pool.len() - 1) as u32)
    }
    pub(crate) fn get(&self, id: StrId) -> &str {
        self.pool.get(id.0 as usize).map_or("", String::as_str)
    }
}

pub struct Engine<S: EntityStore> {
    pub(crate) store: S,
    pub(crate) slots: Vec<Slot>,
    /// `svgame.numEntities`: slots in play (in use or free) this map.
    pub(crate) num_entities: usize,
    pub(crate) settings: Settings,
    pub(crate) world: Option<SvWorld>,
    pub(crate) map_name: String,
    pub(crate) strings: Strings,
    /// `sv.model_precache`; index 0 is empty.
    pub(crate) models: Vec<String>,
    pub(crate) model_refs: Vec<Option<ModelRef>>,
    pub(crate) sounds: Vec<String>,
    pub(crate) time: f64,
    pub(crate) frametime: f64,
    /// `svgame.globals->time` and `->frametime`: what the game reads as its clock ([`csrs_game::Context::time`]).
    pub(crate) globals_time: f64,
    pub(crate) globals_frametime: f64,
    /// `svgame.pmove->onground` as the last command left it (single player keeps it, `SV_SetupPMove`).
    pub(crate) last_onground: i32,
    pub(crate) state: State,
    pub(crate) framecount: u64,
    pub(crate) rng: XashRng,
    pub(crate) freed: Vec<EntityId>,
    pub(crate) sound_out: Vec<SoundEvent>,
    pub(crate) move_sounds: Vec<MoveSound>,
    pub(crate) messages: Vec<String>,
    pub(crate) calllog: log::CallLog,
    pub(crate) in_event: bool,
    pub(crate) touch_semaphore: bool,
    pub(crate) clients: Vec<Client>,
    pub(crate) world_errors: Vec<String>,
    pub(crate) force_retouch: f32,
    pub(crate) bones: Box<dyn Bones>,
    pub(crate) hulls: PlayerHulls,
    pub(crate) materials: Option<Vec<u8>>,
    pub(crate) resources: Box<dyn Resources>,
    /// Studio models the host built in memory, found by name at precache (tests).
    pub(crate) preloaded: Vec<(String, csrs_world::studio::StudioModel)>,
}

impl<S: EntityStore> core::fmt::Debug for Engine<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Engine").field("map", &self.map_name).field("time", &self.time).field("num_entities", &self.num_entities).finish_non_exhaustive()
    }
}

/// `host.player_mins`/`player_maxs` before the game's `GetHullBounds` (`host.c`).
const DEFAULT_HULLS: PlayerHulls = PlayerHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 18.0], [0.0; 3], [32.0, 32.0, 32.0]],
};

/// Why a map could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    Bsp(csrs_bsp::Error),
    /// `Host_Error` while parsing the entity lump.
    Lump(String),
    /// `SV_AllocEdict` past `max_edicts`.
    Full,
}

impl core::fmt::Display for LoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            LoadError::Bsp(e) => write!(f, "map: {e:?}"),
            LoadError::Lump(e) => write!(f, "entity lump: {e}"),
            LoadError::Full => write!(f, "no free edicts"),
        }
    }
}

impl std::error::Error for LoadError {}

impl<S: EntityStore> Engine<S> {
    /// A server with no map. `seed` is the random generator's (decision G7).
    pub fn new(store: S, settings: Settings, seed: i32) -> Self {
        let mut strings = Strings::default();
        strings.clear();
        let clients = vec![Client::default(); usize::from(settings.max_clients)];
        Engine {
            store,
            slots: Vec::new(),
            num_entities: 0,
            settings,
            world: None,
            map_name: String::new(),
            strings,
            models: vec![String::new()],
            model_refs: vec![None],
            sounds: vec![String::new()],
            time: 0.0,
            frametime: 0.0,
            globals_time: 0.0,
            globals_frametime: 0.0,
            last_onground: 0,
            state: State::Dead,
            framecount: 0,
            rng: XashRng::new(seed),
            freed: Vec::new(),
            sound_out: Vec::new(),
            move_sounds: Vec::new(),
            messages: Vec::new(),
            calllog: log::CallLog::default(),
            in_event: false,
            touch_semaphore: false,
            clients,
            world_errors: Vec::new(),
            force_retouch: 0.0,
            bones: Box::new(NoBones),
            hulls: DEFAULT_HULLS,
            materials: None,
            resources: Box::new(NoResources),
            preloaded: Vec::new(),
        }
    }

    // ---- read access for hosts and tests ----

    pub fn store(&self) -> &S {
        &self.store
    }
    pub fn slots(&self) -> &[Slot] {
        &self.slots[..self.num_entities.min(self.slots.len())]
    }
    pub fn time(&self) -> f64 {
        self.time
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn rng(&self) -> &XashRng {
        &self.rng
    }
    pub fn string(&self, s: StrId) -> &str {
        self.strings.get(s)
    }
    pub fn models(&self) -> &[String] {
        &self.models
    }
    pub fn sounds(&self) -> &[String] {
        &self.sounds
    }
    pub fn messages(&self) -> &[String] {
        &self.messages
    }
    pub fn world_errors(&self) -> &[String] {
        &self.world_errors
    }
    pub fn sound_events(&self) -> &[SoundEvent] {
        &self.sound_out
    }
    pub fn world(&self) -> Option<&SvWorld> {
        self.world.as_ref()
    }
    pub fn calllog(&self) -> &log::CallLog {
        &self.calllog
    }
    /// Turns the structural call log on or off.
    pub fn set_calllog(&mut self, on: bool) {
        self.calllog.enabled = on;
    }
    /// The game's bone setup for hitbox traces (a stateless object, decision G3).
    pub fn set_bones(&mut self, b: Box<dyn Bones>) {
        self.bones = b;
    }
    /// Where the engine's files come from. `sound/materials.txt` (the movement code's texture types) is read here.
    pub fn set_resources(&mut self, r: Box<dyn Resources>) {
        self.materials = r.load("sound/materials.txt");
        self.resources = r;
    }
    /// A studio model built in memory, used when a game precaches `name` (tests, synthetic models).
    pub fn preload_studio(&mut self, name: &str, m: csrs_world::studio::StudioModel) {
        self.preloaded.push((name.to_owned(), m));
    }
    pub fn hulls(&self) -> &PlayerHulls {
        &self.hulls
    }
    /// The live handle at a slot.
    pub fn entity_at(&self, index: u16) -> Option<EntityId> {
        let i = usize::from(index);
        (i < self.num_entities).then(|| self.slots.get(i)).flatten().filter(|s| !s.free).map(|s| EntityId::new(index, s.serial))
    }
    pub fn resolve(&self, e: EntityId) -> Option<usize> {
        let i = usize::from(e.index());
        let s = self.slots.get(i)?;
        (i < self.num_entities && !s.free && s.serial == e.serial()).then_some(i)
    }
    pub(crate) fn id_of(&self, i: usize) -> EntityId {
        EntityId::new(i as u16, self.slots[i].serial)
    }
    pub(crate) fn rec(&self, i: usize) -> &S::Rec {
        self.store.get(i).expect("slot without a record")
    }
    pub(crate) fn rec_mut(&mut self, i: usize) -> &mut S::Rec {
        self.store.get_mut(i).expect("slot without a record")
    }
    pub(crate) fn in_use(&self, i: usize) -> bool {
        i < self.num_entities && self.slots.get(i).is_some_and(|s| !s.free)
    }
    pub(crate) fn class_of(&self, i: usize) -> Option<String> {
        let c = self.strings.get(self.rec(i).classname());
        (!c.is_empty()).then(|| c.to_owned())
    }
    pub(crate) fn note_world_error(&mut self, what: &str, e: &csrs_world::Error) {
        if self.world_errors.len() < 100 {
            self.world_errors.push(format!("{what}: {e:?}"));
        }
    }

    // ---- calling the game ----

    /// One game event, with the re-entry check (G3) and the call log. Pending free notifications go first (R5).
    pub(crate) fn event<G, R>(&mut self, game: &mut G, name: &'static str, ent: Option<usize>, f: impl FnOnce(&mut G, &mut Cx<'_, S>) -> R) -> R
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.deliver_freed(game);
        self.raw_event(game, name, ent, f)
    }

    fn raw_event<G, R>(&mut self, game: &mut G, name: &'static str, ent: Option<usize>, f: impl FnOnce(&mut G, &mut Cx<'_, S>) -> R) -> R
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        debug_assert!(!self.in_event, "re-entry into the game during an event ({name})");
        let id = ent.filter(|&i| self.in_use(i)).map(|i| self.id_of(i));
        let class = ent.filter(|&i| self.in_use(i)).and_then(|i| self.class_of(i));
        self.calllog.push(name, id, class, self.time);
        self.calllog.depth += 1;
        self.in_event = true;
        let r = f(game, &mut Cx::new(self));
        self.in_event = false;
        self.calllog.depth -= 1;
        r
    }

    /// Delivers the queued `entity_freed` notifications, oldest first.
    pub(crate) fn deliver_freed<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        while !self.freed.is_empty() {
            let old = self.freed.remove(0);
            self.raw_event(game, "dll.entity_freed", None, |g, cx| g.entity_freed(cx, old));
        }
    }

    // ---- slots ----

    /// `SV_AllocEdict` (`sv_game.c:1027-1052`).
    pub(crate) fn alloc_edict(&mut self) -> Option<usize> {
        let first = usize::from(self.settings.max_clients) + 1;
        for i in first..self.num_entities {
            let s = self.slots[i];
            if s.free && (s.freetime < 2.0 || (self.time - f64::from(s.freetime)) > 0.5) {
                self.init_edict(i);
                return Some(i);
            }
        }
        let i = self.num_entities.max(first);
        if i >= self.settings.max_edicts.min(self.store.capacity()) {
            return None;
        }
        self.num_entities = i + 1;
        self.ensure_slots(i + 1);
        self.init_edict(i);
        Some(i)
    }

    fn ensure_slots(&mut self, n: usize) {
        if self.store.len() < n {
            self.store.grow_to(n);
        }
        if self.slots.len() < n {
            self.slots.resize(n, Slot { free: true, ..Slot::default() });
        }
    }

    /// `SV_InitEdict` (`sv_game.c:969-982`): the slot in use, its record cleared. The serial is kept.
    pub(crate) fn init_edict(&mut self, i: usize) {
        self.rec_mut(i).reset();
        self.slots[i].free = false;
    }

    /// `SV_FreeEdict` (`sv_game.c:990-1018`): unlink, bump the serial, clear the fields C clears. `notify`: the
    /// engine freed it on its own, so the game hears of it (`entity_freed`) at the next top-level point.
    pub(crate) fn free_edict(&mut self, i: usize, notify: bool) {
        if self.slots[i].free {
            return;
        }
        let old = self.id_of(i);
        if let Some(w) = self.world.as_mut() {
            w.unlink(i as u32);
        }
        self.calllog.push("eng.free", Some(old), self.class_of(i), self.time);
        let s = &mut self.slots[i];
        s.freetime = self.time as f32;
        s.serial = s.serial.wrapping_add(1);
        s.free = true;
        let r = self.store.get_mut(i).expect("slot without a record");
        r.set_solid(Solid::NOT);
        r.set_flags(EntFlags(0));
        r.set_model_name(StrId::EMPTY);
        r.set_takedamage(0.0);
        r.set_modelindex(ModelIndex::NONE);
        r.set_nextthink(-1.0);
        r.set_frame(0.0);
        r.set_gravity(0.0);
        r.set_skin(0);
        r.set_angles([0.0; 3]);
        r.set_origin([0.0; 3]);
        if notify {
            self.freed.push(old);
        }
    }

    /// The model a record's `modelindex` names (`SV_ModelHandle`).
    pub(crate) fn model_of(&self, i: usize) -> Option<ModelRef> {
        self.model_refs.get(usize::from(self.rec(i).modelindex().0)).copied().flatten()
    }

    // ---- linking (SV_LinkEdict, sv_world.c:625-693) ----

    /// The abs box from the record's rule (hook data, at the moment C calls `SetAbsBox`), then the area link.
    /// Trigger touches are run by the caller that has the game ([`Engine::link_touch`]).
    pub(crate) fn link_no_touch(&mut self, i: usize) {
        let Some(w) = self.world.as_mut() else { return };
        w.unlink(i as u32);
        if i == 0 || !self.in_use(i) {
            return;
        }
        let r = self.store.get_mut(i).expect("slot without a record");
        let (lo, hi) = r.abs_box_rule().compute(r.solid(), r.origin(), r.angles(), r.mins(), r.maxs());
        r.set_absmin(lo);
        r.set_absmax(hi);
        // PVS leafs (`sv_world.c:638-659`): a FOLLOW entity with a valid aiment takes the aiment's state whole.
        let r = self.rec(i);
        let has_model = r.modelindex() != csrs_game::ModelIndex::NONE;
        let follow = if r.movetype() == csrs_game::MoveType::FOLLOW {
            r.aiment().and_then(|a| self.resolve(a)).map(|a| self.slots[a].leafs)
        } else {
            None
        };
        let mut leafs = self.slots[i].leafs;
        if let Some(w) = self.world.as_ref() {
            if let Err(e) = w.link_leafs(&mut leafs, lo, hi, has_model, follow.as_ref()) {
                self.world_errors.push(format!("link leafs of entity {i}: {e}"));
            }
        }
        self.slots[i].leafs = leafs;
        let body = view::body_of(self, i);
        if let Some(w) = self.world.as_mut() {
            w.link(i as u32, body.as_ref());
        }
    }

    /// `SV_LinkEdict(ent, true)`: link, then touch the triggers it overlaps, unless a touch walk is running.
    pub(crate) fn link_touch<G>(&mut self, game: &mut G, i: usize)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.link_no_touch(i);
        if i == 0 || !self.in_use(i) || self.touch_semaphore {
            return;
        }
        self.touch_semaphore = true;
        phys::touch_links(self, game, i, 0);
        self.touch_semaphore = false;
    }

    // ---- the server's life ----

    /// `GameInit` and `GetHullBounds` (once per server, before the first map).
    pub fn init<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.event(game, "dll.GameInit", None, |g, cx| g.init(cx));
        for h in 0..4 {
            if let Some((mins, maxs)) = game.hull_bounds(h) {
                self.hulls.mins[h] = mins;
                self.hulls.maxs[h] = maxs;
            }
        }
    }

    /// Loads a map and spawns its entities (`SV_SpawnServer` + `SV_SpawnEntities`), then activates it
    /// (`SV_ActivateServer`). A map already running is deactivated first.
    pub fn load_map<G>(&mut self, game: &mut G, name: &str, bsp: &[u8]) -> Result<(), LoadError>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.deactivate(game);
        let hulls = csrs_bsp::PlayerHulls { mins: self.hulls.mins, maxs: self.hulls.maxs };
        let loaded = csrs_bsp::load(bsp, &LoadOptions { world: true, hulls, entities: None }).map_err(LoadError::Bsp)?;
        let lump = loaded.entity_text().to_vec();
        let nsub = loaded.models.len();
        let mut world = SvWorld::new(Map::new(loaded));
        world.features = self.settings.features;
        if self.settings.max_clients > 1 {
            world.build_pas();
        }
        self.world = Some(world);
        self.map_name = name.to_owned();
        self.time = 1.0;
        self.frametime = 0.0;
        self.state = State::Loading;
        self.strings.clear();
        self.models = vec![String::new(), format!("maps/{name}.bsp")];
        self.model_refs = vec![None, Some(ModelRef::Brush(0))];
        for i in 1..nsub {
            self.models.push(format!("*{i}"));
            self.model_refs.push(Some(ModelRef::Brush(i)));
        }
        self.sounds = vec![String::new()];
        // The world and the client slots.
        let nclients = usize::from(self.settings.max_clients);
        self.ensure_slots(nclients + 1);
        self.num_entities = nclients + 1;
        for i in 1..=nclients {
            self.init_edict(i);
        }
        for c in &mut self.clients {
            c.active = false;
        }
        if self.slots[0].free {
            self.init_edict(0);
        }
        let world_name = self.strings.alloc(&self.models[1].clone());
        let r = self.rec_mut(0);
        r.set_model_name(world_name);
        r.set_modelindex(ModelIndex::WORLD);
        r.set_solid(Solid::BSP);
        r.set_movetype(MoveType::PUSH);
        self.globals_time = self.time;
        lump::load_entities(self, game, &lump)?;
        let r = self.rec_mut(0);
        r.set_origin([0.0; 3]);
        r.set_angles([0.0; 3]);
        self.activate(game);
        Ok(())
    }

    /// `SV_ActivateServer` (`sv_init.c:578-640`): free what asked to be freed, `ServerActivate`, then the settle
    /// frames (8 of 0.1 s with more than one client, 2 otherwise) without advancing the time, then active.
    fn activate<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let first = usize::from(self.settings.max_clients) + 1;
        for i in first..self.num_entities {
            if self.in_use(i) && self.rec(i).flags().contains(EntFlags::KILLME) {
                self.free_edict(i, true);
            }
        }
        while self.num_entities > first && self.slots[self.num_entities - 1].free {
            self.num_entities -= 1;
        }
        let maxc = self.settings.max_clients;
        self.globals_time = self.time;
        self.event(game, "dll.ServerActivate", None, |g, cx| g.activate(cx, maxc));
        let frames = if maxc <= 1 { 2 } else { 8 };
        self.frametime = 0.1;
        for _ in 0..frames {
            phys::physics(self, game);
        }
        self.state = State::Active;
        self.deliver_freed(game);
    }

    /// `SV_DeactivateServer` (`sv_init.c:686-718`): `ServerDeactivate`, then every slot freed (the world and the
    /// clients too), serials bumped, so no handle of this map resolves in the next.
    pub fn deactivate<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        if self.state == State::Dead {
            return;
        }
        self.globals_time = self.time;
        self.event(game, "dll.ServerDeactivate", None, |g, cx| g.deactivate(cx));
        self.state = State::Dead;
        for i in 0..self.num_entities {
            if !self.slots[i].free {
                self.free_edict(i, true);
            }
        }
        self.deliver_freed(game);
        self.num_entities = usize::from(self.settings.max_clients) + 1;
        self.world = None;
    }

    /// One server frame with no commands.
    pub fn frame<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.frame_with(game, &[]);
    }

    /// One server frame in the C order (`SV_Frame`, `sv_main.c:740-800`): the frame length published to the game,
    /// the clients' commands (`SV_ReadPackets` → `SV_RunCmd`), `SV_Physics` (`sv_phys.c:1780-1825`), then the
    /// time advances. Each command is `(client, command, random seed)`.
    pub fn frame_with<G>(&mut self, game: &mut G, cmds: &[(ClientId, csrs_game::UserCmd, u32)])
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        if self.state != State::Active {
            return;
        }
        self.frametime = self.settings.frame_time;
        self.globals_frametime = self.frametime;
        for (c, cmd, seed) in cmds {
            pmove::run_cmd(self, game, *c, cmd, *seed);
            self.deliver_freed(game);
        }
        phys::physics(self, game);
        self.time += self.frametime;
        self.deliver_freed(game);
    }

    /// A client joins: `ClientConnect`, then `ClientPutInServer` (5b: no sign-on, the transport comes in 5c).
    pub fn connect<G>(&mut self, game: &mut G, c: ClientId, name: &str) -> Result<EntityId, String>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let i = c.entity_index() as usize;
        if usize::from(c.0) >= self.clients.len() || self.state != State::Active {
            return Err("no such client slot, or no map".into());
        }
        if self.slots[i].free {
            self.init_edict(i);
        }
        self.event(game, "dll.ClientConnect", Some(i), |g, cx| g.client_connect(cx, c, name))?;
        let cl = &mut self.clients[usize::from(c.0)];
        cl.active = true;
        cl.name = name.to_owned();
        cl.timebase = self.time;
        // `SV_PutClientInServer` (`sv_client.c:1340-1360`): the edict cleared again, then the game told.
        self.init_edict(i);
        self.globals_time = self.time;
        self.event(game, "dll.ClientPutInServer", Some(i), |g, cx| g.client_put_in_server(cx, c));
        Ok(self.id_of(i))
    }


    /// `SoundList_GetRandom` + `SV_StartSound` for the water transition sounds (one draw even for a single entry).
    pub(crate) fn water_sound(&mut self, i: usize, enter: bool) {
        let list = if enter { PLAYER_WATER_ENTER } else { PLAYER_WATER_EXIT };
        let k = self.rng.random_long(0, list.len() as i32 - 1);
        if let Some(s) = list.get(k as usize) {
            let ent = self.id_of(i);
            self.sound_out.push(SoundEvent { ent, channel: 0, sample: (*s).to_owned(), volume: 1.0, attenuation: 0.8, flags: 0, pitch: 100 });
        }
    }
}

/// Converts a world trace into the game's, with handles at the slots' current serials.
pub(crate) fn trace_result<S: EntityStore>(e: &Engine<S>, t: &csrs_world::Trace) -> csrs_game::TraceResult {
    csrs_game::TraceResult {
        all_solid: t.allsolid,
        start_solid: t.startsolid,
        in_open: t.inopen,
        in_water: t.inwater,
        fraction: t.fraction,
        end: t.endpos,
        plane_normal: t.plane.normal,
        plane_dist: t.plane.dist,
        hit: t.ent.and_then(|i| e.entity_at(i as u16)),
        hitgroup: t.hitgroup,
    }
}

pub(crate) fn vec_ma(a: Vec3, s: f32, b: Vec3) -> Vec3 {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}

pub(crate) fn is_null(v: Vec3) -> bool {
    v[0] == 0.0 && v[1] == 0.0 && v[2] == 0.0
}
