// SPDX-License-Identifier: GPL-3.0-or-later
//! Client commands: how the server turns one `clc_move` into the player commands it runs (S4 task 5c).
//!
//! Ported from `SV_ParseClientMove` (`sv_client.c:3341-3459`), `SV_EstablishTimeBase` (`sv_client.c:1102-1126`) and
//! the start of `SV_RunCmd` (`sv_pmove.c:878-925`). The rules, in the order the engine applies them:
//!
//! 1. The packet carries `numbackup` old commands and `numcmds` new ones, oldest first on the wire; C stores them
//!    newest first (`cmds[0]` is the newest). More than `CMD_MASK - 1` in all drops the client.
//! 2. `net_drop` is the netchan's count of packets lost before this one, less `numcmds - 1` (a packet that carries
//!    several new commands is not a loss).
//! 3. Nothing runs unless the client is spawned and the checksum (CRC32 over the move's bytes, keyed by the
//!    incoming sequence) matches.
//! 4. A paused server or a frozen player (`FL_FROZEN`) has its **new** commands zeroed (msec, movement and buttons;
//!    impulse too when frozen), its view angles set from each new command in turn (so the **oldest** new command
//!    wins), and no lost commands replayed. Otherwise the view angles come from the newest command, unless
//!    `fixangle` is set.
//! 5. The client's time base is set so that the commands about to run end exactly at `sv.time + sv.frametime`.
//! 6. Lost packets are made up for, if fewer than 24 were lost: first by repeating the **last command of the
//!    previous packet** (seed 0) while more were lost than backups were sent, then by running the backups, oldest
//!    first. Then the new commands, oldest first. A command's random seed is `incoming_sequence - i`.
//! 7. Each command then passes `SV_RunCmd`'s gate: while `ignorecmdtime` is ahead of host time (a client whose clock
//!    ran fast, `SV_CheckCmdTimes`), commands only add to `cmdtime`; and a command over 50 ms is run as two
//!    halves of `msec / 2` each (an odd millisecond is lost; the second half loses its impulse), recursively.
//!
//! The functions here are pure: the engine applies the plan ([`crate::Engine::client_move`]), and the oracle
//! (`crates/csrs-spy/examples/cmd_replay.rs`) replays captured packets through the same code.

use csrs_game::{UserCmd, Vec3};

/// `CMD_MASK` (`netchan.h`).
pub const CMD_MASK: usize = 63;
/// The loss above which nothing is made up for (`sv_client.c:3421`).
pub const MAX_REPLAYED_DROP: i32 = 24;
/// `net_clockwindow` default (`net_ws.c:149`).
pub const CLOCK_WINDOW: f32 = 0.5;

/// One `clc_move`, decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientMove {
    pub packet_loss: u8,
    pub numbackup: u8,
    pub numcmds: u8,
    /// Oldest first, as on the wire: `numbackup` backups, then `numcmds` new commands.
    pub cmds: Vec<UserCmd>,
    /// Whether `CRC32_BlockSequence` over the move's bytes matched its checksum byte.
    pub checksum_ok: bool,
}

/// The parts of the server state the decision reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveContext {
    /// `net_drop` from the netchan, before this function's adjustment.
    pub net_drop: i32,
    pub incoming_sequence: u32,
    pub spawned: bool,
    pub paused: bool,
    /// `SV_PlayerIsFrozen`: `FL_FROZEN` (a background map's freeze does not apply to a dedicated server).
    pub frozen: bool,
    pub fixangle: bool,
}

/// What `SV_ParseClientMove` decides for one packet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovePlan {
    /// Too many commands: `SV_DropClient`.
    pub drop_client: bool,
    /// Nothing else applies (not spawned, or the checksum failed).
    pub ignored: bool,
    pub packet_loss: Option<u8>,
    /// `v_angle` to set before any command runs.
    pub v_angle: Option<Vec3>,
    /// `SV_EstablishTimeBase`'s sum: the time base becomes `sv.time + sv.frametime - runcmd_time`.
    pub runcmd_time: f64,
    /// The commands to hand to `SV_RunCmd`, in order, with their random seeds. `None` means "the previous
    /// packet's last command" (`cl->lastcmd`), which the engine holds.
    pub runs: Vec<(Option<UserCmd>, i32)>,
    /// The newest command, kept as `cl->lastcmd` afterwards.
    pub lastcmd: Option<UserCmd>,
}

/// `SV_ParseClientMove`'s decision for one packet. `lastcmd_msec` is the previous packet's last command's `msec`.
pub fn plan_move(mv: &ClientMove, cx: &MoveContext, lastcmd_msec: u8) -> MovePlan {
    let numcmds = i32::from(mv.numcmds);
    let numbackup = i32::from(mv.numbackup);
    let total = numcmds + numbackup;
    let mut net_drop = cx.net_drop - (numcmds - 1);
    let mut plan = MovePlan::default();
    if !(0..CMD_MASK as i32).contains(&total) || mv.cmds.len() != total as usize {
        plan.drop_client = true;
        return plan;
    }
    if !cx.spawned || !mv.checksum_ok {
        plan.ignored = true;
        return plan;
    }
    plan.packet_loss = Some(mv.packet_loss);
    // C's cmds[i], newest first.
    let mut cmds: Vec<UserCmd> = mv.cmds.iter().rev().copied().collect();
    if cx.paused || cx.frozen {
        for c in cmds.iter_mut().take(numcmds as usize) {
            c.msec = 0;
            c.forwardmove = 0.0;
            c.sidemove = 0.0;
            c.upmove = 0.0;
            c.buttons = 0;
            if cx.frozen {
                c.impulse = 0;
            }
            plan.v_angle = Some(c.viewangles);
        }
        net_drop = 0;
    } else if !cx.fixangle {
        plan.v_angle = cmds.first().map(|c| c.viewangles);
    }
    plan.runcmd_time = establish_time_base(&cmds, net_drop, numbackup, numcmds, lastcmd_msec);
    let seq = cx.incoming_sequence as i32;
    if net_drop < MAX_REPLAYED_DROP {
        while net_drop > numbackup {
            plan.runs.push((None, 0));
            net_drop -= 1;
        }
        while net_drop > 0 {
            let i = numcmds + net_drop - 1;
            plan.runs.push((Some(cmds[i as usize]), seq.wrapping_sub(i)));
            net_drop -= 1;
        }
    }
    for i in (0..numcmds).rev() {
        plan.runs.push((Some(cmds[i as usize]), seq.wrapping_sub(i)));
    }
    plan.lastcmd = cmds.first().copied();
    plan
}

/// `SV_EstablishTimeBase`: the length of the commands about to run. Note that its first loop **assigns** the
/// repeated command's length rather than adding it, so several repeats count once: kept.
fn establish_time_base(cmds: &[UserCmd], dropped: i32, numbackup: i32, numcmds: i32, lastcmd_msec: u8) -> f64 {
    let mut t = 0.0f64;
    let mut dropped = dropped;
    if dropped < MAX_REPLAYED_DROP {
        while dropped > numbackup {
            t = f64::from(lastcmd_msec) / 1000.0;
            dropped -= 1;
        }
        while dropped > 0 {
            t += f64::from(cmds[(dropped + numcmds - 1) as usize].msec) / 1000.0;
            dropped -= 1;
        }
    }
    for i in (0..numcmds).rev() {
        t += f64::from(cmds[i as usize].msec) / 1000.0;
    }
    t
}

/// The commands `SV_RunCmd` actually runs for one handed to it, after halving (the gate is applied by the
/// engine, which holds the clock).
pub fn split(cmd: &UserCmd, out: &mut Vec<UserCmd>) {
    if cmd.msec > 50 {
        let half = UserCmd { msec: cmd.msec / 2, ..*cmd };
        split(&half, out);
        split(&UserCmd { impulse: 0, ..half }, out);
    } else {
        out.push(*cmd);
    }
}

/// A client's command clock (`sv_client_t::cmdtime`, `connecttime`, `ignorecmdtime` and its warnings), on host
/// time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CmdClock {
    pub connecttime: f64,
    pub cmdtime: f64,
    pub ignorecmdtime: f64,
    pub warned: bool,
    pub warns: u32,
}

impl CmdClock {
    /// `SV_RunCmd`'s gate: `true` when the command may run. A refused command still counts towards `cmdtime`.
    /// The first refusal is reported (a warning, and towards `sv_speedhack_kick`) only for a network client: C skips
    /// a fake client's report (`sv_pmove.c:893`), so `report` is false for one.
    pub fn admit(&mut self, msec: u8, realtime: f64, report: bool) -> bool {
        if self.ignorecmdtime > realtime {
            if report && !self.warned {
                self.warned = true;
                self.warns += 1;
            }
            self.cmdtime += f64::from(msec) / 1000.0;
            return false;
        }
        self.ignorecmdtime = 0.0;
        self.warned = false;
        true
    }

    /// One client's part of `SV_CheckCmdTimes` (`sv_main.c:270-291`), for a spawned client, once a second.
    pub fn check(&mut self, realtime: f64, window: f32) {
        // An unset clock starts here. A fake client's always is: `SV_FakeConnect` zeroes the slot and never sets
        // `connecttime`, so its first check compares all the command time it ran since joining with nothing, and
        // refuses it for a window if that is more than one (S4 task 6a, `bot.rs`).
        if self.connecttime == 0.0 {
            self.connecttime = realtime;
        }
        let diff = (self.connecttime + self.cmdtime - realtime) as f32;
        if diff > window {
            self.ignorecmdtime = f64::from(window) + realtime;
            self.cmdtime = realtime - self.connecttime;
        } else if diff < -window {
            self.cmdtime = realtime - self.connecttime;
        }
    }
}

/// `usercmd_t` from its i386 bytes (52 bytes, `csrs_delta::layout`), as `csrs-msg` decodes it. The four
/// `reserved` ints are the game SDK's `impact_index` and `impact_position`.
pub fn usercmd_from_bytes(b: &[u8]) -> Option<UserCmd> {
    if b.len() < 52 {
        return None;
    }
    let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    Some(UserCmd {
        lerp_msec: i16::from_le_bytes([b[0], b[1]]),
        msec: b[2],
        viewangles: [f(4), f(8), f(12)],
        forwardmove: f(16),
        sidemove: f(20),
        upmove: f(24),
        lightlevel: b[28],
        buttons: u16::from_le_bytes([b[30], b[31]]),
        impulse: b[32],
        weaponselect: b[33],
        impact_index: i32::from_le_bytes([b[36], b[37], b[38], b[39]]),
        impact_position: [f(40), f(44), f(48)],
    })
}

/// The inverse of [`usercmd_from_bytes`], padding zeroed.
pub fn usercmd_to_bytes(c: &UserCmd) -> [u8; 52] {
    let mut b = [0u8; 52];
    b[0..2].copy_from_slice(&c.lerp_msec.to_le_bytes());
    b[2] = c.msec;
    for (k, v) in c.viewangles.iter().enumerate() {
        b[4 + 4 * k..8 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    b[16..20].copy_from_slice(&c.forwardmove.to_le_bytes());
    b[20..24].copy_from_slice(&c.sidemove.to_le_bytes());
    b[24..28].copy_from_slice(&c.upmove.to_le_bytes());
    b[28] = c.lightlevel;
    b[30..32].copy_from_slice(&c.buttons.to_le_bytes());
    b[32] = c.impulse;
    b[33] = c.weaponselect;
    b[36..40].copy_from_slice(&c.impact_index.to_le_bytes());
    for (k, v) in c.impact_position.iter().enumerate() {
        b[40 + 4 * k..44 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(msec: u8, tag: f32) -> UserCmd {
        UserCmd { msec, forwardmove: tag, viewangles: [tag, 0.0, 0.0], impulse: 1, buttons: 1, ..UserCmd::default() }
    }

    fn cx(net_drop: i32) -> MoveContext {
        MoveContext { net_drop, incoming_sequence: 100, spawned: true, paused: false, frozen: false, fixangle: false }
    }

    #[test]
    fn new_commands_run_oldest_first_with_sequence_seeds() {
        let mv = ClientMove { packet_loss: 0, numbackup: 2, numcmds: 2, cmds: vec![cmd(10, 1.0), cmd(10, 2.0), cmd(10, 3.0), cmd(10, 4.0)], checksum_ok: true };
        // net_drop 1 with 2 new commands: 1 - (2 - 1) = 0, nothing lost.
        let p = plan_move(&mv, &cx(1), 10);
        let tags: Vec<(f32, i32)> = p.runs.iter().map(|(c, s)| (c.unwrap().forwardmove, *s)).collect();
        assert_eq!(tags, vec![(3.0, 99), (4.0, 100)]);
        assert_eq!(p.v_angle, Some([4.0, 0.0, 0.0]));
        assert_eq!(p.lastcmd.unwrap().forwardmove, 4.0);
        assert!((p.runcmd_time - 0.020).abs() < 1e-15);
    }

    #[test]
    fn losses_replay_the_last_command_then_backups() {
        let mv = ClientMove { packet_loss: 3, numbackup: 2, numcmds: 1, cmds: vec![cmd(10, 1.0), cmd(10, 2.0), cmd(10, 3.0)], checksum_ok: true };
        // Four packets lost, two backups: the last command twice (seed 0), then backups oldest first, then new.
        let p = plan_move(&mv, &cx(4), 30);
        let runs: Vec<(Option<f32>, i32)> = p.runs.iter().map(|(c, s)| (c.map(|c| c.forwardmove), *s)).collect();
        assert_eq!(runs, vec![(None, 0), (None, 0), (Some(1.0), 98), (Some(2.0), 99), (Some(3.0), 100)]);
        // The repeats count once in the time base (C assigns in that loop): 0.030 + 3 x 0.010.
        assert!((p.runcmd_time - 0.060).abs() < 1e-15);
    }

    #[test]
    fn a_frozen_player_has_new_commands_zeroed_and_no_losses_replayed() {
        let mv = ClientMove { packet_loss: 0, numbackup: 1, numcmds: 2, cmds: vec![cmd(10, 1.0), cmd(10, 2.0), cmd(10, 3.0)], checksum_ok: true };
        let mut c = cx(5);
        c.frozen = true;
        let p = plan_move(&mv, &c, 10);
        assert_eq!(p.runs.len(), 2);
        for (k, _) in &p.runs {
            let k = k.unwrap();
            assert_eq!((k.msec, k.forwardmove, k.buttons, k.impulse), (0, 0.0, 0, 0));
        }
        // The loop ends on the oldest new command.
        assert_eq!(p.v_angle, Some([2.0, 0.0, 0.0]));
    }

    #[test]
    fn too_many_commands_drop_and_unspawned_or_bad_checksum_ignore() {
        let mv = ClientMove { packet_loss: 0, numbackup: 60, numcmds: 3, cmds: vec![UserCmd::default(); 63], checksum_ok: true };
        assert!(plan_move(&mv, &cx(0), 0).drop_client);
        let mv = ClientMove { packet_loss: 0, numbackup: 0, numcmds: 1, cmds: vec![cmd(5, 1.0)], checksum_ok: false };
        assert!(plan_move(&mv, &cx(0), 0).ignored);
        let mut c = cx(0);
        c.spawned = false;
        let mv = ClientMove { checksum_ok: true, ..mv };
        assert!(plan_move(&mv, &c, 0).ignored);
    }

    #[test]
    fn long_commands_split_recursively_losing_odd_milliseconds() {
        let mut out = Vec::new();
        split(&UserCmd { msec: 205, impulse: 7, ..UserCmd::default() }, &mut out);
        // 205 -> 102 + 102 -> four times 51 -> eight times 25: 5 ms lost; only the first piece keeps the impulse.
        assert_eq!(out.iter().map(|c| c.msec).collect::<Vec<_>>(), vec![25; 8]);
        assert_eq!(out.iter().map(|c| c.impulse).collect::<Vec<_>>(), vec![7, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn the_clock_window_holds_back_a_fast_client() {
        let mut k = CmdClock { connecttime: 10.0, cmdtime: 2.0, ..CmdClock::default() };
        // At host time 11.0 the client claims 2 s of commands in 1 s: ahead by 1 s > 0.5.
        k.check(11.0, CLOCK_WINDOW);
        assert_eq!(k.ignorecmdtime, 11.5);
        assert_eq!(k.cmdtime, 1.0);
        assert!(!k.admit(10, 11.2, true));
        assert!((k.cmdtime - 1.01).abs() < 1e-12);
        assert!(k.admit(10, 11.6, true));
        assert_eq!(k.warns, 1);
    }

    #[test]
    fn usercmd_bytes_round_trip() {
        let c = UserCmd { lerp_msec: -3, msec: 9, viewangles: [1.5, -2.0, 3.25], forwardmove: 250.0, sidemove: -1.0, upmove: 2.0, lightlevel: 7, buttons: 0x8001, impulse: 201, weaponselect: 4, impact_index: -1, impact_position: [0.5, 0.25, 8.0] };
        assert_eq!(usercmd_from_bytes(&usercmd_to_bytes(&c)), Some(c));
    }
}
