// SPDX-License-Identifier: GPL-3.0-or-later
//! Game events: what the engine calls (`docs/game-interface.md`, section 9). This first slice has the load,
//! frame, entity and per-command events; network events come with the transport (5c).
//!
//! Every event gets `&mut self` and the engine's context for exactly that call. The engine never calls an event
//! while another one is running (rule G3: no re-entry); `csrs-engine` checks that in debug builds.

use crate::context::{Context, TraceResult};
use crate::id::{ClientId, EntityId};
use crate::movement::{PlayerMoveState, UserCmd};
use crate::types::Vec3;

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
    fn client_disconnect(&mut self, _cx: &mut C, _c: ClientId) {}
    /// `ClientCommand`: a client's string command that is not one of the engine's (`SV_ExecuteClientCommand`).
    fn client_command(&mut self, _cx: &mut C, _c: ClientId, _text: &str) {}

    // ---- one user command (sv_pmove.c:878-1003) ----
    fn cmd_start(&mut self, _cx: &mut C, _c: ClientId, _cmd: &UserCmd, _seed: u32) {}
    fn pre_think(&mut self, _cx: &mut C, _c: ClientId) {}
    /// `PM_Move`: the game runs its movement code on `mv` with the world from [`Context::move_world`].
    fn player_move(&mut self, cx: &mut C, c: ClientId, mv: &mut PlayerMoveState);
    fn post_think(&mut self, _cx: &mut C, _c: ClientId) {}
    fn cmd_end(&mut self, _cx: &mut C, _c: ClientId) {}
}
