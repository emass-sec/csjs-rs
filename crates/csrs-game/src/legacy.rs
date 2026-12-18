// SPDX-License-Identifier: GPL-3.0-or-later
//! **Compatibility only.** The hooks through which the engine runs a C game library's code in the middle of its own
//! work, as the C engine does (`docs/game-interface.md`, section 20; review H2 and M7, decided D26).
//!
//! A native game never implements or installs this: it publishes data (`AbsBoxRule`) and receives top-level
//! notifications (`entity_freed`), and it is never re-entered (G3). The trait exists for `csrs-gamedll`, which hosts
//! ReGameDLL until S5 replaces it; when ReGameDLL goes, this module, the engine's one field holding it and its four
//! call sites go with it. Nothing else in the permanent interface (`Game`, `EntityStore`, `Context`) refers to it.
//!
//! **Lending, not withdrawing.** Every method gets a reborrow of the engine's own context, made for that call. An
//! implementation that calls into C publishes exactly that reborrow for the C call and nothing else, so every
//! re-entry from C works on a child of the engine's borrow (rule 4 of section 20.3). The engine re-reads its slot
//! state after each method returns.

use crate::context::{Context, TraceResult};
use crate::id::{ClientId, EntityId};
use crate::movement::{PlayerMoveState, UserCmd};
use crate::record::EntityStore;

/// A game event the engine must deliver while it is already inside a call into the C game library (S4 task 9): the
/// library asks the engine for a service that calls the game back (`pfnRunPlayerMove` from its `StartFrame`, a
/// `kick` or a game command from its `ServerExecute`, `pfnCreateFakeClient`), as the C engine does. Only the events
/// those services reach are here; the engine stops the server on any other (fail-stop).
#[derive(Debug)]
pub enum NestedEvent<'a> {
    /// `pfnCmdStart`.
    CmdStart { client: ClientId, cmd: &'a UserCmd, seed: u32 },
    /// `pfnPlayerPreThink`.
    PreThink(ClientId),
    /// `pfnThink` (`SV_PlayerRunThink`).
    Think(EntityId),
    /// `pfnTouch` (`SV_Impact`, `SV_TouchLinks`).
    Touch { e: EntityId, other: EntityId, contact: &'a TraceResult },
    /// `pfnPM_Move`.
    PlayerMove { client: ClientId, state: &'a mut PlayerMoveState },
    /// `pfnPlayerPostThink`.
    PostThink(ClientId),
    /// `pfnCmdEnd`.
    CmdEnd(ClientId),
    /// `pfnClientUserInfoChanged` (`SV_FakeConnect`'s `SV_UserinfoChanged`).
    UserinfoChanged { client: ClientId, info: &'a str },
    /// `pfnClientDisconnect` (`SV_DropClient` for a `kick`).
    ClientDisconnect(ClientId),
    /// A console line: a command the game registered (`pfnAddServerCommand`) is called with the line tokenized;
    /// `handled` says whether the game had the command.
    /// `AllowLagCompensation`: the game's answer goes in `allow`.
    AllowLagCompensation { allow: &'a mut bool },
    ServerCommand { line: &'a str, handled: &'a mut bool },
}

pub trait LegacyHooks<S: EntityStore> {
    /// Called once, when the engine installs the hooks; the C adapter uses it to check that it was installed.
    fn attached(&self) {}

    /// `SV_FreePrivateData` (`sv_game.c:947-960`): the game's `OnFreeEntPrivateData` on the record as it is, then
    /// its private data freed and the pointer cleared. Called by `SV_InitEdict` and `SV_FreeEdict` while the slot is
    /// still in use and before its serial changes (`sv_game.c:969-1018`).
    fn free_private(&self, cx: &mut dyn Context<Store = S>, slot: usize);

    /// `pfnSetAbsBox` at a link (`sv_world.c:636`), after the unlink: `true` when the game wrote `absmin`/`absmax`
    /// itself; `false` lets the engine apply the record's `AbsBoxRule`.
    fn abs_box(&self, cx: &mut dyn Context<Store = S>, slot: usize) -> bool;

    /// A game event inside a nested engine service ([`NestedEvent`], S4 task 9), with the engine's reborrow lent for
    /// the call into C. `false`: the hooks do not deliver that event, and the engine stops the server.
    fn nested(&self, _cx: &mut dyn Context<Store = S>, _ev: NestedEvent<'_>) -> bool {
        false
    }
}
