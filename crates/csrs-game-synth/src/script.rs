// SPDX-License-Identifier: GPL-3.0-or-later
//! The scripted walk: one user command per frame, a pure function of the frame number and the spawn yaw, so every
//! target replays the same input. Ten-millisecond commands (the frame length), a slow turn, and phases that walk,
//! strafe, jump, crouch, back up and stand.

use csrs_game::UserCmd;

/// `IN_JUMP`, `IN_DUCK`, `IN_FORWARD`, `IN_BACK`, `IN_MOVELEFT`, `IN_MOVERIGHT` (`common/in_buttons.h`).
pub const IN_JUMP: u16 = 1 << 1;
pub const IN_DUCK: u16 = 1 << 2;
pub const IN_FORWARD: u16 = 1 << 3;
pub const IN_BACK: u16 = 1 << 4;
pub const IN_MOVELEFT: u16 = 1 << 9;
pub const IN_MOVERIGHT: u16 = 1 << 10;

/// The command for frame `tick`.
pub fn command(tick: u32, base_yaw: f32) -> UserCmd {
    let phase = tick % 600;
    let yaw = base_yaw + (tick as f32) * 0.25;
    let mut c = UserCmd { msec: 10, viewangles: [0.0, yaw, 0.0], lightlevel: 128, ..UserCmd::default() };
    match phase {
        0..=149 => {
            c.forwardmove = 250.0;
            c.buttons = IN_FORWARD;
        }
        150..=249 => {
            c.forwardmove = 250.0;
            c.sidemove = 200.0;
            c.buttons = IN_FORWARD | IN_MOVERIGHT;
            if phase % 50 == 10 {
                c.buttons |= IN_JUMP;
            }
        }
        250..=349 => {
            c.forwardmove = 250.0;
            c.buttons = IN_FORWARD | IN_DUCK;
        }
        350..=449 => {
            c.forwardmove = -250.0;
            c.sidemove = -200.0;
            c.buttons = IN_BACK | IN_MOVELEFT;
            c.viewangles[0] = -10.0;
        }
        450..=499 => {
            c.buttons = if phase % 25 < 3 { IN_JUMP } else { 0 };
        }
        _ => {
            // A 60 ms command now and then: the engine splits it in two halves (`SV_RunCmd`).
            if phase % 20 == 0 {
                c.msec = 60;
            }
            c.forwardmove = 250.0;
            c.buttons = IN_FORWARD;
        }
    }
    c
}
