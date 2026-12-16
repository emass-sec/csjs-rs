// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine services: what a game may ask during a callback (`docs/game-interface.md`, section 8).
//!
//! `Context` is a trait so this crate need not know the engine (`csrs-engine` depends on `csrs-game`, never the
//! reverse): `csrs-engine`'s `Cx` implements it, and a game is generic over it. Every service that can link,
//! relink, free or run engine physics takes `&mut self`, so a record reference obtained with [`Context::ent`] or
//! [`Context::ent_mut`] cannot be held across it (rule R1, enforced by the borrow checker). No service ever calls a
//! game event (rule R2).

use std::borrow::Cow;

use crate::id::{ClientId, EntityId};
use crate::movement::MoveWorld;
use crate::record::EntityStore;
use crate::net::{Dest, MsgArg, MsgSize, UserMsgId};
use crate::types::{HullKind, IgnoreMonsters, ModelIndex, ModelView, SoundIndex, StrField, StrId, Vec3};
pub use csrs_world::vis::{SetKind, VisSet, Visibility};

/// The record type of a context's store.
pub type Rec<C> = <<C as Query>::Store as EntityStore>::Rec;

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
    /// `ignore_glass` (`fNoMonsters`' high byte, `clip.ignoretrans = type >> 8`, `sv_world.c:1310`): brush entities
    /// drawn translucent are passed through, world brushes excepted (S4 task 6c).
    pub ignore_glass: bool,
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
    /// A user message the engine refuses to register (empty or long name, too big, table full: `svc_bad` in C).
    BadMessage,
}

impl core::fmt::Display for EngineError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            EngineError::NoFreeEdicts => write!(f, "no free edicts"),
            EngineError::Stale(e) => write!(f, "stale entity handle {e}"),
            EngineError::Protected(e) => write!(f, "entity {e} cannot be removed"),
            EngineError::NotLoading => write!(f, "precache outside the load phase"),
            EngineError::TableFull => write!(f, "resource table full"),
            EngineError::BadMessage => write!(f, "user message refused"),
        }
    }
}

impl std::error::Error for EngineError {}

/// Read-only engine queries (plus the visibility test, which keeps a leaf cache): everything a game may ask during
/// a **network event** (`AddToFullPack`, `UpdateClientData`, …), which must not change the simulation
/// (`docs/game-interface.md`, section 9). [`Context`] extends it, so a helper written against `Query` works in
/// both kinds of event.
pub trait Query {
    type Store: EntityStore;

    // ---- entities ----
    /// Whether a handle names a slot in use with the same serial.
    fn resolve(&self, e: EntityId) -> bool;
    /// The record behind a live handle; `None` for a stale one (never another entity's record).
    fn ent(&self, e: EntityId) -> Option<&Rec<Self>>;
    /// The world (slot 0).
    fn world(&self) -> EntityId;
    /// `pfnNumberOfEntities` (`sv_game.c:3837-3848`): how many of the engine's entity slots are in use (not free), the
    /// world and the client slots included. ReGameDLL compares it with `maxEntities` before a map-placed weapon may
    /// respawn (`FlWeaponTryRespawn`).
    fn number_of_entities(&self) -> usize;
    /// A client's player entity.
    fn client_entity(&self, c: ClientId) -> Option<EntityId>;
    /// The client's network address as the C engine writes it (`NET_AdrToString`: `a.b.c.d:port`, `loopback`), for
    /// the game's `ClientConnect`; `loopback` for a client with no transport (a direct or fake join).
    fn client_address(&self, c: ClientId) -> String;
    /// The live entity at a slot, if any (for indices that come from the protocol or the game's own tables).
    fn entity_at(&self, index: u16) -> Option<EntityId>;
    /// The next live entity after `after` in slot order (`None`: from the start).
    fn next_entity(&self, after: Option<EntityId>) -> Option<EntityId>;
    /// `FindEntityByString(after, field, value)` (`sv_game.c`, `SV_FindEntityByString`): the first entity in use
    /// after `after`'s slot (a stale `after` keeps its place) whose field equals `value` byte for byte. A client
    /// slot counts only while its client is spawned (`SV_ClientFromEdict(…, true)`, with more than one slot). An
    /// empty value finds nothing. `None` where C returns the world.
    fn find_by_string(&self, after: Option<EntityId>, field: StrField, value: &[u8]) -> Option<EntityId>;
    /// `FindEntityInSphere(after, org, radius)` (`sv_game.c:1551-1590`): the first entity in use after `after`'s slot
    /// (clients only while spawned, as for [`Query::find_by_string`]) whose absolute box is closer to `org` than
    /// `radius`, distances squared in float as C. `None` where C returns the world.
    fn find_in_sphere(&self, after: Option<EntityId>, org: Vec3, radius: f32) -> Option<EntityId>;
    /// `FindEntityByString(…, "targetname", name)`.
    fn find_by_targetname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId> {
        self.find_by_string(after, StrField::Targetname, name.as_bytes())
    }
    /// `FindEntityByString(…, "classname", name)`.
    fn find_by_classname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId> {
        self.find_by_string(after, StrField::Classname, name.as_bytes())
    }
    /// `svs.maxclients`.
    fn max_clients(&self) -> u8;

    // ---- strings ----
    /// The bytes of a string, losslessly (D24: GoldSrc text is bytes).
    fn string_bytes(&self, s: StrId) -> Cow<'_, [u8]>;
    /// The text of a string, lossy only where it is not UTF-8 ([`crate::strings::lossy`]).
    fn string(&self, s: StrId) -> Cow<'_, str> {
        crate::strings::lossy(self.string_bytes(s))
    }

    // ---- collision ----
    /// `PointContents` (`SV_PointContents`, `sv_world.c:797-804`): the world's contents at `p` with the non-solid
    /// brush entities' (water), currents folded into water. A failed world query is the engine's to record.
    fn point_contents(&mut self, p: Vec3) -> i32;

    // ---- visibility (`pfnSetFatPVS`, `pfnSetFatPAS`, `pfnCheckVisibility`; S4 task 5c) ----

    /// The fat PVS or PAS around `org`: every cluster within 8 units of it, or of those clusters' audible set. Its
    /// own value, not a shared buffer. Full when the map has no visibility, `org` is outside every cluster, `sv_novis`
    /// is set, or (PAS) the server has one client slot.
    fn fat_set(&self, org: Vec3, kind: SetKind) -> VisSet;
    /// Whether an entity in use is potentially visible from a set (`None`: no set, always visible). A beam
    /// (`FL_CUSTOMENTITY`) owned by a client is tested as its owner. Takes the query mutably: an entity linked
    /// through its headnode caches the leaf it was found by, as the engine does. A stale handle is hidden.
    fn check_visibility(&mut self, e: EntityId, set: Option<&VisSet>) -> Visibility;

    // ---- resources ----
    fn model_index(&self, path: &str) -> Option<ModelIndex>;
    /// The model a precached index holds (`SV_ModelHandle`); `None` for index 0, an index past the table, and a model
    /// that could not be loaded (C keeps a null `sv.models[i]` then).
    fn model(&self, index: ModelIndex) -> Option<ModelView<'_>>;
    /// The running map's name (`de_dust2`; `globalvars_t::mapname`), empty with no map.
    fn map_name(&self) -> &str;

    // ---- time ----
    /// The game's clock, `globals->time`: the engine sets it exactly where the C engine does (`sv.time` at frame
    /// start, load, activation and touches; the clamped think time before `Think`; the client's `timebase` around
    /// its command), and leaves it alone elsewhere, so a later event can see the value an earlier one set.
    fn time(&self) -> f64;
    /// `globals->frametime`: the frame's length, or the last command's length after that command's `PostThink`.
    fn frame_time(&self) -> f64;

    // ---- cvars and client info (S4 task 5c) ----
    /// `CVarGetFloat`: 0 for a cvar that does not exist, as in C.
    fn cvar_float(&self, name: &str) -> f32;
    /// `CVarGetString`: empty for a cvar that does not exist.
    fn cvar_string(&self, name: &str) -> String;
    /// `InfoKeyValue(GetInfoKeyBuffer(client), key)`: empty when the client or the key is missing.
    fn userinfo(&self, c: ClientId, key: &str) -> String;
    /// `cl->userid` (`GetPlayerUserId`): unique per connection, from 1; `None` for a slot that is not a client.
    fn user_id(&self, c: ClientId) -> Option<i32>;
    /// `SV_GetClientIDString` (`sv_client.c:796-814`, the game's `GetPlayerAuthId`): `ID_BOT` for a fake client,
    /// `ID_LOOPBACK` for a local one, `ID_LAN` with `sv_lan`, else `ID_` and the client's hashed key.
    fn auth_id(&self, c: ClientId) -> String;
    /// `sv.current_client` (`pfnGetCurrentPlayer`): the client whose packet is being read, whose bot move runs, or
    /// whose frame is being built; `None` otherwise.
    fn current_client(&self) -> Option<ClientId>;
    /// `cl->pViewEntity`: the entity the client views from (`SetView`), `None` for its own; what `SetupVisibility`
    /// gets first (`sv_frame.c:622`).
    fn view_entity(&self, c: ClientId) -> Option<EntityId>;
    /// `CanSkipPlayer` (`sv_game.c:4367-4375`): the client predicts its weapons (`cl_lw`, `FCL_LOCAL_WEAPONS`).
    fn local_weapons(&self, c: ClientId) -> bool;
    /// `Voice_GetClientListening` (`sv_game.c`): whether `receiver` hears `sender`'s voice.
    fn voice_listening(&self, receiver: ClientId, sender: ClientId) -> bool;
    /// `cl->physinfo`: the physics info string the movement code reads (`GetPhysicsInfoString`).
    fn physinfo(&self, c: ClientId) -> String;

    // ---- services the C game library needs (S4 task 6b) ----
    /// `CVarGetPointer`: the whole variable, or `None` when it does not exist (C returns `NULL`).
    fn cvar(&self, name: &str) -> Option<CvarView>;
    /// A counter that moves whenever any variable changes or is registered; equal readings mean every
    /// [`Query::cvar`] answer is unchanged. Lets a game that mirrors the variables (the C library's live `cvar_t`s)
    /// copy them only after a change.
    fn cvar_generation(&self) -> u64;
    /// `svs.serverinfo`: the server info string sent at sign-on (`fullserverinfo`), as `GetInfoKeyBuffer(world)`
    /// shows it to the game.
    fn server_info(&self) -> String;
    /// `DecalIndex`: the decal's index in the engine's list (the lumps of `decals.wad`, sorted and from 1, as
    /// `Host_InitDecals` builds it, `common/host.c:579-595`), or `None` (C's -1).
    fn decal_index(&self, name: &str) -> Option<u16>;
}

/// One variable as `CVarGetPointer` shows it to the game library (`cvar_t`'s `string`, `value` and `flags`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CvarView {
    pub string: String,
    pub value: f32,
    pub flags: i32,
}

pub trait Context: Query {
    // ---- entities ----
    fn ent_mut(&mut self, e: EntityId) -> Option<&mut Rec<Self>>;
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

    // ---- strings ----
    /// `ALLOC_STRING` of bytes (the game library's text is bytes).
    fn alloc_bytes(&mut self, s: &[u8]) -> StrId;
    /// `ALLOC_STRING` of UTF-8 text.
    fn alloc_string(&mut self, s: &str) -> StrId {
        self.alloc_bytes(s.as_bytes())
    }

    // ---- collision ----
    /// `TraceLine`.
    fn trace_line(&mut self, from: Vec3, to: Vec3, o: TraceOptions) -> TraceResult;
    /// `TraceHull`.
    fn trace_hull(&mut self, from: Vec3, to: Vec3, hull: HullKind, o: TraceOptions) -> TraceResult;
    /// `TraceMonsterHull` (`sv_game.c:2141-2160`): `e`'s own box (its mins and maxs) moved from `from` to `to`, with
    /// monster clipping when `e` has `FL_MONSTERCLIP`. `None` when `e` is not a valid edict (C then answers 0 and
    /// leaves the result unwritten).
    fn trace_monster_hull(&mut self, e: EntityId, from: Vec3, to: Vec3, o: TraceOptions) -> Option<TraceResult>;
    /// `TraceModel` (`sv_game.c:2170-2210`): the world's clipping hull `hull` (0-3; out of range, 0) moved from `from`
    /// to `to` against `e` alone, nothing else in the world; an entity with a brush model is clipped as a `SOLID_BSP`
    /// pusher whatever its own solid and movetype. `simple_box` is `globals->trace_flags`' `FTRACE_SIMPLEBOX` (studio
    /// models). Nothing hit: no hit entity. `None` when `e` is not a valid entity (C then leaves the result unwritten).
    /// The game counts the players inside a brush volume with it (`game_zone_player`).
    fn trace_model(&mut self, e: EntityId, from: Vec3, to: Vec3, hull: HullKind, simple_box: bool) -> Option<TraceResult>;
    /// `TraceTexture` (`pfnTraceTexture` -> `SV_TraceSurface`, `sv_game.c:2219-2225`, `sv_world.c:1393-1437`): the
    /// name of the texture on the face a line from `from` to `to` hits on the brush entity `e` (its hull 0 offset,
    /// rotated into its frame when it has angles). `None` for a stale handle, an entity that is not a brush model, or
    /// no face. The game uses it for impact sounds and decals.
    fn trace_texture(&mut self, e: EntityId, from: Vec3, to: Vec3) -> Option<Vec<u8>>;
    /// `DropToFloor` (`sv_game.c:1847-1873`): the entity's box moved 256 units down (`MOVE_NORMAL`, itself skipped,
    /// `FL_MONSTERCLIP` honoured, `simple_box` as `globals->trace_flags` says). On a floor: placed there, relinked
    /// without touching triggers, `FL_ONGROUND` set and `groundentity` the floor; returns 1. `-1` when the box starts
    /// all in solid, `0` when nothing is below. `None` for a stale handle (C returns 0 and traces nothing); otherwise
    /// the trace as well, which C also copies to `globals->trace_*`.
    fn drop_to_floor(&mut self, e: EntityId, simple_box: bool) -> Option<(i32, TraceResult)>;
    /// `FindClientInPVS` (`sv_game.c:1599-1715`): at most every 0.1 s of game time, the engine moves on to the next
    /// client slot holding a targetable player and takes the PVS at its eyes; the answer is that client when it is
    /// spawned and the entity's eyes (`origin + view_ofs`) are in that PVS, else `None` (C: the world). A stale handle
    /// gives `None` and moves nothing on.
    fn find_client_in_pvs(&mut self, e: EntityId) -> Option<EntityId>;

    // ---- resources ----
    /// `PrecacheModel` (load phase only). Index 1 is the world, `2..` the map's inline models, then precached ones.
    fn precache_model(&mut self, path: &str) -> Result<ModelIndex, EngineError>;
    fn precache_sound(&mut self, path: &str) -> Result<SoundIndex, EngineError>;
    /// `PrecacheEvent` (load phase only): an event script (`events/*.sc`), index from 1.
    fn precache_event(&mut self, path: &str) -> Result<u16, EngineError>;
    /// `PrecacheGeneric` (load phase only): any file the client must have.
    fn precache_generic(&mut self, path: &str) -> Result<u16, EngineError>;
    /// `ForceUnmodified` (load phase): a precached file each client must prove unmodified when it joins; `mins`
    /// and `maxs` are the allowed box for [`ForceType::ModelSpecifyBounds`]. After loading it only reports a file
    /// that was not listed.
    fn force_unmodified(&mut self, kind: crate::ForceType, mins: Option<Vec3>, maxs: Option<Vec3>, path: &str);

    // ---- sound ----
    /// `EmitSound`: queued, then sent to the clients that can hear it at the end of the frame.
    #[allow(clippy::too_many_arguments)]
    fn emit_sound(&mut self, e: EntityId, channel: i32, sample: &str, volume: f32, attenuation: f32, flags: i32, pitch: i32);
    /// `PlaybackEvent` (`SV_PlaybackEventFull`): a precached event, reliable at once or queued for each receiving
    /// client's next frame.
    fn playback_event(&mut self, p: &crate::EventParams);
    /// `EmitAmbientSound` (`sv_game.c:2072-2089`): a `CHAN_STATIC` sound at `pos`, on the entity's slot (the world's
    /// for `None` or a stale handle); in the sign-on while the map loads, else to every client.
    #[allow(clippy::too_many_arguments)]
    fn emit_ambient_sound(&mut self, e: Option<EntityId>, pos: Vec3, sample: &str, volume: f32, attenuation: f32, flags: i32, pitch: i32);

    // ---- messages and light (S4 task 5c) ----
    /// `RegUserMsg`: a name and a size (`MsgSize::Variable` for -1). Registering a name again gives its first id.
    fn register_message(&mut self, name: &str, size: MsgSize) -> Result<UserMsgId, EngineError>;
    /// `MessageBegin` … `Write*` … `MessageEnd` in one call: the engine encodes the arguments the C engine's way
    /// and routes the message by `dest` (`SV_Multicast`). A size that does not match the registration drops the
    /// message, as in C.
    fn message(&mut self, dest: Dest, msg: UserMsgId, args: &[MsgArg]);
    /// `LightStyle`: kept for the sign-on, and sent to every client once the server is active.
    fn light_style(&mut self, style: u8, pattern: &str);
    /// `StaticDecal` (`sv_game.c:3685`, `SV_CreateDecal` into `sv.signon`): a permanent decal for every client's
    /// sign-on, while the map loads only; dropped (and counted) when the sign-on buffer has less than 20 bytes
    /// left. `entity` is the C `int` (`> 0` selects the brush-entity form with `model`).
    fn static_decal(&mut self, origin: Vec3, decal: u16, entity: i32, model: u16);

    // ---- cvars and clients (S4 task 5c) ----
    /// `CVarRegister`: a game cvar with its default and `FCVAR_*` flags. Registering an existing name keeps it.
    fn cvar_register(&mut self, name: &str, default: &str, flags: i32);
    /// `CVarSetString`/`CVarSetFloat` (a float is formatted the engine's way by the caller).
    fn cvar_set(&mut self, name: &str, value: &str);
    /// `CVarSetFloat` (`Cvar_SetValue`): the value formatted the engine's way, then as [`Context::cvar_set`].
    fn cvar_set_float(&mut self, name: &str, value: f32);
    /// `SetClientKeyValue(client, GetInfoKeyBuffer(client), key, value)`: the userinfo is sent again to every
    /// client at the next frame.
    fn set_client_key_value(&mut self, c: ClientId, key: &str, value: &str);
    /// `SetKeyValue(GetInfoKeyBuffer(world), key, value)` (`pfnSetValueForKey`, `sv_game.c:3882-3889`):
    /// `Info_SetValueForStarKey` on the server info within 512 bytes; false when refused or too long. Clients get it
    /// at their next sign-on (C does not broadcast it).
    fn set_server_info(&mut self, key: &str, value: &str) -> bool;
    /// `Voice_SetClientListening` (`sv_game.c`): `false` for a slot out of range, else the bit set or cleared.
    fn set_voice_listening(&mut self, receiver: ClientId, sender: ClientId, listen: bool) -> bool;
    /// `SetPhysicsKeyValue`: `Info_SetValueForKey` on `cl->physinfo` (`sv_game.c:3946-3957`).
    fn set_physics_key_value(&mut self, c: ClientId, key: &str, value: &str);
    /// `SetClientMaxspeed`: bounded by `sv_maxspeed`, written to `physinfo` and to the record's `maxspeed`.
    fn set_client_maxspeed(&mut self, c: ClientId, speed: f32);
    /// `SetView`: the entity the client's view follows (`None`, or the client's own entity, resets it to the
    /// player); the engine tells the client reliably at once. A camera (`trigger_camera`) uses it.
    fn set_view(&mut self, c: ClientId, view: Option<EntityId>);
    /// `ClientCommand`: a command line for a client to run, sent in its reliable stream (`svc_stufftext`). `e` is the
    /// client's player entity (`None` when the caller's handle names no entity). Only an active server sends; a
    /// fake client gets nothing; a line must end in a newline or `;` (`SV_IsValidCmd`), else it is refused with a
    /// console message, as is an entity that is not a client's.
    fn client_command(&mut self, e: Option<EntityId>, text: &[u8]);
    /// `ChangeLevel`: the game asks for the next map (the end of a map by time, rounds or wins, a map vote, a
    /// `trigger_changelevel`). The engine queues it for its next frame, once per map load, after checking the map
    /// exists; clients are told to reconnect. `landmark` is empty in multiplayer.
    fn change_level(&mut self, level: &str, landmark: &str);
    /// `IsMapValid`: whether `maps/<name>.bsp` exists in the game data (C answers true for any file that opens).
    fn is_map_valid(&mut self, name: &str) -> bool;

    // ---- time and randomness ----
    /// `RandomLong`: the engine's generator (decision G7).
    fn random_long(&mut self, lo: i32, hi: i32) -> i32;
    fn random_float(&mut self, lo: f32, hi: f32) -> f32;

    // ---- movement ----
    /// The movement world for one `player_move` (5b: lent, not copied).
    fn move_world(&mut self) -> MoveWorld<'_>;

    // ---- environment ----
    /// `AlertMessage` / `ServerPrint`.
    fn log(&mut self, msg: &str);
    /// `LoadFileForMe`: a game file's bytes by game path (`sound/materials.txt`), or `None` when it is missing.
    fn load_file(&mut self, path: &str) -> Option<Vec<u8>>;
    /// A game file's size (`FS_FileSize`), `None` when no search path has it; backslashes count as slashes (the
    /// game's `IFileSystem::FileExists`, `GetFileSize`).
    fn file_size(&mut self, path: &str) -> Option<u64>;
    /// `pfnGetFileSize` (`COM_FileSize` → `FS_FileSize(name, false)`): the name opened as the C engine opens it, which
    /// is not [`Context::file_size`]'s way: up to two leading separators dropped, a nasty path refused, and a
    /// backslash **not** read as a separator, so `maps\de_dust2.bsp` is missing on a POSIX host and the answer is
    /// `None` (C's -1). The bots' navigation file records this answer as the map's size (S4 task 9).
    fn engine_file_size(&mut self, path: &str) -> Option<u64>;

    // ---- the console (S4 task 9) ----
    /// `ServerCommand` (`Cbuf_AddText` after `SV_IsValidCmd`): `text` appended to the engine's command buffer, or
    /// refused with a console message when it does not end in a newline or `;`.
    fn server_command(&mut self, text: &str);
    /// `ServerExecute` (`Cbuf_Execute`): the buffer run now, before this returns: the engine's commands (`exec`,
    /// `kick`, `echo`, `wait`), cvar reads and writes, and the commands the game registered. **Compatibility only**
    /// for the game's own commands: they are called back nested, which only a C game library hosted with legacy
    /// hooks may be (a native game is never re-entered); without the hooks, lines naming no engine command or cvar
    /// are reported unknown.
    fn server_execute(&mut self);

    // ---- fake clients (S4 task 9) ----
    /// `CreateFakeClient` (`SV_FakeConnect`): a bot in the first free client slot, `None` when the server is full.
    fn create_fake_client(&mut self, name: &str) -> Option<EntityId>;
    /// `RunPlayerMove`: one command for a fake client, run now (`SV_RunCmd`), its game events called back nested.
    /// **Compatibility only**, as [`Context::server_execute`]'s game commands: without legacy hooks it is refused
    /// with a console message; a native game returns its bots' commands from [`crate::Game::bot_commands`]. `false` when it did nothing (no spawned fake client for `e`).
    fn run_player_move(&mut self, e: EntityId, mv: &crate::movement::BotMove) -> bool;
}
