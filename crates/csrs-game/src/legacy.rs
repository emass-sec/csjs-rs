// SPDX-License-Identifier: GPL-3.0-or-later
//! **Compatibility only.** The hooks through which the engine runs a C game library's code in the middle of its own
//! work, as the C engine does (`docs/game-interface.md`, section 20; review H2 and M7, decided D26).
//!
//! A native game never implements or installs this: it publishes data (`AbsBoxRule`) and receives top-level
//! notifications (`entity_freed`), and it is never re-entered (G3). The trait exists for `csrs-gamedll`, which hosts
//! ReGameDLL until S5 replaces it; when ReGameDLL goes, this module, the engine's one field holding it and its three
//! call sites go with it. Nothing else in the permanent interface (`Game`, `EntityStore`, `Context`) refers to it.
//!
//! **Lending, not withdrawing.** Every method gets a reborrow of the engine's own context, made for that call. An
//! implementation that calls into C publishes exactly that reborrow for the C call and nothing else, so every
//! re-entry from C works on a child of the engine's borrow (rule 4 of section 20.3). The engine re-reads its slot
//! state after each method returns.

use crate::context::Context;
use crate::record::EntityStore;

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
}
