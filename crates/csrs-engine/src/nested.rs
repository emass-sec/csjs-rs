// SPDX-License-Identifier: GPL-3.0-or-later
//! **Compatibility only.** Engine services the C game library asks for from inside a call into it, which call the
//! game back (S4 task 9; `docs/game-interface.md` 20.2, the fourth legacy call site planned there):
//! - `pfnRunPlayerMove` from the bot manager's `StartFrame` (`SV_RunCmd`: `CmdStart` ... `CmdEnd`);
//! - `pfnCreateFakeClient` (`SV_FakeConnect`'s `ClientUserInfoChanged`);
//! - `pfnServerExecute` (`Cbuf_Execute`: the game's own commands, a `kick`'s `ClientDisconnect`).
//!
//! The engine runs the service with a [`NestedGame`] as its game: every game event the service reaches goes to the
//! legacy hooks ([`csrs_game::LegacyHooks::nested`]) with the engine's reborrow, which the C adapter lends for the call
//! into C, so each re-entry works on a child of the borrow below it (rule 4). Any other event is a gap in the port,
//! and the server stops (fail-stop, as for an unsupported engine slot). The engine's re-entry check is set aside for
//! the service and restored after it; the call log shows the nested events one level deeper.
//!
//! A native game never gets here: it installs no legacy hooks, and its bots (S5) are its own code.

use std::rc::Rc;

use csrs_game::{ClientData, ClientId, EntityId, EntityState, EntityStore, Game, LegacyHooks, ModelIndex, NestedEvent, PackCandidate, PlayerMoveState, Query, Spawned, TraceResult, UserCmd, Vec3, ViewSets};

use crate::cx::Cx;
use crate::Engine;

/// The game for a nested service: the legacy hooks, event by event.
pub(crate) struct NestedGame<S: EntityStore> {
    hooks: Rc<dyn LegacyHooks<S>>,
}

/// An event no nested service should reach: the server stops.
fn unreachable_event(name: &str) -> ! {
    eprintln!("csrs-engine: the game event {name} was reached inside a nested engine service (RunPlayerMove, CreateFakeClient or ServerExecute), which does not deliver it; stopping");
    std::process::abort();
}

impl<S: EntityStore> NestedGame<S> {
    fn deliver(&self, cx: &mut Cx<'_, S>, name: &str, ev: NestedEvent<'_>) {
        if !self.hooks.nested(cx, ev) {
            unreachable_event(name);
        }
    }
}

impl<'a, S: EntityStore> Game<Cx<'a, S>> for NestedGame<S> {
    fn init(&mut self, _cx: &mut Cx<'a, S>) {
        unreachable_event("GameInit")
    }
    fn map_start(&mut self, _cx: &mut Cx<'a, S>) {
        unreachable_event("map_start")
    }
    fn create(&mut self, _cx: &mut Cx<'a, S>, _e: EntityId, _classname: &str) -> bool {
        unreachable_event("create")
    }
    fn key_value(&mut self, _cx: &mut Cx<'a, S>, _e: EntityId, _key: &str, _value: &str) -> bool {
        unreachable_event("KeyValue")
    }
    fn spawn(&mut self, _cx: &mut Cx<'a, S>, _e: EntityId) -> Spawned {
        unreachable_event("Spawn")
    }
    fn activate(&mut self, _cx: &mut Cx<'a, S>, _max_clients: u8) {
        unreachable_event("ServerActivate")
    }
    fn deactivate(&mut self, _cx: &mut Cx<'a, S>) {
        unreachable_event("ServerDeactivate")
    }
    fn start_frame(&mut self, _cx: &mut Cx<'a, S>) {
        unreachable_event("StartFrame")
    }
    fn think(&mut self, cx: &mut Cx<'a, S>, e: EntityId) {
        self.deliver(cx, "Think", NestedEvent::Think(e));
    }
    fn touch(&mut self, cx: &mut Cx<'a, S>, e: EntityId, other: EntityId, contact: &TraceResult) {
        self.deliver(cx, "Touch", NestedEvent::Touch { e, other, contact });
    }
    fn blocked(&mut self, _cx: &mut Cx<'a, S>, _e: EntityId, _other: EntityId) {
        unreachable_event("Blocked")
    }
    // `entity_freed` keeps the trait's default (nothing), which is what the C adapter's game does with it.
    fn client_connect(&mut self, _cx: &mut Cx<'a, S>, _c: ClientId, _name: &str) -> Result<(), String> {
        unreachable_event("ClientConnect")
    }
    fn client_put_in_server(&mut self, _cx: &mut Cx<'a, S>, _c: ClientId) {
        unreachable_event("ClientPutInServer")
    }
    fn inconsistent_file(&mut self, _cx: &mut Cx<'a, S>, _c: ClientId, _file: &str) -> Option<String> {
        unreachable_event("InconsistentFile")
    }
    fn client_disconnect(&mut self, cx: &mut Cx<'a, S>, c: ClientId) {
        self.deliver(cx, "ClientDisconnect", NestedEvent::ClientDisconnect(c));
    }
    fn client_kill(&mut self, _cx: &mut Cx<'a, S>, _c: ClientId) {
        unreachable_event("ClientKill")
    }
    fn client_command(&mut self, _cx: &mut Cx<'a, S>, _c: ClientId, _text: &str) {
        unreachable_event("ClientCommand")
    }
    fn server_command(&mut self, cx: &mut Cx<'a, S>, line: &str) -> bool {
        let mut handled = false;
        self.deliver(cx, "server_command", NestedEvent::ServerCommand { line, handled: &mut handled });
        handled
    }
    fn userinfo_changed(&mut self, cx: &mut Cx<'a, S>, c: ClientId, info: &str) {
        self.deliver(cx, "ClientUserInfoChanged", NestedEvent::UserinfoChanged { client: c, info });
    }
    fn cmd_start(&mut self, cx: &mut Cx<'a, S>, c: ClientId, cmd: &UserCmd, seed: u32) {
        self.deliver(cx, "CmdStart", NestedEvent::CmdStart { client: c, cmd, seed });
    }
    fn pre_think(&mut self, cx: &mut Cx<'a, S>, c: ClientId) {
        self.deliver(cx, "PlayerPreThink", NestedEvent::PreThink(c));
    }
    fn player_move(&mut self, cx: &mut Cx<'a, S>, c: ClientId, mv: &mut PlayerMoveState) {
        self.deliver(cx, "PM_Move", NestedEvent::PlayerMove { client: c, state: mv });
    }
    fn post_think(&mut self, cx: &mut Cx<'a, S>, c: ClientId) {
        self.deliver(cx, "PlayerPostThink", NestedEvent::PostThink(c));
    }
    fn cmd_end(&mut self, cx: &mut Cx<'a, S>, c: ClientId) {
        self.deliver(cx, "CmdEnd", NestedEvent::CmdEnd(c));
    }
    fn allow_lag_compensation(&mut self, cx: &mut Cx<'a, S>) -> bool {
        let mut allow = true;
        self.deliver(cx, "AllowLagCompensation", NestedEvent::AllowLagCompensation { allow: &mut allow });
        allow
    }
    fn baseline<Q: Query<Store = S>>(&mut self, _q: &mut Q, _e: EntityId, _player: bool, _player_model: ModelIndex, _hull: (Vec3, Vec3)) -> EntityState {
        unreachable_event("CreateBaseline")
    }
    fn setup_visibility<Q: Query<Store = S>>(&mut self, _q: &mut Q, _viewer: ClientId) -> ViewSets {
        unreachable_event("SetupVisibility")
    }
    fn add_to_full_pack<Q: Query<Store = S>>(&mut self, _q: &mut Q, _c: &PackCandidate, _sets: &ViewSets) -> Option<EntityState> {
        unreachable_event("AddToFullPack")
    }
    fn client_data<Q: Query<Store = S>>(&mut self, _q: &mut Q, _c: ClientId, _local_weapons: bool) -> ClientData {
        unreachable_event("UpdateClientData")
    }
}

impl<S: EntityStore> Engine<S> {
    /// Runs `f` (an engine service the game asked for during one of its calls) with the legacy hooks as its game,
    /// the re-entry check set aside, and restores it. `None`, with a console message, when no legacy hooks are
    /// installed (a native game is never re-entered).
    pub(crate) fn nested<R>(&mut self, what: &str, f: impl FnOnce(&mut Self, &mut NestedGame<S>) -> R) -> Option<R> {
        let Some(hooks) = self.legacy.clone() else {
            self.messages.push(format!("{what}: refused (it calls the game back, which only a C game library hosted with legacy hooks allows)"));
            return None;
        };
        let mut g = NestedGame { hooks };
        let was = std::mem::replace(&mut self.in_event, false);
        let r = f(self, &mut g);
        self.in_event = was;
        Some(r)
    }
}
