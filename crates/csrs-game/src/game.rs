// SPDX-License-Identifier: GPL-3.0-or-later
//! Game events: what the engine calls (`docs/game-interface.md`, section 9): load, frame, entity and per-command
//! events (5b), then the client and network events (5c).
//!
//! Every event gets `&mut self` and the engine's context for exactly that call. The engine never calls an event
//! while another one is running (rule G3: no re-entry); `csrs-engine` checks that in debug builds.

use crate::context::{Context, Query, TraceResult};
use crate::id::{ClientId, EntityId};
use crate::movement::{BotMove, PlayerMoveState, UserCmd};
use crate::net::{self, ClientData, EntityState, PackCandidate, ViewSets, WeaponData};
use crate::types::{ModelIndex, Vec3};

/// What `spawn` asks of the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spawned {
    Keep,
    /// ReGameDLL's `-1`: the engine frees the entity unless it is already marked `FL_KILLME` (`sv_game.c:5083-5091`).
    Reject,
}

pub trait Game<C: Context> {
    // ---- load and lifecycle ----
    /// `GameInit`, `RegisterEncoders`, `PM_Init`, once per server.
    fn init(&mut self, _cx: &mut C) {}
    /// `GetHullBounds` (pure): `None` keeps the engine's default for that hull.
    fn hull_bounds(&self, _hull: usize) -> Option<(Vec3, Vec3)> {
        None
    }
    /// The start of a map load, before its entities (`SV_ClearGameState`'s `ResetGlobalState` and `SV_SpawnServer`'s
    /// `GetGameDescription`, `sv_save.c:2023-2029`, `sv_init.c:966`). The previous map is already deactivated.
    fn map_start(&mut self, _cx: &mut C) {}
    /// The class step of map load (the C engine's `dlsym` of the class name). The slot exists, cleared, with
    /// `classname` set by the engine; the game creates its object. `false`: unknown class, the engine frees the slot.
    fn create(&mut self, cx: &mut C, e: EntityId, classname: &str) -> bool;
    /// `KeyValue` for one map key (after `create`); `true` when handled.
    fn key_value(&mut self, _cx: &mut C, _e: EntityId, _key: &str, _value: &str) -> bool {
        false
    }
    fn spawn(&mut self, cx: &mut C, e: EntityId) -> Spawned;
    /// `ServerActivate`.
    fn activate(&mut self, _cx: &mut C, _max_clients: u8) {}
    /// `ServerDeactivate`, before the engine frees every entity of the map.
    fn deactivate(&mut self, _cx: &mut C) {}

    // ---- simulation ----
    fn start_frame(&mut self, _cx: &mut C) {}
    /// The bot-command contract (S4-R R9, D35; `docs/bot-commands.md`): the commands this game's bots run this frame,
    /// in the order given, asked right after [`Game::start_frame`]. That is where C's bot manager runs its bots, from
    /// inside `StartFrame`, after the round logic and before entity physics (`dlls/client.cpp:3965-3989`). The engine
    /// runs each as `RunPlayerMove` does (the seed drawn first, the clock gate, `CmdStart` to `CmdEnd`), calling
    /// this game back for the command's events. Asked only of a native game: a hosted library runs its bots itself.
    fn bot_commands(&mut self, _cx: &mut C) -> Vec<(ClientId, BotMove)> {
        Vec::new()
    }
    fn think(&mut self, _cx: &mut C, _e: EntityId) {}
    /// `Touch(e, other)` with the contact (a global in C).
    fn touch(&mut self, _cx: &mut C, _e: EntityId, _other: EntityId, _contact: &TraceResult) {}
    /// `Blocked(pusher, blocker)`.
    fn blocked(&mut self, _cx: &mut C, _e: EntityId, _other: EntityId) {}
    /// A slot the engine freed by itself (`FL_KILLME`, the end of a map): delivered at top level, in the order the
    /// frees happened, before any later event (rules R5, G3). Not sent for the game's own `remove`.
    fn entity_freed(&mut self, _cx: &mut C, _old: EntityId) {}

    // ---- clients ----
    fn client_connect(&mut self, _cx: &mut C, _c: ClientId, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn client_put_in_server(&mut self, _cx: &mut C, _c: ClientId) {}
    /// `globals->cdAudioTrack`, read and cleared at each client's `SV_PutClientInServer` (`sv_client.c:1366-1371`): the
    /// track the map's `worldspawn` names (its `sounds` key, ReGameDLL `world.cpp:463`), sent to the first client that
    /// spawns after the map loads as `cd loop`. 0: none.
    fn take_cd_audio_track(&mut self) -> i32 {
        0
    }
    /// `InconsistentFile`: a client's copy of a forced file differs. `Some(message)` drops the client (the message,
    /// when not empty, is printed to it first); `None` lets it stay. The default is the HLSDK game's: drop, naming
    /// the file (recalled from the HLSDK `client.cpp`, which also checks `mp_consistency` first).
    fn inconsistent_file(&mut self, _cx: &mut C, _c: ClientId, file: &str) -> Option<String> {
        Some(format!("Server is enforcing file consistency for {file}\n"))
    }
    fn client_disconnect(&mut self, _cx: &mut C, _c: ClientId) {}
    /// `ClientKill`: the client's `kill` command, once the engine has checked it may die (`SV_Kill_f`).
    fn client_kill(&mut self, _cx: &mut C, _c: ClientId) {}
    /// `ClientCommand`: a client's string command that is not one of the engine's (`SV_ExecuteClientCommand`).
    fn client_command(&mut self, _cx: &mut C, _c: ClientId, _text: &str) {}
    /// A console line from the engine's command buffer (S4 task 9; `Cmd_ExecuteString` finding a command the game
    /// registered): `true` when the game has the line's command and ran it. The engine runs its own commands and
    /// cvars for lines the game does not take. Called at the engine's command points (a console line between
    /// frames), never nested.
    fn server_command(&mut self, _cx: &mut C, _line: &str) -> bool {
        false
    }
    /// `ClientUserInfoChanged`, after the engine read the name, rate and update rate (`SV_UserinfoChanged`).
    fn userinfo_changed(&mut self, _cx: &mut C, _c: ClientId, _info: &str) {}

    // ---- one user command (sv_pmove.c:878-1003) ----
    fn cmd_start(&mut self, _cx: &mut C, _c: ClientId, _cmd: &UserCmd, _seed: u32) {}
    fn pre_think(&mut self, _cx: &mut C, _c: ClientId) {}
    /// `PM_Move`: the game runs its movement code on `mv` with the world from [`Context::move_world`].
    fn player_move(&mut self, cx: &mut C, c: ClientId, mv: &mut PlayerMoveState);
    fn post_think(&mut self, _cx: &mut C, _c: ClientId) {}
    fn cmd_end(&mut self, _cx: &mut C, _c: ClientId) {}
    /// `AllowLagCompensation` (`SV_ShouldUnlagForPlayer`, `sv_pmove.c:136-154`): whether the game allows the engine's
    /// lag compensation. The engine asks where C asks, during a command (S4 task 9): for each client edict copied into
    /// the movement lists, for a network client before its command, and again after it when the setup rewound
    /// (S4-R R3: the engine rewinds the other players for the command, `csrs-engine`'s `unlag` module).
    fn allow_lag_compensation(&mut self, _cx: &mut C) -> bool {
        true
    }

    // ---- the network frame (5c): queries only, the simulation cannot change (section 9) ----
    //
    // These get a [`Query`], not the [`Context`]: no field writes, no create or remove, no messages, no random
    // numbers. They keep `&mut self`, because a game may keep per-client network state of its own (ReGameDLL's
    // "recently in PVS" table). The defaults are the library mapping in [`crate::net`].

    /// `CreateBaseline` (and `CreateInstancedBaselines`, which CS leaves empty), once per entity at activation.
    /// `player`: a client slot; `player_model` is `models/player.mdl`'s index; `hull` the standing hull.
    fn baseline<Q: Query<Store = C::Store>>(&mut self, q: &mut Q, e: EntityId, player: bool, player_model: ModelIndex, hull: (Vec3, Vec3)) -> EntityState {
        q.ent(e).map(|r| net::default_baseline(r, e.index(), player, player_model, hull)).unwrap_or_default()
    }
    /// `SetupVisibility`, once per client per frame.
    fn setup_visibility<Q: Query<Store = C::Store>>(&mut self, q: &mut Q, viewer: ClientId) -> ViewSets {
        net::default_setup_visibility(q, viewer)
    }
    /// `AddToFullPack`, once per candidate entity per client per frame: `None` leaves it out of the client's frame.
    fn add_to_full_pack<Q: Query<Store = C::Store>>(&mut self, q: &mut Q, c: &PackCandidate, sets: &ViewSets) -> Option<EntityState> {
        net::default_add_to_full_pack(q, c, sets)
    }
    /// `UpdateClientData`; `local_weapons`: the client predicts its weapons (`cl_lw`).
    fn client_data<Q: Query<Store = C::Store>>(&mut self, q: &mut Q, c: ClientId, _local_weapons: bool) -> ClientData {
        net::default_client_data(q, c)
    }
    /// `GetWeaponData`, only for a client that predicts its weapons: `None` sends no weapon block.
    fn weapon_data<Q: Query<Store = C::Store>>(&mut self, _q: &mut Q, _c: ClientId) -> Option<Box<[WeaponData; net::MAX_WEAPONS]>> {
        None
    }
}
