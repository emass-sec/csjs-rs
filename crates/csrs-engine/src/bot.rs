// SPDX-License-Identifier: GPL-3.0-or-later
//! Fake clients (S4 task 6a): players the game library makes and drives itself, with no network transport. Bots
//! are the use: ReGameDLL's bot manager calls `pfnCreateFakeClient` (`SV_FakeConnect`) and then, every frame from
//! its `StartFrame`, `pfnRunPlayerMove` for each bot.
//!
//! **The generator.** `pfnRunPlayerMove` draws the command's random seed (`COM_RandomLong(0, 0x7fffffff)`,
//! `sv_game.c:3822`) *before* `SV_RunCmd`, whose clock gate may still refuse the command, and a refused command never
//! reaches the game's `CmdStart`, where the seed would show. Task 5c-4 found 11 draws per bot it could not place;
//! task 6a traced the C engine's generator directly (`refs/patches/engine-rngtrace.patch`): every one of them is such
//! a seed, and the same order is reproduced here by drawing at the same point. Network clients never come here
//! (their seed comes with the command from `plan_move`, `client.rs`).
//!
//! **Why commands get refused.** `SV_FakeConnect` zeroes the slot and never sets `connecttime`. The once-a-second
//! `SV_CheckCmdTimes` then starts the clock at its first look (`client::CmdClock::check`) and compares all the
//! command time the bot ran since joining with zero host time: if that is more than `clockwindow` (0.5 s), the
//! bot's commands are refused for the next 0.5 s of host time, one per frame. In the traced sessions both bots had
//! run 880 ms of commands by the first check, so each lost 50 commands (at 100 frames a second).
//!
//! **From inside the game (S4 task 9).** ReGameDLL's bot manager calls `pfnCreateFakeClient` and `pfnRunPlayerMove`
//! from inside its own calls (`StartFrame`, a `bot_add` command); the context runs them through
//! [`Engine::nested`](crate::nested), which hands the game events they reach to the legacy hooks. A fake client is
//! dropped by a `kick` ([`Engine::drop_fake`]): `SV_DropClient`'s path for one, its slot a zombie until the next
//! timeout check frees it.

use csrs_game::{ClientId, EntFlags, EntityId, EntityStore, Game, Record};

use crate::cx::Cx;
use crate::info;
use crate::msg::NetState;
use crate::signon::ClientNet;
use crate::Engine;

pub use csrs_game::BotMove;

/// Why `pfnRunPlayerMove` did nothing (C returns quietly in both cases, before drawing the seed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRun {
    /// `SV_ClientFromEdict(.., true)` found no spawned client for the edict.
    NotSpawned,
    /// "only fakeclients allows" (`sv_game.c:3803`).
    NotFake,
}

impl<S: EntityStore> Engine<S> {
    /// `SV_FindEmptySlot` (`sv_client.c:284-293`): the first slot that is `cs_free`, which here means no transport
    /// client (connecting, playing or a zombie) and no fake client.
    pub fn find_empty_slot(&self) -> Option<ClientId> {
        self.clients.iter().position(|cl| cl.net.state == NetState::Free && !cl.active).map(|ci| ClientId(ci as u8))
    }

    /// `SV_FakeConnect` (`sv_client.c:538-583`): a fake client in the first free slot, spawned at once, with a
    /// fixed userinfo (`name`, or `Bot` for an empty one; model `gordon`; colours 1), which goes through
    /// `SV_UserinfoChanged` and so through the game's `ClientUserInfoChanged`; then the edict marked `FL_CLIENT |
    /// FL_FAKECLIENT`. `None` when the server is full. The game's `ClientConnect` and `ClientPutInServer` are not
    /// called: the game calls its own (ReGameDLL's bot code does).
    pub fn fake_connect<G>(&mut self, game: &mut G, name: &str) -> Option<EntityId>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let c = self.find_empty_slot()?;
        let ci = usize::from(c.0);
        let name = if name.trim().is_empty() { "Bot" } else { name };
        let mut ui = String::new();
        for (k, v) in [("name", name), ("model", "gordon"), ("topcolor", "1"), ("bottomcolor", "1")] {
            ui = info::set_value_for_key(&ui, k, v, info::MAX_INFO_STRING).unwrap_or(ui);
        }
        // `memset( cl, 0, sizeof( *cl ))`: every clock zero (so `connecttime` too), then spawned and fake.
        let userid = self.next_userid;
        self.next_userid += 1;
        let realtime = self.realtime;
        self.clients[ci] = crate::Client {
            active: true,
            fake: true,
            net: ClientNet { state: NetState::Free, userinfo: ui, userid, connection_started: realtime, ..ClientNet::default() },
            ..crate::Client::default()
        };
        self.userinfo_changed(game, ci);
        self.clients[ci].net.resend_userinfo = true;
        let i = c.entity_index() as usize;
        if self.in_use(i) {
            let r = self.rec_mut(i);
            r.set_flags(r.flags() | EntFlags::CLIENT | EntFlags::FAKECLIENT);
        }
        Some(self.id_of(i))
    }

    /// The game's own `ClientPutInServer` for a fake client, without the engine's `SV_PutClientInServer` (which
    /// resets the client's clocks and last command: C never runs it for a fake client). ReGameDLL's bot code and
    /// the spy's director call the game's function directly after `pfnCreateFakeClient`; a host or test that plays
    /// that part calls this.
    pub fn game_put_in_server<G>(&mut self, game: &mut G, c: ClientId)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let i = c.entity_index() as usize;
        if self.clients.get(usize::from(c.0)).is_some_and(|cl| cl.fake) {
            self.globals_time = self.time;
            self.event(game, "dll.ClientPutInServer", Some(i), |g, cx| g.client_put_in_server(cx, c));
            self.deliver_freed(game);
        }
    }

    /// `pfnRunPlayerMove` (`sv_game.c:3795-3829`): one command for a fake client. The client's `timebase` is set
    /// back by the command's length from the end of this frame, the seed is drawn, the command goes through
    /// `SV_RunCmd` (the clock gate, the 50 ms split, `CmdStart` through `CmdEnd`), and it becomes the client's
    /// `lastcmd` whether it ran or not.
    pub fn run_player_move<G>(&mut self, game: &mut G, c: ClientId, mv: &BotMove) -> Result<(), NotRun>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let old = self.current_client.replace(c);
        let r = self.run_player_move_as_current(game, c, mv);
        self.current_client = old;
        r
    }

    fn run_player_move_as_current<G>(&mut self, game: &mut G, c: ClientId, mv: &BotMove) -> Result<(), NotRun>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        let cl = self.clients.get(ci).filter(|cl| cl.spawned()).ok_or(NotRun::NotSpawned)?;
        if !cl.fake {
            return Err(NotRun::NotFake);
        }
        self.clients[ci].timebase = (self.time + self.frametime) - f64::from(mv.msec) / 1000.0;
        let cmd = mv.usercmd();
        // Drawn before the gate: a refused command still takes its step of the generator.
        let seed = self.rng.random_long(0, 0x7fff_ffff);
        crate::pmove::run_cmd(self, game, c, &cmd, seed as u32);
        self.deliver_freed(game);
        self.clients[ci].lastcmd = cmd;
        Ok(())
    }

    /// `SV_DropClient` (`sv_client.c:641-712`) for a fake client: the game's `ClientDisconnect` (it is spawned), no
    /// network part, the slot a zombie with its name and userinfo cleared, the other clients told
    /// (`SV_FullClientUpdate` to `sv.reliable_datagram`). The zombie is freed at the next timeout check
    /// (`SV_CheckTimeouts`, `sv_main.c:532-535`; [`Engine::free_fake_zombies`]).
    pub fn drop_fake<G>(&mut self, game: &mut G, c: ClientId)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        if !self.clients.get(ci).is_some_and(|cl| cl.fake && cl.active) {
            return;
        }
        self.drop_client(game, c);
        let cl = &mut self.clients[ci];
        cl.name.clear();
        cl.physinfo.clear();
        let userid = cl.net.userid;
        cl.net = ClientNet { state: NetState::Zombie, userid, ..ClientNet::default() };
        let mut w = std::mem::replace(&mut self.reliable_datagram, csrs_bitio::BitWriter::new(0));
        self.full_client_update(game, ci, &mut w);
        self.reliable_datagram = w;
    }

    /// The timeout check's part for slots with no connection (`SV_CheckTimeouts`): a dropped fake client's zombie
    /// becomes free. The transport layer calls it where it frees its own zombies.
    pub fn free_fake_zombies(&mut self, connected: impl Fn(usize) -> bool) {
        for (ci, cl) in self.clients.iter_mut().enumerate() {
            if cl.net.state == NetState::Zombie && !cl.active && !connected(ci) {
                cl.net.state = NetState::Free;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! The engine-side checks; the generator order against the C engine's trace is
    //! `crates/csrs-spy/src/rngtrace.rs` and the `rng_trace` example.
    use crate::client::CLOCK_WINDOW;

    #[test]
    fn a_fake_clients_first_clock_check_refuses_it_for_one_window_if_it_ran_ahead() {
        // The traced session: commands from host time 1.13, the first check at 2.0015 with 880 ms run.
        let mut k = crate::client::CmdClock { cmdtime: 0.880, ..Default::default() };
        k.check(2.0015, CLOCK_WINDOW);
        assert_eq!(k.connecttime, 2.0015);
        assert_eq!(k.ignorecmdtime, 2.0015 + f64::from(CLOCK_WINDOW));
        // Refused until host time passes 2.5015 (C's last refused command was at 2.4967, the next ran at 2.5066),
        // and a fake client's refusals are not reported.
        assert!(!k.admit(10, 2.4967, false));
        assert_eq!((k.warned, k.warns), (false, 0));
        assert!(k.admit(10, 2.5066, false));
    }

    #[test]
    fn a_network_clients_refusal_is_reported_once() {
        let mut k = crate::client::CmdClock { connecttime: 1.0, ignorecmdtime: 5.0, ..Default::default() };
        assert!(!k.admit(10, 4.0, true));
        assert!(!k.admit(10, 4.1, true));
        assert_eq!((k.warned, k.warns), (true, 1));
    }

    #[test]
    fn a_bot_command_without_a_seed_value_is_still_a_draw() {
        // What `run_player_move` does to the generator, whether the gate refuses or not: one draw of the full range.
        let mut a = csrs_game::XashRng::new(99);
        let mut b = a.clone();
        let _seed = a.random_long(0, 0x7fff_ffff);
        b.next_raw();
        assert_eq!(a.state().0, b.state().0);
    }
}
