// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine services: what a game may ask during a callback (`docs/game-interface.md`, section 8).
//!
//! `Context` is a trait so this crate need not know the engine (`csrs-engine` depends on `csrs-game`, never the
//! reverse): `csrs-engine`'s `Cx` implements it, and a game is generic over it. Every service that can link,
//! relink, free or run engine physics takes `&mut self`, so a record reference obtained with [`Context::ent`] or
//! [`Context::ent_mut`] cannot be held across it (rule R1, enforced by the borrow checker). No service ever calls a
//! game event (rule R2).

use crate::id::{ClientId, EntityId};
use crate::movement::MoveWorld;
use crate::record::EntityStore;
use crate::types::{HullKind, IgnoreMonsters, ModelIndex, SoundIndex, StrId, Vec3};
pub use csrs_world::vis::{SetKind, VisSet, Visibility};

/// The record type of a context's store.
pub type Rec<C> = <<C as Context>::Store as EntityStore>::Rec;

/// A trace as the game sees it: `hit` is a handle (with the slot's current serial), not an edict number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TraceResult {
    pub all_solid: bool,
    pub start_solid: bool,
    pub in_open: bool,
    pub in_water: bool,
    pub fraction: f32,
    pub end: Vec3,
    pub plane_normal: Vec3,
    pub plane_dist: f32,
    pub hit: Option<EntityId>,
    pub hitgroup: i32,
}

/// `TraceLine`/`TraceHull` options: `fNoMonsters`, the skipped entity, and `globals->trace_flags`, of which the
/// engine reads only `FTRACE_SIMPLEBOX` (`sv_world.c:296`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TraceOptions {
    pub ignore: IgnoreMonsters,
    pub skip: Option<EntityId>,
    pub simple_box: bool,
}

/// Why the engine refused a service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// `SV_AllocEdict` at `max_edicts` (the C engine stops the server: `Host_Error`).
    NoFreeEdicts,
    /// The handle does not resolve (freed, or reused since it was made).
    Stale(EntityId),
    /// The world and the client slots are never removed (`pfnRemoveEntity`, `sv_game.c:1774-1789`).
    Protected(EntityId),
    /// Precaching outside the load phase (`PF_precache_*_I`: "only during spawn").
    NotLoading,
    /// The resource table is full.
    TableFull,
}

impl core::fmt::Display for EngineError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            EngineError::NoFreeEdicts => write!(f, "no free edicts"),
            EngineError::Stale(e) => write!(f, "stale entity handle {e}"),
            EngineError::Protected(e) => write!(f, "entity {e} cannot be removed"),
            EngineError::NotLoading => write!(f, "precache outside the load phase"),
            EngineError::TableFull => write!(f, "resource table full"),
        }
    }
}

impl std::error::Error for EngineError {}

pub trait Context {
    type Store: EntityStore;

    // ---- entities ----
    /// Whether a handle names a slot in use with the same serial.
    fn resolve(&self, e: EntityId) -> bool;
    /// The record behind a live handle; `None` for a stale one (never another entity's record).
    fn ent(&self, e: EntityId) -> Option<&Rec<Self>>;
    fn ent_mut(&mut self, e: EntityId) -> Option<&mut Rec<Self>>;
    /// The world (slot 0).
    fn world(&self) -> EntityId;
    /// A client's player entity.
    fn client_entity(&self, c: ClientId) -> Option<EntityId>;
    /// The live entity at a slot, if any (for indices that come from the protocol or the game's own tables).
    fn entity_at(&self, index: u16) -> Option<EntityId>;
    /// `SV_AllocEdict`: a cleared slot, by the engine's reuse rule. The game then gives it a class and fields.
    fn create(&mut self) -> Result<EntityId, EngineError>;
    /// `pfnRemoveEntity`: frees at once (unlink, serial bump, clear). The game tidies its own objects itself; it
    /// gets no `entity_freed` for a removal it asked for.
    fn remove(&mut self, e: EntityId) -> Result<(), EngineError>;
    /// `pfnSetOrigin`: write `origin`, then relink (without touching triggers).
    fn set_origin(&mut self, e: EntityId, origin: Vec3);
    /// `pfnSetSize`: write `mins`, `maxs`, `size` (refused when backwards), then relink.
    fn set_size(&mut self, e: EntityId, mins: Vec3, maxs: Vec3);
    /// `SV_SetModel`: the model's name and index, and the size from a brush model's bounds (zero for studio
    /// models), then relink. The model must be precached.
    fn set_model(&mut self, e: EntityId, name: &str) -> Result<(), EngineError>;
    /// Relink after direct field writes (`SV_LinkEdict(e, false)`): recomputes the abs box from the record's
    /// [`AbsBoxRule`](crate::AbsBoxRule) and moves the area link (rule F1). Never touches triggers: a service
    /// never calls a game event (rule R2); trigger touches happen only in the engine's own physics and commands.
    fn link(&mut self, e: EntityId);
    /// The next live entity after `after` in slot order (`None`: from the start).
    fn next_entity(&self, after: Option<EntityId>) -> Option<EntityId>;
    /// `FindEntityByString(…, "targetname", name)`.
    fn find_by_targetname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId>;
    /// `FindEntityByString(…, "classname", name)`.
    fn find_by_classname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId>;

    // ---- strings ----
    /// `ALLOC_STRING`.
    fn alloc_string(&mut self, s: &str) -> StrId;
    fn string(&self, s: StrId) -> &str;

    // ---- collision ----
    /// `TraceLine`.
    fn trace_line(&mut self, from: Vec3, to: Vec3, o: TraceOptions) -> TraceResult;
    /// `TraceHull`.
    fn trace_hull(&mut self, from: Vec3, to: Vec3, hull: HullKind, o: TraceOptions) -> TraceResult;
    /// `PointContents`.
    fn point_contents(&self, p: Vec3) -> i32;

    // ---- visibility (`pfnSetFatPVS`, `pfnSetFatPAS`, `pfnCheckVisibility`; S4 task 5c) ----

    /// The fat PVS or PAS around `org`: every cluster within 8 units of it, or of those clusters' audible set. Its
    /// own value, not a shared buffer. Full when the map has no visibility, `org` is outside every cluster, `sv_novis`
    /// is set, or (PAS) the server has one client slot.
    fn fat_set(&self, org: Vec3, kind: SetKind) -> VisSet;
    /// Whether an entity in use is potentially visible from a set (`None`: no set, always visible). A beam
    /// (`FL_CUSTOMENTITY`) owned by a client is tested as its owner. Takes the context mutably: an entity linked
    /// through its headnode caches the leaf it was found by, as the engine does. A stale handle is hidden.
    fn check_visibility(&mut self, e: EntityId, set: Option<&VisSet>) -> Visibility;

    // ---- resources ----
    /// `PrecacheModel` (load phase only). Index 1 is the world, `2..` the map's inline models, then precached ones.
    fn precache_model(&mut self, path: &str) -> Result<ModelIndex, EngineError>;
    fn precache_sound(&mut self, path: &str) -> Result<SoundIndex, EngineError>;
    fn model_index(&self, path: &str) -> Option<ModelIndex>;

    // ---- sound ----
    /// `EmitSound`: queued for the network frame (the transport comes in 5c).
    #[allow(clippy::too_many_arguments)]
    fn emit_sound(&mut self, e: EntityId, channel: i32, sample: &str, volume: f32, attenuation: f32, flags: i32, pitch: i32);

    // ---- time and randomness ----
    /// The game's clock, `globals->time`: the engine sets it exactly where the C engine does (`sv.time` at frame
    /// start, load, activation and touches; the clamped think time before `Think`; the client's `timebase` around
    /// its command), and leaves it alone elsewhere, so a later event can see the value an earlier one set.
    fn time(&self) -> f64;
    /// `globals->frametime`: the frame's length, or the last command's length after that command's `PostThink`.
    fn frame_time(&self) -> f64;
    /// `RandomLong`: the engine's generator (decision G7).
    fn random_long(&mut self, lo: i32, hi: i32) -> i32;
    fn random_float(&mut self, lo: f32, hi: f32) -> f32;

    // ---- movement ----
    /// The movement world for one `player_move` (5b: lent, not copied).
    fn move_world(&mut self) -> MoveWorld<'_>;

    // ---- environment ----
    /// `AlertMessage` / `ServerPrint`.
    fn log(&mut self, msg: &str);
}
