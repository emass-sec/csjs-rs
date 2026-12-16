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
//! Task 5c added the scheduler and transport ([`time`], [`net`]), PVS/PAS, every move type, and the network side:
//! cvars ([`cvar`]), user messages and their routing ([`msg`]), the sign-on payloads (`signon`), per-client
//! snapshots (`snapshot`) and the boundary between the game's network values and the protocol's byte images
//! (`wire`). A frame is advanced by the host calling [`Engine::frame`] or, with a network, [`net::NetServer::frame`].
//!
//! Rules it keeps: no `unsafe`, no C ABI (D21: no dependency on `csrs-abi`), no OS, no globals; the game is a
//! separate value passed into each call, never stored; an event is never called while another runs (checked in
//! debug builds); notifications of engine-initiated frees are delivered at top level, in order (R5).
#![forbid(unsafe_code)]

pub mod bot;
pub mod cmd;
mod cx;
mod nested;
pub mod client;
pub mod consistency;
pub mod cvar;
pub mod event;
mod hash;
pub mod info;
mod lump;
pub mod msg;
mod phys;
pub mod pmove;
mod resources;
pub mod signon;
pub mod snapshot;
pub mod unlag;
mod view;
pub mod wire;

pub mod log;
pub mod net;
pub mod time;

use csrs_bsp::LoadOptions;
use csrs_game::{ClientId, EntFlags, EntityId, EntityStore, Game, ModelIndex, MoveSound, MoveType, MoveVars, Record, Solid, StrId, Vec3, XashRng};
use csrs_world::studio::{Bones, NoBones};
use csrs_world::{Map, ModelRef, PlayerHulls, SvWorld};

pub use cx::{Cx, NetCx};
pub use hash::Fnv;
pub use resources::{validate_game_data, GameDataError, MemResources, NoResources, Resources};
pub use view::StoreView;

/// `EF_MUZZLEFLASH` and `EF_NOINTERP` (`common/const.h:109,113`).
const EF_MUZZLEFLASH: i32 = 2;
const EF_NOINTERP: i32 = 32;

/// What the engine's C counterpart takes from cvars and the game info (5b: fixed values, cvars come in 5c).
#[derive(Clone, Debug)]
pub struct Settings {
    pub max_clients: u8,
    /// `GI->max_edicts`.
    pub max_edicts: usize,
    /// The frame length [`Engine::frame`] and [`Engine::frame_with`] feed, as if the host clock had moved by exactly
    /// this much (tests and fixed replays). A real host drives [`Engine::server_frame`] from a
    /// [`time::HostTimer`] instead.
    pub frame_time: f64,
    /// `sv_fps` (default 0, `sv_main.c:117`): 0 runs one physics step per host frame of the host frame's length;
    /// otherwise fixed steps of `1/(sv_fps - 0.01)` from an accumulator. Clamped to `[20, 1000]` each frame.
    pub sv_fps: f32,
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
    /// `GI->gamefolder`, sent in `svc_serverdata`.
    pub game_folder: String,
    /// `host.features` as sent in `svc_serverdata` and `movevars_t`: Counter-Strike gets
    /// `ENGINE_STEP_POSHISTORY_LERP` (bit 31) alone (`host.c:410-411`, `enginefeatures.h:31`).
    pub host_features: u32,
    /// `Q_buildnum()` for the sign-on banner (`svc_print`), which the client only prints.
    pub build_number: i32,
    /// Stop the process when a world query fails (an unsupported case such as a hitbox trace without a bone source
    /// or `SOLID_CUSTOM`, or a malformed map), as the adapter stops on an engine function it does not implement. Off,
    /// the failure is recorded in [`Engine::world_errors`] and the query answers as if nothing was hit, which a game
    /// would take for a miss: for tests that look at the record. A server turns it on (S4 M3).
    pub stop_on_world_error: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            max_clients: 32,
            // `DEFAULT_MAX_EDICTS` (`common/defaults.h:184-186`), used when the game's `gameinfo.txt`/`liblist.gam`
            // names no limit; a host reads those files (`csrs_host::files::game_info`).
            max_edicts: 1200,
            frame_time: 0.01,
            sv_fps: 0.0,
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
                rollspeed: 200.0,
            },
            features: csrs_world::consts::Features::default(),
            novis: false,
            game_folder: "cstrike".into(),
            host_features: 1 << 31,
            build_number: 0,
            stop_on_world_error: false,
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

/// What the engine keeps of a precached model besides its collision data: its kind, `model_t::numframes`
/// (`ModelFrames`), and a sprite's box (`mod->mins`/`maxs`, which `SV_SetModel` gives an entity for any model that is
/// not a studio model; a brush model's box comes from the map).
/// The bandwidth test datagram's header: `-1`, `testpacket\0` and the CRC (`sv_init.c:888-895`).
const TEST_HEADER: usize = 4 + 11 + 4;

pub(crate) type ModelMeta = (csrs_game::ModelKind, i32, Option<(Vec3, Vec3)>);

/// The engine's part of a slot (section 5: slot bookkeeping is the engine's alone).
/// The move log's counters for one move packet (see [`Engine::set_move_log`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MoveDiag {
    pub ran: u32,
    pub refused: u32,
    pub rewound: u32,
    pub restored: u32,
    pub left: u32,
    /// Players put back whose origin, absmin or absmax then differs, in any bit, from before the rewind (R3: exact
    /// restoration; must stay 0).
    pub mismatch: u32,
}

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
    /// The slot plays: `cs_spawned` for a fake client or after `ClientPutInServer` (5b's direct connect).
    pub active: bool,
    /// `FCL_FAKECLIENT`: a client the game made (`SV_FakeConnect`, `bot.rs`), with no transport (its
    /// [`signon::ClientNet::state`] stays `Free`), driven by `pfnRunPlayerMove`.
    pub fake: bool,
    pub name: String,
    /// `cl->timebase`: the client's own clock, advanced by its commands.
    pub timebase: f64,
    pub physinfo: String,
    /// `cl->lastcmd`: the newest command of the last `clc_move`, repeated for lost packets.
    pub lastcmd: csrs_game::UserCmd,
    /// `cl->packet_loss`, as the client reported it.
    pub packet_loss: u8,
    /// `cmdtime`, `connecttime`, `ignorecmdtime`: the speed-hack window, on host time.
    pub cmd_clock: client::CmdClock,
    /// The network side: userinfo, rates, buffers, the frame ring (S4 task 5c).
    pub net: signon::ClientNet,
}

impl Client {
    /// `cl->state == cs_spawned`: a network client after `begin` (between `spawn` and `begin` it is active but still
    /// `cs_connected`, as in C), or an active client with no transport: a fake client, which C makes spawned at once
    /// (`SV_FakeConnect`), or one joined directly by a host or test ([`Engine::connect`]).
    pub fn spawned(&self) -> bool {
        match self.net.state {
            msg::NetState::Spawned => true,
            msg::NetState::Free => self.active,
            msg::NetState::Connected | msg::NetState::Zombie => false,
        }
    }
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
/// `EntityWaterEnter` and `EntityWaterExit` (`sounds.c:316-317`): `player/pl_wade%d.wav`, 1 to 4, both.
const ENTITY_WATER: &[&str] = &["player/pl_wade1.wav", "player/pl_wade2.wav", "player/pl_wade3.wav", "player/pl_wade4.wav"];
/// `CHAN_BODY`.
const CHAN_BODY: i32 = 4;

/// One client frame as the server stored it ([`Engine::record_frames`]): the frame's netchan sequence (the packet
/// that carries it has the same one), `sv.time`, the client's `delta_sequence` (its `clc_delta` byte, the low 8 bits of
/// the frame it holds; -1: a full update), and each entity's
/// `entity_state_t` image, sorted by number, as `SV_WriteEntitiesToClient` keeps them for later deltas.
#[derive(Clone, Debug)]
pub struct FrameRecord {
    pub client: u8,
    pub sequence: u32,
    pub time: f64,
    pub delta_sequence: i32,
    pub entities: Vec<Vec<u8>>,
}

pub struct Engine<S: EntityStore> {
    pub(crate) store: S,
    pub(crate) slots: Vec<Slot>,
    /// `svgame.numEntities`: slots in play (in use or free) this map.
    pub(crate) num_entities: usize,
    pub(crate) settings: Settings,
    pub(crate) world: Option<SvWorld>,
    pub(crate) map_name: String,
    /// `sv.model_precache`; index 0 is empty.
    pub(crate) models: Vec<String>,
    pub(crate) model_refs: Vec<Option<ModelRef>>,
    /// Per model index, what `model_t` the C engine would hold: its kind and `numframes` (S4 task 6c); `None` where
    /// `sv.models[i]` is null (index 0, a model that could not be loaded, a format the server does not load).
    pub(crate) model_meta: Vec<Option<ModelMeta>>,
    pub(crate) sounds: Vec<String>,
    pub(crate) time: f64,
    pub(crate) frametime: f64,
    /// `sv.time_residual`: host time not yet simulated (only with `sv_fps`).
    pub(crate) time_residual: f64,
    /// `sv.simulating` as the last frame decided it (a dedicated server always simulates once it ran a frame).
    pub(crate) simulating: bool,
    /// `host.realtime` of the current host frame: the transport clock, never read by the simulation.
    pub(crate) realtime: f64,
    /// `svs.challenge_salt`, drawn at each map load (`sv_init.c:953-955`).
    pub(crate) challenge_salt: [i32; 16],
    /// `svs.spawncount`, incremented at each map load.
    pub(crate) spawncount: i32,
    /// `pfnChangeLevel`'s `static uint last_spawncount` (`sv_game.c:1356-1366`): one level change asked by the game per
    /// map load.
    pub(crate) last_change_spawncount: i32,
    /// The level change queued for the next host frame (`COM_ChangeLevel` → `STATE_CHANGELEVEL`,
    /// `common/host_state.c:109-133`, run by `COM_Frame` before that frame, `:196-199`).
    pub(crate) pending_level: Option<String>,
    /// The map's CRC as clients check it (`csrs_signon::map_crc`).
    pub(crate) map_crc: u32,
    /// `SV_CheckCmdTimes`'s `static double lastreset`.
    pub(crate) cmd_times_reset: f64,
    /// `sv.paused`.
    pub(crate) paused: bool,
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
    /// `sv.current_client`: the client whose packet is being read, or the bot whose move runs
    /// (`sv_main.c:402-473`, `sv_game.c:3806-3827`); `SND_FILTER_CLIENT` sounds skip it when it predicts movement.
    pub(crate) current_client: Option<ClientId>,
    pub(crate) move_sounds: Vec<MoveSound>,
    pub(crate) messages: Vec<String>,
    pub(crate) calllog: log::CallLog,
    pub(crate) in_event: bool,
    /// **Compatibility only**: the C game library's hooks ([`Engine::set_legacy_hooks`]); `None` for a native game.
    pub(crate) legacy: Option<std::rc::Rc<dyn csrs_game::LegacyHooks<S>>>,
    pub(crate) touch_semaphore: bool,
    /// `cmd_text` (S4 task 9, [`cmd`]).
    pub(crate) cbuf: cmd::CmdBuf,
    /// Network clients a `kick` asked to drop, for the transport layer ([`Engine::take_pending_kicks`]).
    pub(crate) pending_kicks: Vec<ClientId>,
    /// The rewind of the command running now (S4-R R3, [`unlag`]).
    pub(crate) unlag: unlag::Unlag,
    /// Diagnostics (PT phase 2 movement anomaly): one JSON line per client move packet when on ([`Engine::set_move_log`]).
    move_log: Option<Vec<String>>,
    /// Counters the move log reads: commands run, refused by the clock gate, and the rewind's players moved, put
    /// back and left where the game put them. Always counted (plain integers); read only by the log.
    pub(crate) move_diag: MoveDiag,
    /// Fault injection for the restoration check's negative control ([`Engine::inject_unlag_restore_fault`]).
    pub(crate) unlag_restore_fault: bool,
    pub(crate) clients: Vec<Client>,
    pub(crate) world_errors: Vec<String>,
    pub(crate) force_retouch: f32,
    pub(crate) bones: Box<dyn Bones>,
    pub(crate) hulls: PlayerHulls,
    pub(crate) materials: Option<Vec<u8>>,
    pub(crate) resources: Box<dyn Resources>,
    /// `svs.testpacket_buf` past its header (`SV_GenerateTestPacket`, `sv_init.c:855-915`): the first bytes of
    /// `gfx.wad` the bandwidth test cuts its payload from, built once at the first multiplayer spawn.
    pub(crate) test_data: Option<Vec<u8>>,
    /// `host.draw_decals` from index 1 (`resources::decal_list`), built when the resources are set.
    pub(crate) decals: Vec<String>,
    /// Studio models the host built in memory, found by name at precache (tests).
    pub(crate) preloaded: Vec<(String, csrs_world::studio::StudioModel)>,
    // ---- the network side (S4 task 5c) ----
    pub(crate) cvars: cvar::Cvars,
    /// The delta tables (`delta.lst`) and the game's custom encoders; without tables the engine sends nothing.
    pub(crate) tables: Option<csrs_delta::table::Tables>,
    /// The encoders every write consults: the game's from [`Engine::set_delta`] until the first map spawns, then none
    /// (see [`Engine::encoders_unlinked`]).
    pub(crate) encoder: Box<dyn csrs_delta::encoders::Encoder>,
    /// The game's encoders after a spawn unlinked them, kept only to report what was registered.
    pub(crate) unlinked_encoder: Option<Box<dyn csrs_delta::encoders::Encoder>>,
    /// Diagnostics, off by default ([`Engine::record_frames`]): each client frame's entity states as stored.
    pub(crate) frame_records: Option<Vec<FrameRecord>>,
    /// `sv.model_precache_flags`, parallel to `models`.
    pub(crate) model_flags: Vec<u8>,
    /// `sv.event_precache` and `sv.files_precache`; index 0 is empty.
    pub(crate) events: Vec<String>,
    pub(crate) generic: Vec<String>,
    /// The worldspawn's WADs that exist, with how many of the map's external textures each provides.
    pub(crate) wad_usage: Vec<(String, u32)>,
    pub(crate) user_msgs: Vec<msg::UserMsg>,
    pub(crate) light_styles: Vec<msg::LightStyle>,
    /// `sv.ignored_world_decals`: static decals dropped because the sign-on buffer was full.
    pub ignored_world_decals: u32,
    /// `sv.lastcheck`, `sv.lastchecktime` (`server.h:135-136`) and the static `clientpvs` (`sv_game.c`): the client
    /// `FindClientInPVS` last cycled to, when, and its PVS. Per level, as `sv` is (`SV_SpawnServer` wipes it,
    /// `sv_init.c:977`); `clientpvs` is a file-level static C never clears.
    pub(crate) check_client: (usize, f64),
    pub(crate) client_pvs: Vec<u8>,
    /// `sv.signon`, `sv.reliable_datagram`, `sv.datagram`.
    pub(crate) signon: csrs_bitio::BitWriter,
    pub(crate) reliable_datagram: csrs_bitio::BitWriter,
    pub(crate) datagram: csrs_bitio::BitWriter,
    /// `svgame.movevars` and `svgame.oldmovevars` as `movevars_t` images.
    pub(crate) movevars_wire: Vec<u8>,
    pub(crate) old_movevars: Vec<u8>,
    /// `svs.baselines` (per slot), `sv.instanced`, `sv.last_valid_baseline`.
    pub(crate) baselines: Vec<Option<Vec<u8>>>,
    pub(crate) instanced: Vec<(Vec<u8>, Vec<u8>)>,
    pub(crate) last_valid_baseline: i32,
    /// `sv.resources` as sent at `sendres`.
    pub(crate) resource_list: Vec<csrs_msg::svc::Resource>,
    /// The game's `ForceUnmodified` files, and per resource whether it is checked and its MD5 (`sv.consistency_list`,
    /// `RES_CHECKFILE`, `rgucMD5_hash`).
    pub(crate) consistency_list: Vec<consistency::Consistency>,
    pub(crate) resource_checked: Vec<bool>,
    pub(crate) resource_md5: Vec<[u8; 16]>,
    pub(crate) num_consistency: usize,
    /// `svs.next_client_entities`.
    pub(crate) next_client_entities: u64,
    /// `g_userid`.
    pub(crate) next_userid: i32,
}

impl<S: EntityStore> core::fmt::Debug for Engine<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Engine").field("map", &self.map_name).field("time", &self.time).field("num_entities", &self.num_entities).finish_non_exhaustive()
    }
}

/// `host.player_mins`/`player_maxs` before the game's `GetHullBounds`: [`csrs_game::DEFAULT_PLAYER_HULLS`].
const DEFAULT_HULLS: PlayerHulls = PlayerHulls { mins: csrs_game::DEFAULT_PLAYER_HULLS.0, maxs: csrs_game::DEFAULT_PLAYER_HULLS.1 };

/// What `SV_MapIsValid` reports for a map name ([`Engine::map_flags`]): `MAP_IS_EXIST`, `MAP_INVALID_VERSION`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapFlags {
    pub exists: bool,
    pub invalid_version: bool,
}

/// The part of `Mod_TestBmodelLumps` (`mod_bmodel.c`) that needs only the header: version 29 or 30 (`Q1BSP_VERSION`,
/// `HLBSP_VERSION`) and the fifteen lumps inside the file.
fn bsp_header_ok(bsp: &[u8]) -> bool {
    let word = |k: usize| bsp.get(k..k + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if !matches!(word(0), Some(29 | 30)) {
        return false;
    }
    (0..15).all(|l| match (word(4 + l * 8), word(8 + l * 8)) {
        (Some(ofs), Some(len)) => (ofs as usize).checked_add(len as usize).is_some_and(|end| end <= bsp.len()),
        _ => false,
    })
}

/// Why a map could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    Bsp(csrs_bsp::Error),
    /// `Host_Error` while parsing the entity lump.
    Lump(String),
    /// `SV_AllocEdict` past `max_edicts`.
    Full,
    /// `Host_Error` while marking forced files (`SV_TransferConsistencyInfo`: a same-bounds model without bounds).
    Consistency(String),
    /// `changelevel` with no active map (`SV_ChangeLevel`: "server not running").
    NotRunning,
}

impl core::fmt::Display for LoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            LoadError::Bsp(e) => write!(f, "map: {e:?}"),
            LoadError::Lump(e) => write!(f, "entity lump: {e}"),
            LoadError::Full => write!(f, "no free edicts"),
            LoadError::Consistency(e) => write!(f, "consistency: {e}"),
            LoadError::NotRunning => write!(f, "server not running"),
        }
    }
}

impl std::error::Error for LoadError {}

impl<S: EntityStore> Engine<S> {
    /// A server with no map. `seed` is the random generator's (decision G7).
    pub fn new(store: S, settings: Settings, seed: i32) -> Self {
        let clients = vec![Client::default(); usize::from(settings.max_clients)];
        let cvars = cvar::Cvars::from_settings(&settings);
        let mut e = Engine {
            store,
            slots: Vec::new(),
            num_entities: 0,
            settings,
            world: None,
            map_name: String::new(),
            models: vec![String::new()],
            model_refs: vec![None],
            model_meta: vec![None],
            sounds: vec![String::new()],
            time: 0.0,
            frametime: 0.0,
            time_residual: 0.0,
            simulating: false,
            realtime: 0.0,
            challenge_salt: [0; 16],
            spawncount: 0,
            last_change_spawncount: 0,
            pending_level: None,
            map_crc: 0,
            cmd_times_reset: 0.0,
            paused: false,
            globals_time: 0.0,
            globals_frametime: 0.0,
            last_onground: 0,
            state: State::Dead,
            framecount: 0,
            rng: XashRng::new(seed),
            freed: Vec::new(),
            sound_out: Vec::new(),
            current_client: None,
            move_sounds: Vec::new(),
            messages: Vec::new(),
            calllog: log::CallLog::default(),
            in_event: false,
            legacy: None,
            touch_semaphore: false,
            cbuf: cmd::CmdBuf::default(),
            pending_kicks: Vec::new(),
            unlag: unlag::Unlag::default(),
            move_log: None,
            move_diag: MoveDiag::default(),
            unlag_restore_fault: false,
            clients,
            world_errors: Vec::new(),
            force_retouch: 0.0,
            bones: Box::new(NoBones),
            hulls: DEFAULT_HULLS,
            materials: None,
            resources: Box::new(NoResources),
            test_data: None,
            decals: Vec::new(),
            preloaded: Vec::new(),
            cvars,
            tables: None,
            encoder: Box::new(csrs_delta::encoders::NoEncoder),
            unlinked_encoder: None,
            frame_records: None,
            model_flags: vec![0],
            events: vec![String::new()],
            generic: vec![String::new()],
            wad_usage: Vec::new(),
            user_msgs: Vec::new(),
            light_styles: vec![msg::LightStyle::default(); msg::MAX_LIGHTSTYLES],
            ignored_world_decals: 0,
            check_client: (0, 0.0),
            client_pvs: Vec::new(),
            signon: msg::buffer(msg::MAX_INIT_MSG),
            reliable_datagram: msg::buffer(msg::MAX_DATAGRAM),
            datagram: msg::buffer(msg::MAX_DATAGRAM),
            movevars_wire: vec![0; csrs_delta::layout::layout(csrs_delta::layout::StructId::MoveVars).size],
            old_movevars: vec![0; csrs_delta::layout::layout(csrs_delta::layout::StructId::MoveVars).size],
            baselines: Vec::new(),
            instanced: Vec::new(),
            last_valid_baseline: 0,
            resource_list: Vec::new(),
            consistency_list: Vec::new(),
            resource_checked: Vec::new(),
            resource_md5: Vec::new(),
            num_consistency: 0,
            next_client_entities: 0,
            next_userid: 1,
        };
        // `Netchan_Init` (`net_chan.c:165-178`, at host start, `host.c:1353`, before the game library is loaded):
        // without `-qport` the client-side qport is a draw, the generator's first. A server never uses it, but the
        // draw is part of C's state progression (S4 task 6a: the first call of every traced C session).
        e.rng.random_long(1, 65535);
        e
    }

    /// The delta tables from the game's `delta.lst` and its custom encoders (`DELTA_ADDENCODER`): what the engine
    /// encodes every network structure with. Without them the engine runs but sends nothing.
    ///
    /// As in C, the encoders are linked at load (`SV_LoadProgs`: `Delta_Init`, then the game's `RegisterEncoders`,
    /// `sv_game.c:5335-5338`) and **unlinked by every map spawn**: `SV_SpawnServer` calls `Delta_Init` again
    /// (`sv_init.c:941`), whose `Delta_Shutdown` clears each table's `userCallback` (`net_encode.c:965-974`), and nothing
    /// registers them again. So once a map is up every structure goes out with all fields active, the game's encoders
    /// never consulted (S4 task 6c: a C session's frames re-encode with no encoder, not with ReGameDLL's).
    pub fn set_delta(&mut self, tables: csrs_delta::table::Tables, encoder: Box<dyn csrs_delta::encoders::Encoder>) {
        self.tables = Some(tables);
        self.encoder = encoder;
        self.unlinked_encoder = None;
    }
    /// The names of the game encoders a spawn unlinked ([`Engine::set_delta`]); empty before the first spawn or when
    /// the game registered none.
    pub fn encoders_unlinked(&self) -> &[&'static str] {
        self.unlinked_encoder.as_ref().map_or(&[], |e| e.registered())
    }
    pub fn delta_tables(&self) -> Option<&csrs_delta::table::Tables> {
        self.tables.as_ref()
    }
    pub fn cvars(&self) -> &cvar::Cvars {
        &self.cvars
    }
    /// Sets a cvar as the console would (`Cvar_Set`); a movement variable reaches the clients at the next frame.
    pub fn set_cvar(&mut self, name: &str, value: &str) {
        self.cvars.set(name, value);
        self.apply_physics_cvars();
    }
    pub fn resource_list(&self) -> &[csrs_msg::svc::Resource] {
        &self.resource_list
    }
    pub fn user_messages(&self) -> &[msg::UserMsg] {
        &self.user_msgs
    }
    pub fn light_styles(&self) -> &[msg::LightStyle] {
        &self.light_styles
    }
    /// The sign-on buffer's bits (`sv.signon`): `MSG_INIT` messages, the voice codec and the baselines.
    pub fn signon(&self) -> &csrs_bitio::BitWriter {
        &self.signon
    }
    pub fn events(&self) -> &[String] {
        &self.events
    }
    pub fn generic_files(&self) -> &[String] {
        &self.generic
    }
    /// `svgame.movevars` as the clients are sent it.
    pub fn movevars_image(&self) -> &[u8] {
        &self.movevars_wire
    }

    /// The physics reads `sv_gravity`, `sv_stopspeed`, `sv_friction` and `sv_maxvelocity` live (`sv_phys.c`), so a
    /// change takes effect at once; `movevars_t` (what player movement reads) is refreshed at frame start.
    pub(crate) fn apply_physics_cvars(&mut self) {
        self.settings.gravity = self.cvars.float("sv_gravity");
        self.settings.stopspeed = self.cvars.float("sv_stopspeed");
        self.settings.friction = self.cvars.float("sv_friction");
        self.settings.maxvelocity = self.cvars.float("sv_maxvelocity");
    }

    /// `SV_UpdateMovevars(true)`'s copy (`sv_main.c:187-232`): `movevars_t` from the cvars, `sv_zmax` clamped to
    /// `[256, 2^24]` first.
    pub(crate) fn refresh_movevars(&mut self) {
        let z = self.cvars.float("sv_zmax");
        if z < 256.0 {
            self.cvars.set("sv_zmax", "256");
        } else if z > 16_777_216.0 {
            self.cvars.set("sv_zmax", "16777216");
        }
        let f = |n: &str| self.cvars.float(n);
        let mv = MoveVars {
            gravity: f("sv_gravity"),
            stopspeed: f("sv_stopspeed"),
            maxspeed: f("sv_maxspeed"),
            spectatormaxspeed: f("sv_spectatormaxspeed"),
            accelerate: f("sv_accelerate"),
            airaccelerate: f("sv_airaccelerate"),
            wateraccelerate: f("sv_wateraccelerate"),
            friction: f("sv_friction"),
            edgefriction: f("edgefriction"),
            waterfriction: f("sv_waterfriction"),
            entgravity: 1.0,
            bounce: f("sv_bounce"),
            stepsize: f("sv_stepsize"),
            maxvelocity: f("sv_maxvelocity"),
            zmax: f("sv_zmax"),
            wave_height: f("sv_wateramp"),
            footsteps: f("mp_footsteps") != 0.0,
            rollangle: f("sv_rollangle"),
            rollspeed: f("sv_rollspeed"),
        };
        let wire = wire::WireMoveVars {
            mv,
            skyname: self.cvars.string("sv_skyname"),
            skycolor: [f("sv_skycolor_r"), f("sv_skycolor_g"), f("sv_skycolor_b")],
            skyvec: [f("sv_skyvec_x"), f("sv_skyvec_y"), f("sv_skyvec_z")],
            wateralpha: f("sv_wateralpha"),
            features: self.settings.host_features as i32,
        };
        self.settings.movevars = mv;
        self.movevars_wire = wire::movevars_image(&wire);
    }

    /// `SV_UpdateMovevars(false)`, once per frame after the packets: when a movement variable changed, the
    /// difference from what the clients were last sent goes into the shared reliable buffer.
    pub(crate) fn update_movevars(&mut self) {
        if self.state == State::Dead || !self.cvars.movevars_changed {
            return;
        }
        self.refresh_movevars();
        if let Some(t) = self.tables.as_ref() {
            let wrote = csrs_delta::codec::write_movevars(&mut self.reliable_datagram, t, self.encoder.as_mut(), &self.old_movevars, &self.movevars_wire).unwrap_or(false);
            if wrote {
                self.old_movevars = self.movevars_wire.clone();
            }
        }
        self.cvars.movevars_changed = false;
    }

    // ---- read access for hosts and tests ----

    pub fn store(&self) -> &S {
        &self.store
    }
    pub fn slots(&self) -> &[Slot] {
        &self.slots[..self.num_entities.min(self.slots.len())]
    }
    /// `sv.time`: simulation time.
    pub fn time(&self) -> f64 {
        self.time
    }
    pub fn settings(&self) -> &Settings {
        &self.settings
    }
    pub fn clients(&self) -> &[Client] {
        &self.clients
    }
    /// Replaces a client's command clock (tests of the speed-hack window).
    pub fn set_cmd_clock(&mut self, c: ClientId, k: client::CmdClock) {
        if let Some(cl) = self.clients.get_mut(usize::from(c.0)) {
            cl.cmd_clock = k;
        }
    }
    /// Sets the host time of the last clock check (`SV_CheckCmdTimes`' `static lastreset`, `sv_main.c:250`), for a host
    /// replaying a recording whose host frames between two maps are not in it (C checks in every host frame, a level
    /// change's included; S4-R R10, `tests/zbot_ref.rs`).
    pub fn set_cmd_times_reset(&mut self, t: f64) {
        self.cmd_times_reset = t;
    }
    /// Sets `sv_fps` as the console would; the next frame clamps it.
    pub fn set_sv_fps(&mut self, v: f32) {
        self.settings.sv_fps = v;
    }
    /// `host.realtime` of the last host frame: transport time.
    pub fn realtime(&self) -> f64 {
        self.realtime
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn rng(&self) -> &XashRng {
        &self.rng
    }
    pub fn string(&self, s: StrId) -> std::borrow::Cow<'_, str> {
        self.store.string(s)
    }
    /// The bytes of a string, losslessly.
    pub fn string_bytes(&self, s: StrId) -> std::borrow::Cow<'_, [u8]> {
        self.store.string_bytes(s)
    }
    /// **Compatibility only** (`docs/game-interface.md`, section 20): installs the hooks through which the engine
    /// runs a C game library's code in the middle of its own work (`SV_FreePrivateData` at slot init and free,
    /// `pfnSetAbsBox` at a link), each called with a reborrow of the engine's context. A native game never installs
    /// any. `csrs-gamedll`'s `CGame::legacy_hooks` gives the ones ReGameDLL needs.
    pub fn set_legacy_hooks(&mut self, hooks: std::rc::Rc<dyn csrs_game::LegacyHooks<S>>) {
        hooks.attached();
        self.legacy = Some(hooks);
    }
    pub fn models(&self) -> &[String] {
        &self.models
    }
    pub fn sounds(&self) -> &[String] {
        &self.sounds
    }
    /// The engine's messages so far, taken (a long-running host drains them each frame; tests read
    /// [`Engine::messages`]).
    pub fn take_messages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.messages)
    }
    /// The sounds started so far, taken (each was also multicast to the clients when it started).
    pub fn take_sound_events(&mut self) -> Vec<SoundEvent> {
        std::mem::take(&mut self.sound_out)
    }
    /// Diagnostics: from now on, keep a [`FrameRecord`] of every client frame built (off by default; nothing on the
    /// wire changes). The states are the authoritative ones the next delta is compared against, before the wire's
    /// quantization, so a capture's frames can be checked against them (S4 6c, the re-encode investigation).
    pub fn record_frames(&mut self, on: bool) {
        self.frame_records = on.then(Vec::new);
    }
    /// The frame records kept since the last call.
    pub fn take_frame_records(&mut self) -> Vec<FrameRecord> {
        self.frame_records.as_mut().map(std::mem::take).unwrap_or_default()
    }
    /// Diagnostics: moves entity `index` up by `dz` units as the engine's `SetOrigin` does (the origin, then a link
    /// without touches), between frames. The positive control of a prediction measurement, as S1's `ent_fire 1 moveup`
    /// was on the C server: the client must report the jump as a correction. False when the slot is not in use.
    pub fn nudge_entity(&mut self, index: usize, dz: f32) -> bool {
        if !self.in_use(index) {
            return false;
        }
        let mut o = self.rec(index).origin();
        o[2] += dz;
        self.rec_mut(index).set_origin(o);
        self.link_no_touch(index);
        true
    }
    /// Diagnostics: puts entity `index` at `origin` as [`Engine::nudge_entity`] moves it (the engine's `SetOrigin`:
    /// the origin, then a link without touches), between frames. Places two players in sight of each other for the
    /// combat tests, as an operator's `setpos` would. False when the slot is not in use.
    pub fn place_entity(&mut self, index: usize, origin: Vec3) -> bool {
        if !self.in_use(index) {
            return false;
        }
        self.rec_mut(index).set_origin(origin);
        self.link_no_touch(index);
        true
    }
    /// Diagnostics: the native interface between frames, outside any game event, acting as a native game would. The
    /// S4-R R9 spike uses it to make an entity no C++ object stands behind, beside the hosted library's own.
    pub fn with_native<R>(&mut self, f: impl FnOnce(&mut Cx<'_, S>) -> R) -> R {
        f(&mut Cx::new(self))
    }
    /// Diagnostics: turns player `index`'s view to `view` (pitch positive down) as the game does at a spawn
    /// (`player.cpp:4187-4188`: `angles` and `v_angle` set, `fixangle` 1), so its next frame carries `svc_setangle`.
    /// False when the slot is not in use.
    pub fn face_entity(&mut self, index: usize, view: Vec3) -> bool {
        if !self.in_use(index) {
            return false;
        }
        let r = self.rec_mut(index);
        r.set_angles(view);
        r.set_v_angle(view);
        r.set_fixangle(1);
        true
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
    /// The game's bone setup for hitbox traces (a stateless object, decision G3). Studio models the map already
    /// registered are registered with it again, so it may be set at any time.
    pub fn set_bones(&mut self, b: Box<dyn Bones>) {
        self.bones = b;
        if let Some(w) = self.world.as_ref() {
            for (id, path) in w.studio.names.iter().enumerate() {
                let file = if self.preloaded.iter().any(|(k, _)| k.eq_ignore_ascii_case(path)) { None } else { self.resources.load(path) };
                self.bones.model_registered(id as u32, path, file.as_deref());
            }
        }
    }
    /// Where the engine's files come from. `sound/materials.txt` (the movement code's texture types) is read here;
    /// when it is missing, player movement treats every texture as concrete, which changes footstep sounds and the
    /// texture type the game sees, so it is reported in [`Engine::messages`]. A host that wants to refuse such a
    /// root checks it first with [`validate_game_data`].
    /// `SV_GenerateTestPacket` (`sv_init.c:855-915`): dropped when `sv_allow_testpacket` is off; otherwise built once,
    /// in multiplayer, from the first `FRAGMENT_MAX_SIZE` (64000) bytes of `gfx.wad` less the header
    /// (`-1`, `testpacket\0`, the CRC: 19 bytes), and only when the file is at least that long. C keeps a table of
    /// running CRCs; [`Self::test_packet`] computes the one it needs.
    fn generate_test_packet(&mut self) {
        const MAX: usize = 64000;
        if self.cvars.float("sv_allow_testpacket") == 0.0 {
            self.test_data = None;
            return;
        }
        if self.test_data.is_some() || self.settings.max_clients <= 1 {
            return;
        }
        let Some(wad) = self.resources.load("gfx.wad") else { return };
        if wad.len() < MAX {
            return;
        }
        self.test_data = Some(wad[..MAX - TEST_HEADER].to_vec());
    }

    /// Whether `getchallenge` offers the bandwidth test (`!sv_allow_testpacket.value || !svs.testpacket_buf` is the
    /// skip flag, `sv_client.c:3277`).
    pub(crate) fn offers_test_packet(&self) -> bool {
        self.cvars.float("sv_allow_testpacket") != 0.0 && self.test_data.is_some()
    }

    /// The test datagram for `bandwidth <protocol> <size>` (`SV_TestBandWidth`, `sv_client.c:886-904`), after the
    /// caller's size checks (more than 508, at most 1400): the payload fills the datagram to `size` bytes, the CRC is
    /// the running one over it. `None` when the offset falls outside the data (C answers with a challenge).
    pub(crate) fn test_packet(&self, size: i32) -> Option<csrs_signon::oob::TestPacket> {
        let data = self.test_data.as_deref()?;
        let ofs = usize::try_from(size - TEST_HEADER as i32 - 1).ok()?;
        // C's check is `ofs > filelen`; `ofs == filelen` would read one past its table, and is out of reach anyway
        // (the size is at most 1400).
        let payload = data.get(..=ofs)?.to_vec();
        Some(csrs_signon::oob::TestPacket { crc: csrs_signon::oob::test_crc(&payload), payload })
    }

    pub fn set_resources(&mut self, r: Box<dyn Resources>) {
        self.materials = r.load("sound/materials.txt");
        self.decals = resources::decal_list(r.as_ref());
        if self.materials.is_none() {
            self.messages.push("game data: sound/materials.txt is missing; every texture is concrete to player movement".into());
        }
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
        let c = self.store.string(self.rec(i).classname());
        (!c.is_empty()).then(|| c.into_owned())
    }

    /// `SV_FreePrivateData` through the legacy hooks, with a reborrow of the engine's context (section 20).
    fn legacy_free_private(&mut self, i: usize) {
        if let Some(h) = self.legacy.clone() {
            h.free_private(&mut Cx::new(self), i);
        }
    }
    pub(crate) fn note_world_error(&mut self, what: &str, e: &csrs_world::Error) {
        if self.settings.stop_on_world_error {
            eprintln!("csrs-engine: a world query failed ({what}: {e:?}); stopping (Settings::stop_on_world_error)");
            std::process::abort();
        }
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
        // `SV_FreePrivateData` first, as C does (data left on the slot), while the slot still reads as free.
        self.legacy_free_private(i);
        self.store.slot_init(i, self.slots[i].serial);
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
        // `SV_FreePrivateData` (`sv_game.c:1001`): the game's hook on the record as it is, with the slot still in use
        // and its serial unchanged, as in C. A legacy hook may re-enter the engine (section 20), so the slot is read
        // again afterwards: if a nested call already freed it, there is nothing left to do.
        self.legacy_free_private(i);
        if self.slots[i].free || self.slots[i].serial != old.serial() {
            return;
        }
        let s = &mut self.slots[i];
        s.freetime = self.time as f32;
        s.serial = s.serial.wrapping_add(1);
        s.free = true;
        let (serial, freetime) = (s.serial, s.freetime);
        // The slot state the C engine keeps in the `edict_t` (data only).
        self.store.slot_free(i, serial, freetime);
        let r = self.store.get_mut(i).expect("slot without a record");
        r.set_solid(Solid::NOT);
        r.set_flags(EntFlags(0));
        r.set_model_name(StrId::EMPTY);
        r.set_takedamage(0.0);
        r.set_modelindex(ModelIndex::NONE);
        r.set_nextthink(-1.0);
        r.set_colormap(0);
        r.set_frame(0.0);
        r.set_scale(0.0);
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
        // `pfnSetAbsBox` (`sv_world.c:636`): the C game's own, nested, through the legacy hooks; otherwise the record's
        // rule. The hook may re-enter the engine (section 20): a slot it freed is not linked, and a nested relink is
        // replaced by this one (`link` unlinks first).
        let mut by_game = false;
        if let Some(h) = self.legacy.clone() {
            by_game = h.abs_box(&mut Cx::new(self), i);
            if !self.in_use(i) || self.world.is_none() {
                return;
            }
        }
        if !by_game {
            let r = self.store.get_mut(i).expect("slot without a record");
            let (lo, hi) = r.abs_box_rule().compute(r.solid(), r.origin(), r.angles(), r.mins(), r.maxs());
            r.set_absmin(lo);
            r.set_absmax(hi);
        }
        let r = self.rec(i);
        let (lo, hi) = (r.absmin(), r.absmax());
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
                self.note_world_error(&format!("link leafs of entity {i}"), &e);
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
        // "ignore non-solid bodies" (`sv_world.c:664-665`): C returns before linking, so before the touches too (S4
        // task 9: a bot's weapons, `FOLLOW` and `SOLID_NOT`, relinked each frame, touch nothing).
        let r = self.rec(i);
        if r.solid() == csrs_game::Solid::NOT && r.skin() >= csrs_world::consts::contents::EMPTY {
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
    /// (`SV_ActivateServer`), as the `map` command does. A map already running is deactivated first.
    pub fn load_map<G>(&mut self, game: &mut G, name: &str, bsp: &[u8]) -> Result<(), LoadError>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.load(game, name, bsp, false)
    }

    /// A level change (`changelevel`, multiplayer: `SV_ChangeLevel` without a saved game, `sv_save.c:2036-2104`):
    /// the running map deactivated, then the new one spawned as by [`Engine::load_map`], except that the game's
    /// `ResetGlobalState` comes after `SV_SpawnServer` and so sees the new map's time, 1, where `map` runs it during
    /// the shutdown, on the old time (task 6c, the level-change log). C refuses when no map is active.
    pub fn change_level<G>(&mut self, game: &mut G, name: &str, bsp: &[u8]) -> Result<(), LoadError>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        if self.state != State::Active {
            self.messages.push("changelevel: server not running".into());
            return Err(LoadError::NotRunning);
        }
        self.load(game, name, bsp, true)
    }

    /// `SV_MapIsValid` (`sv_game.c:893-944`) without a landmark, through `SV_ReadEntityScript` (`:826-858`): whether
    /// `maps/<name>.bsp` opens, and whether its header fails the engine's lump test (`Mod_TestBmodelLumps`).
    /// The lump test is reduced to the version and the lumps lying inside the file [inferred to agree on the
    /// game's maps; a damaged lump that passes this test fails at the load].
    pub fn map_flags(&self, name: &str) -> MapFlags {
        let Some(bsp) = self.resources.load(&format!("maps/{name}.bsp")) else { return MapFlags::default() };
        MapFlags { exists: true, invalid_version: !bsp_header_ok(&bsp) }
    }

    /// `pfnChangeLevel` (`sv_game.c:1354-1384`): nothing for an empty name or an inactive server, and only one level
    /// change per map load (`last_spawncount`); then [`Engine::queue_change_level`]. The landmark is kept only for
    /// that call's checks: multiplayer never does a smooth transition.
    pub fn game_change_level(&mut self, level: &str, landmark: &str) {
        if level.is_empty() || self.state != State::Active {
            return;
        }
        if self.spawncount == self.last_change_spawncount {
            return;
        }
        self.last_change_spawncount = self.spawncount;
        self.queue_change_level(level, landmark);
    }

    /// `SV_QueueChangeLevel` (`sv_game.c:707-768`), also the `changelevel` console command's (`sv_cmds.c:532-542`):
    /// the extension stripped; an invalid or missing map refused with C's console message; a landmark only in single
    /// player (a smooth transition: not supported here, refused with a message); `sv_validate_changelevel` is 0 (its
    /// default), so no frame-count check; then `SV_SkipUpdates` and the change queued for the next host frame,
    /// unless one is queued already (`COM_ChangeLevel`).
    pub fn queue_change_level(&mut self, level: &str, landmark: &str) {
        let name = level.rsplit_once('.').filter(|(_, ext)| !ext.contains('/')).map_or(level, |(stem, _)| stem).to_owned();
        let flags = self.map_flags(&name);
        if flags.invalid_version {
            self.messages.push(format!("Error: changelevel: {name} is invalid or not supported"));
            return;
        }
        if !flags.exists {
            self.messages.push(format!("Error: changelevel: map {name} doesn't exist"));
            return;
        }
        if !landmark.is_empty() && self.settings.max_clients <= 1 {
            self.messages.push(format!("changelevel: a smooth transition to {name} (landmark {landmark}) is not supported"));
            return;
        }
        // `SV_SkipUpdates`: the spawned, real clients get no message this frame.
        for cl in &mut self.clients {
            if cl.net.state == msg::NetState::Spawned && !cl.fake {
                cl.net.skip_message = true;
            }
        }
        if self.pending_level.is_none() {
            self.pending_level = Some(name);
        }
    }

    /// The queued level change, taken by the host loop at the start of the next host frame.
    pub fn take_pending_level(&mut self) -> Option<String> {
        self.pending_level.take()
    }

    /// The level change the host loop took: `SV_ChangeLevel` (`sv_save.c:2036-2104`) for multiplayer.
    /// [`Engine::inactivate_clients`] first (the transport sends the reconnect message after it, `SV_FinalMessage`),
    /// then the new map from the game data through [`Engine::change_level`].
    pub fn run_level_change<G>(&mut self, game: &mut G, name: &str) -> Result<(), LoadError>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let Some(bsp) = self.resources.load(&format!("maps/{name}.bsp")) else {
            self.messages.push(format!("Error: changelevel: map {name} doesn't exist"));
            return Err(LoadError::NotRunning);
        };
        self.change_level(game, name, &bsp)
    }

    /// `SV_InactivateClients` (`sv_frame.c:929-960`): fake clients dropped; every other client from spawning up back
    /// to connected with its connect timer bumped, its customizations and physics info cleared, and (multiplayer
    /// level changes never carry messages over, `globals->changelevel` false) its reliable and unreliable buffers
    /// emptied. The transport resets its own slots the same way.
    /// [`Engine::deactivate`] runs it first, as `SV_DeactivateServer` does (`sv_init.c:694`).
    pub fn inactivate_clients<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        if self.state == State::Dead {
            return;
        }
        let realtime = self.realtime;
        for ci in 0..self.clients.len() {
            if self.clients[ci].fake && self.clients[ci].active {
                // `SV_DropClient( cl, false )` (`sv_frame.c:946-950`; S4 task 9).
                self.drop_fake(game, ClientId(ci as u8));
                continue;
            }
            let cl = &mut self.clients[ci];
            if matches!(cl.net.state, msg::NetState::Free | msg::NetState::Zombie) {
                continue;
            }
            if cl.net.state == msg::NetState::Spawned {
                cl.net.state = msg::NetState::Connected;
                cl.net.connection_started = realtime;
            }
            cl.physinfo.clear();
            cl.net.reliable.clear();
            cl.net.datagram.clear();
        }
    }

    fn load<G>(&mut self, game: &mut G, name: &str, bsp: &[u8], level_change: bool) -> Result<(), LoadError>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.deactivate(game);
        // `SV_SpawnServer`'s `Delta_Init` (`sv_init.c:941`): the game's custom encoders are unlinked for good
        // ([`Engine::set_delta`]).
        if self.unlinked_encoder.is_none() {
            self.unlinked_encoder = Some(std::mem::replace(&mut self.encoder, Box::new(csrs_delta::encoders::NoEncoder)));
        }
        // `SV_SpawnServer` (`sv_init.c:950-955`): a new spawn count (partly connected clients restart) and 16 challenge
        // salts from the engine's generator, before the map is read.
        self.spawncount += 1;
        for i in 0..self.challenge_salt.len() {
            self.challenge_salt[i] = self.rng.random_long(0, 0x7FFF_FFFE);
        }
        // `sv_init.c:956-962`: the map-change file, if named, and `maps/<map>_load.cfg` queued; they run at the next
        // `Cbuf_Execute` (a console line, the game's `ServerExecute`), as in C.
        self.queue_map_configs(&format!("maps/{name}_load.cfg"), "mapchangecfgfile");
        self.map_crc = csrs_signon::map_crc::for_game(Some(bsp), self.settings.max_clients > 1).unwrap_or(0);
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
        self.models = vec![String::new(), format!("maps/{name}.bsp")];
        self.model_refs = vec![None, Some(ModelRef::Brush(0))];
        // Every brush model has two frames, "regular and alternate animation"; the submodels are copies of the
        // world's `model_t` (`mod_bmodel.c:2117`, `:2191`).
        let brush = Some((csrs_game::ModelKind::Brush, 2, None));
        self.model_meta = vec![None, brush];
        for i in 1..nsub {
            self.models.push(format!("*{i}"));
            self.model_refs.push(Some(ModelRef::Brush(i)));
            self.model_meta.push(brush);
        }
        self.sounds = vec![String::new()];
        // `memset( &sv, 0, sizeof( sv ))` (`SV_SpawnServer`): the per-map network tables start empty; the world and
        // its inline models are fatal if missing (`sv_init.c:1026`, `:1042`). User messages belong to the game and
        // survive the map (`svgame.msg`).
        self.model_flags = vec![0; self.models.len()];
        for f in self.model_flags.iter_mut().skip(1) {
            *f = signon::RES_FATALIFMISSING as u8;
        }
        self.events = vec![String::new()];
        self.generic = vec![String::new()];
        self.light_styles = vec![msg::LightStyle::default(); msg::MAX_LIGHTSTYLES];
        self.signon = msg::buffer(msg::MAX_INIT_MSG);
        self.ignored_world_decals = 0;
        self.check_client = (0, 0.0);
        self.reliable_datagram = msg::buffer(msg::MAX_DATAGRAM);
        self.datagram = msg::buffer(msg::MAX_DATAGRAM);
        self.baselines = vec![None; self.settings.max_edicts];
        self.resource_list.clear();
        self.consistency_list.clear();
        self.resource_checked.clear();
        self.resource_md5.clear();
        self.num_consistency = 0;
        self.wad_usage = wad_usage(&lump, &self.world.as_ref().expect("world").map.bsp, self.resources.as_ref());
        // `SV_UpdateMovevars( true )` (`sv_init.c:1064`).
        self.refresh_movevars();
        // `SV_GenerateTestPacket` (`sv_init.c:1070`).
        self.generate_test_packet();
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
        let world_name = self.store.alloc_string(&self.models[1].clone());
        let r = self.rec_mut(0);
        r.set_model_name(world_name);
        r.set_modelindex(ModelIndex::WORLD);
        r.set_solid(Solid::BSP);
        r.set_movetype(MoveType::PUSH);
        // The game's time stays the previous one through `ResetGlobalState` (run by `SV_ShutdownGame`, before the
        // spawn) and `GetGameDescription` (`sv_init.c:966`); `sv.time = svgame.globals->time = 1.0f` follows
        // (`sv_init.c:978`). 0 before the first map, as the C reference log records (task 6b-R, review M3).
        if level_change {
            self.globals_time = 1.0;
        }
        self.event(game, "dll.ResetGlobalState", None, |g, cx| g.map_start(cx));
        self.globals_time = self.time;
        lump::load_entities(self, game, &lump)?;
        let r = self.rec_mut(0);
        r.set_origin([0.0; 3]);
        r.set_angles([0.0; 3]);
        self.activate(game)
    }

    /// `SV_ActivateServer` (`sv_init.c:578-640`): free what asked to be freed, `ServerActivate`, then the settle
    /// frames (8 of 0.1 s with more than one client, 2 otherwise) without advancing the time, then active.
    fn activate<G>(&mut self, game: &mut G) -> Result<(), LoadError>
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
        self.create_generic_resources();
        let frames = if maxc <= 1 { 2 } else { 8 };
        self.frametime = 0.1;
        for _ in 0..frames {
            phys::physics(self, game);
        }
        self.deliver_freed(game);
        // Baselines and the resource list (`SV_CreateBaseline`, `SV_CreateResourceList`), then every connected
        // client restarts its delta and its connect timer, and the clients will be sent the movevars whole
        // (`sv_init.c:600-645`).
        self.create_baseline(game);
        self.create_resource_list();
        self.transfer_consistency_info()?;
        let realtime = self.realtime;
        for cl in &mut self.clients {
            if matches!(cl.net.state, msg::NetState::Connected | msg::NetState::Spawned) {
                cl.net.delta_sequence = -1;
                cl.net.connection_started = realtime;
            }
        }
        self.old_movevars = vec![0; self.movevars_wire.len()];
        self.state = State::Active;
        Ok(())
    }

    /// `SV_DeactivateServer` (`sv_init.c:686-718`): `ServerDeactivate`, then every slot freed (the world and the
    /// clients too), serials bumped, so no handle of this map resolves in the next.
    pub fn deactivate<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        // `SV_DeactivateServer` (`sv_init.c:683-689`): the disconnect file, if named, and `maps/<map>_unload.cfg`
        // queued, before the state is checked.
        if !self.map_name.is_empty() {
            let name = self.map_name.clone();
            self.queue_map_configs(&format!("maps/{name}_unload.cfg"), "disconcfgfile");
        }
        if self.state == State::Dead {
            return;
        }
        // `SV_DeactivateServer` (`sv_init.c:681-720`): the clients first (bots dropped, the rest back to connected).
        self.inactivate_clients(game);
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
        // `Mem_EmptyPool( svgame.stringspool )` (`sv_init.c:705`): the map's strings go with it. Strings the game
        // allocated before the first map (in `GameInit`) live until the first deactivation, as in C.
        self.store.clear_strings();
    }

    /// One server frame with no commands.
    pub fn frame<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.frame_with(game, &[]);
    }

    /// One server frame as if the host clock had moved by exactly [`Settings::frame_time`]; each command is
    /// `(client, command, random seed)`. For tests and fixed replays; see [`Engine::server_frame`].
    pub fn frame_with<G>(&mut self, game: &mut G, cmds: &[(ClientId, csrs_game::UserCmd, u32)])
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ft = self.settings.frame_time;
        let host = time::HostFrame { realtime: self.realtime + ft, frametime: ft };
        self.server_frame(game, host, cmds);
    }

    /// One server frame in the C order (`Host_ServerFrame`, `sv_main.c:754-797`), for a host frame its
    /// [`time::HostTimer`] decided to run:
    /// 1. the simulation clock takes the host frame (or accumulates it, with `sv_fps`), and the frame length is
    ///    published to the game;
    /// 2. `SV_CheckCmdTimes` clamps `sv_fps`;
    /// 3. the clients' commands run (`SV_ReadPackets` → `SV_RunCmd`), on the frame's simulation time;
    /// 4. `SV_RunGameFrame`: `SV_Physics` once with the host frame's length, or as many fixed `sv_fps` steps as
    ///    the accumulator holds (none is possible: then the frame ends here, as in C, with nothing sent);
    /// 5. `SV_PrepWorldFrame`: one-frame effect bits cleared.
    ///
    /// The transport's parts of the frame (reading packets, movevars, timeouts, sending) attach at 3 and between 4
    /// and 5.
    pub fn server_frame<G>(&mut self, game: &mut G, host: time::HostFrame, cmds: &[(ClientId, csrs_game::UserCmd, u32)])
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        if !self.frame_begin(host) {
            return;
        }
        for (c, cmd, seed) in cmds {
            pmove::run_cmd(self, game, *c, cmd, *seed);
            self.deliver_freed(game);
        }
        self.update_movevars();
        if !self.frame_simulate(game) {
            return;
        }
        self.frame_end();
    }

    /// The frame's start: host time taken, the simulation clock advanced or accumulated, the frame length published,
    /// `SV_CheckCmdTimes`. `false` when no map is active (nothing else runs).
    pub(crate) fn frame_begin(&mut self, host: time::HostFrame) -> bool {
        self.realtime = host.realtime;
        if self.state != State::Active {
            return false;
        }
        let sv_fps = self.settings.sv_fps;
        let mut clock = time::SimClock { time: self.time, frametime: self.frametime, residual: self.time_residual };
        clock.begin(sv_fps, host.frametime, self.simulating || self.state != State::Active);
        self.frametime = clock.frametime;
        self.time_residual = clock.residual;
        self.globals_frametime = self.frametime;
        self.settings.sv_fps = time::clamp_sv_fps(sv_fps);
        self.check_cmd_times();
        true
    }

    /// `SV_RunGameFrame`: `false` when no physics step ran (then nothing is sent and the frame ends).
    pub(crate) fn frame_simulate<G>(&mut self, game: &mut G) -> bool
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.run_game_frame(game)
    }

    /// The frame's end after the network sent: `SV_PrepWorldFrame`.
    pub(crate) fn frame_end(&mut self) {
        self.prep_world_frame();
    }

    /// `SV_CheckCmdTimes` (`sv_main.c:247-292`): once a second of host time, each spawned client's command clock is
    /// compared with host time; a client more than `clockwindow` ahead has its commands refused until host time
    /// catches up. Not in single player.
    fn check_cmd_times(&mut self) {
        if self.settings.max_clients <= 1 || self.realtime - self.cmd_times_reset < 1.0 {
            return;
        }
        self.cmd_times_reset = self.realtime;
        let realtime = self.realtime;
        for cl in self.clients.iter_mut().filter(|c| c.active) {
            cl.cmd_clock.check(realtime, client::CLOCK_WINDOW);
        }
    }

    /// One `clc_move` from a spawned client (`SV_ParseClientMove`, `sv_client.c:3341-3459`), with the netchan's
    /// loss count (`net_drop`) and incoming sequence: the decision is [`client::plan_move`]; this applies it.
    pub fn client_move<G>(&mut self, game: &mut G, c: ClientId, mv: &client::ClientMove, net_drop: i32, incoming_sequence: u32)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let old = self.current_client.replace(c);
        self.client_move_as_current(game, c, mv, net_drop, incoming_sequence);
        self.current_client = old;
    }

    fn client_move_as_current<G>(&mut self, game: &mut G, c: ClientId, mv: &client::ClientMove, net_drop: i32, incoming_sequence: u32)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        let i = c.entity_index() as usize;
        let Some(cl) = self.clients.get(ci) else { return };
        let spawned = cl.active && self.in_use(i);
        let (frozen, fixangle) = if spawned {
            let r = self.rec(i);
            (r.flags().contains(EntFlags::FROZEN), r.fixangle() != 0)
        } else {
            (false, false)
        };
        let cx = client::MoveContext { net_drop, incoming_sequence, spawned, paused: self.paused, frozen, fixangle };
        let plan = client::plan_move(mv, &cx, cl.lastcmd.msec);
        let before = (self.move_log.is_some() && spawned).then(|| {
            self.move_diag = MoveDiag::default();
            self.rec(i).origin()
        });
        if plan.drop_client {
            self.drop_client(game, c);
            return;
        }
        if plan.ignored {
            return;
        }
        if let Some(l) = plan.packet_loss {
            self.clients[ci].packet_loss = l;
        }
        if let Some(a) = plan.v_angle {
            self.rec_mut(i).set_v_angle(a);
        }
        self.clients[ci].timebase = self.time + self.frametime - plan.runcmd_time;
        for (cmd, seed) in &plan.runs {
            let cmd = cmd.unwrap_or(self.clients[ci].lastcmd);
            pmove::run_cmd(self, game, c, &cmd, *seed as u32);
            self.deliver_freed(game);
        }
        if !self.clients[ci].active {
            return;
        }
        if let Some(l) = plan.lastcmd {
            self.clients[ci].lastcmd = l;
        }
        if let Some(o0) = before {
            self.log_move(ci, i, mv, &plan, net_drop, incoming_sequence, o0);
        }
        // "g-cont. yes we using svgame.globals->time instead of sv.time": a studio player's animtime may not run
        // ahead of the game clock plus one frame.
        if self.in_use(i) && matches!(self.model_of(i), Some(ModelRef::Studio(_))) {
            let limit = f64::from(self.globals_time as f32) + self.frametime;
            let r = self.rec_mut(i);
            if f64::from(r.animtime()) > limit {
                r.set_animtime(limit as f32);
            }
        }
    }

    /// Turns the move log on or off (PT phase 2 diagnostics); [`Engine::take_move_log`] drains it.
    pub fn set_move_log(&mut self, on: bool) {
        self.move_log = on.then(Vec::new);
    }

    /// Test hook (R3 negative control): every rewound player is put back 1/8 unit off along x, which the move log's
    /// restoration check must report. Never set outside tests.
    pub fn inject_unlag_restore_fault(&mut self) {
        self.unlag_restore_fault = true;
    }

    /// The move log's lines since the last call.
    pub fn take_move_log(&mut self) -> Vec<String> {
        self.move_log.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// One move packet, as run: host and game time, the netchan's sequence and drop count, the packet's backups and
    /// new commands (each new command's `msec`, pitch and yaw, oldest first), how many runs the plan made (backups
    /// replayed included), how many ran and how many the clock gate refused, the origin before and after, the
    /// velocity after, the newest command's movement and buttons, the player's `deadflag` and observer mode
    /// (`iuser1`), the rewind's counters, and the client's latency as the server measures it (`cl->latency`).
    #[allow(clippy::too_many_arguments)]
    fn log_move(&mut self, ci: usize, i: usize, mv: &client::ClientMove, plan: &client::MovePlan, net_drop: i32, seq: u32, o0: Vec3) {
        let new = &mv.cmds[mv.cmds.len() - usize::from(mv.numcmds)..];
        let ms: Vec<String> = new.iter().map(|c| c.msec.to_string()).collect();
        let ang: Vec<String> = new.iter().map(|c| format!("[{:.3},{:.3}]", c.viewangles[0], c.viewangles[1])).collect();
        let (o1, v1, dead, obs) = if self.in_use(i) {
            let r = self.rec(i);
            (r.origin(), r.velocity(), r.deadflag(), r.iuser()[0])
        } else {
            (o0, [0.0; 3], 0, 0)
        };
        let last = new.last().copied().unwrap_or_default();
        let d = self.move_diag;
        let line = format!(
            "{{\"t\":{:.4},\"sv\":{:.4},\"c\":{ci},\"seq\":{seq},\"drop\":{net_drop},\"nb\":{},\"nc\":{},\"ms\":[{}],\"ang\":[{}],\"runs\":{},\"ran\":{},\"refused\":{},\"o0\":[{:.2},{:.2},{:.2}],\"o1\":[{:.2},{:.2},{:.2}],\"v1\":[{:.1},{:.1},{:.1}],\"fm\":{},\"sm\":{},\"b\":{},\"dead\":{dead},\"obs\":{obs},\"lc\":[{},{},{},{}],\"lat\":{:.4}}}",
            self.realtime, self.time, mv.numbackup, mv.numcmds, ms.join(","), ang.join(","), plan.runs.len(), d.ran, d.refused,
            o0[0], o0[1], o0[2], o1[0], o1[1], o1[2], v1[0], v1[1], v1[2], last.forwardmove, last.sidemove, last.buttons, d.rewound, d.restored, d.left, d.mismatch, self.clients[ci].net.latency
        );
        if let Some(log) = self.move_log.as_mut() {
            log.push(line);
        }
    }

    /// `SV_DropClient` (`sv_client.c:641-712`), the game's part: `ClientDisconnect`, then the slot is no longer
    /// active. (The network part, `svc_disconnect` and the zombie timer, belongs to the transport layer.)
    pub fn drop_client<G>(&mut self, game: &mut G, c: ClientId)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        if !self.clients.get(ci).is_some_and(|cl| cl.active) {
            return;
        }
        let i = c.entity_index() as usize;
        self.event(game, "dll.ClientDisconnect", Some(i), |g, cx| g.client_disconnect(cx, c));
        self.deliver_freed(game);
        let cl = &mut self.clients[ci];
        cl.active = false;
        cl.fake = false;
        cl.cmd_clock = client::CmdClock::default();
    }

    /// `SV_RunGameFrame` (`sv_main.c:678-707`) for a dedicated server, which always simulates.
    fn run_game_frame<G>(&mut self, game: &mut G) -> bool
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.simulating = true;
        let sv_fps = self.settings.sv_fps;
        if sv_fps != 0.0 {
            let step = time::SimClock::fixed_step(sv_fps);
            let mut n = 0u32;
            while self.time_residual >= step {
                self.frametime = step;
                phys::physics(self, game);
                self.deliver_freed(game);
                self.time_residual -= step;
                self.time += step;
                n += 1;
            }
            n != 0
        } else {
            phys::physics(self, game);
            self.time += self.frametime;
            self.deliver_freed(game);
            true
        }
    }

    /// `SV_PrepWorldFrame` (`sv_main.c:626-638`): `EF_MUZZLEFLASH` and `EF_NOINTERP` last one frame. (CS has no
    /// `pfnPrepWorldFrame`.)
    fn prep_world_frame(&mut self) {
        for i in 1..self.num_entities {
            if self.slots[i].free {
                continue;
            }
            if let Some(r) = self.store.get_mut(i) {
                let fx = r.effects();
                if fx & (EF_MUZZLEFLASH | EF_NOINTERP) != 0 {
                    r.set_effects(fx & !(EF_MUZZLEFLASH | EF_NOINTERP));
                }
            }
        }
    }

    /// A client joins at once: `ClientConnect`, then `ClientPutInServer` (fake clients and tests; a network
    /// client goes through [`net::NetServer`], which calls the steps at their sign-on points).
    pub fn connect<G>(&mut self, game: &mut G, c: ClientId, name: &str) -> Result<EntityId, String>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.client_connect(game, c, name)?;
        self.put_in_server(game, c);
        Ok(self.id_of(c.entity_index() as usize))
    }

    /// `SV_ConnectClient`'s game part: `ClientConnect`, which may refuse with a reason.
    pub fn client_connect<G>(&mut self, game: &mut G, c: ClientId, name: &str) -> Result<(), String>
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
        self.clients[usize::from(c.0)].name = name.to_owned();
        Ok(())
    }

    /// `SV_PutClientInServer` (`sv_client.c:1340-1385`), at `spawn`: the edict cleared again, the client's clocks
    /// reset, then `ClientPutInServer`. Answers the game's `cdAudioTrack`, which this clears (0: none; the transport
    /// sends it, [`Engine::net_spawn`]).
    pub fn put_in_server<G>(&mut self, game: &mut G, c: ClientId) -> i32
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let i = c.entity_index() as usize;
        let Some(cl) = self.clients.get_mut(usize::from(c.0)) else { return 0 };
        cl.active = true;
        cl.timebase = self.time;
        cl.cmd_clock = client::CmdClock { connecttime: self.realtime, ..client::CmdClock::default() };
        cl.lastcmd = csrs_game::UserCmd::default();
        let name = cl.name.clone();
        self.init_edict(i);
        let netname = self.store.alloc_string(&name);
        let r = self.rec_mut(i);
        r.set_flags(EntFlags(0));
        r.set_netname(netname);
        r.set_colormap(i as i32);
        self.globals_time = self.time;
        self.event(game, "dll.ClientPutInServer", Some(i), |g, cx| g.client_put_in_server(cx, c));
        let track = game.take_cd_audio_track();
        // `pViewEntity = NULL`, then the userinfo and the movevars go out again at the next frame (they may have
        // changed while the client connected).
        let n = &mut self.clients[usize::from(c.0)].net;
        n.view_entity = None;
        n.resend_userinfo = true;
        n.resend_movevars = true;
        track
    }

    /// `SV_Begin_f` (`sv_client.c:2175-2193`): the command clock starts at host time, and this fork runs
    /// `PlayerPreThink` once so the game advances its joining state without waiting for a move.
    pub fn begin<G>(&mut self, game: &mut G, c: ClientId)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let i = c.entity_index() as usize;
        let Some(cl) = self.clients.get_mut(usize::from(c.0)) else { return };
        cl.cmd_clock.connecttime = self.realtime;
        if self.in_use(i) {
            self.event(game, "dll.PlayerPreThink", Some(i), |g, cx| g.pre_think(cx, c));
            self.deliver_freed(game);
        }
    }

    /// A string command that is not the engine's: the game's `ClientCommand`.
    pub fn client_command<G>(&mut self, game: &mut G, c: ClientId, text: &str)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let i = c.entity_index() as usize;
        if self.in_use(i) {
            let old = self.current_client.replace(c);
            self.event(game, "dll.ClientCommand", Some(i), |g, cx| g.client_command(cx, c, text));
            self.current_client = old;
            self.deliver_freed(game);
        }
    }

    /// `SV_Kill_f` (`sv_client.c:1994-2014`): a spawned client still alive gets the game's `ClientKill`; otherwise the
    /// client is told why not.
    pub fn client_kill<G>(&mut self, game: &mut G, c: ClientId)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let i = c.entity_index() as usize;
        if !self.in_use(i) {
            return;
        }
        let why = if self.clients[usize::from(c.0)].net.state != msg::NetState::Spawned {
            Some("Can't suicide - not connected!\n")
        } else if self.rec(i).health() <= 0.0 {
            Some("Can't suicide - already dead!\n")
        } else {
            None
        };
        if let Some(text) = why {
            if let Some(t) = self.tables.as_ref() {
                csrs_msg::svc::write(&mut self.clients[usize::from(c.0)].net.reliable, t, &csrs_msg::svc::Svc::Print(csrs_msg::Text::new(text.as_bytes())));
            }
            return;
        }
        let old = self.current_client.replace(c);
        self.event(game, "dll.ClientKill", Some(i), |g, cx| g.client_kill(cx, c));
        self.current_client = old;
        self.deliver_freed(game);
    }

    /// `SV_WaterMove`'s sounds (`sv_move.c:151-156`, `:186-191`): a random `pl_wade` on `CHAN_BODY`.
    pub(crate) fn entity_water_sound(&mut self, i: usize, _enter: bool) {
        let k = self.rng.random_long(0, ENTITY_WATER.len() as i32 - 1);
        if let Some(s) = ENTITY_WATER.get(k as usize) {
            let ent = self.id_of(i);
            self.start_sound(SoundEvent { ent, channel: CHAN_BODY, sample: (*s).to_owned(), volume: 1.0, attenuation: 0.8, flags: 0, pitch: 100 }, None);
        }
    }

    /// `SoundList_GetRandom` + `SV_StartSound` for the water transition sounds (one draw even for a single entry).
    pub(crate) fn water_sound(&mut self, i: usize, enter: bool) {
        let list = if enter { PLAYER_WATER_ENTER } else { PLAYER_WATER_EXIT };
        let k = self.rng.random_long(0, list.len() as i32 - 1);
        if let Some(s) = list.get(k as usize) {
            let ent = self.id_of(i);
            self.start_sound(SoundEvent { ent, channel: 0, sample: (*s).to_owned(), volume: 1.0, attenuation: 0.8, flags: 0, pitch: 100 }, None);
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

/// The worldspawn's WADs and how many of the map's external textures each provides (`Mod_LoadEntities`'s `wad`
/// key handler, `mod_bmodel.c:2262-2290`; `Mod_LoadTextureData`'s count on a dedicated server, `:2836-2852`): each
/// `;`-separated entry, reduced to its file name, kept if it ends in `.wad` and the file exists; then every texture
/// whose pixels are not in the BSP counts once for the last listed WAD that has it (`r_wadtextures` is 0).
pub(crate) fn wad_usage(lump: &[u8], bsp: &csrs_bsp::Bsp, files: &dyn Resources) -> Vec<(String, u32)> {
    let text = String::from_utf8_lossy(lump);
    let Some(value) = lump::worldspawn_value(&text, "wad") else { return Vec::new() };
    let mut wads: Vec<(String, u32, Vec<String>)> = Vec::new();
    for entry in value.split(';') {
        let entry = entry.replace('\\', "/");
        if entry.trim().is_empty() {
            continue;
        }
        let name = entry.rsplit('/').next().unwrap_or("").to_owned();
        if !name.to_ascii_lowercase().ends_with(".wad") {
            continue;
        }
        if let Some(data) = files.load(&name) {
            wads.push((name, 0, resources::wad_lump_names(&data)));
        }
    }
    for t in &bsp.textures {
        let n = String::from_utf8_lossy(t.name()).to_ascii_lowercase();
        if !t.external || (n.starts_with("sky") && t.height > 0 && t.width / t.height == 2) {
            continue;
        }
        if let Some(w) = wads.iter_mut().rev().find(|w| w.2.contains(&n)) {
            w.1 += 1;
        }
    }
    wads.into_iter().map(|(n, u, _)| (n, u)).collect()
}
