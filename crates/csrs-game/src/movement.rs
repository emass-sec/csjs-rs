// SPDX-License-Identifier: GPL-3.0-or-later
//! One player command's movement state, as native values (`docs/game-interface.md`, section 5, last row).
//!
//! The engine builds a [`PlayerMoveState`] from the player's record and client state (`SV_SetupPMove`,
//! `sv_pmove.c:515-576`), lends the game the movement world ([`MoveWorld`]), and copies the result back
//! (`SV_FinishPMove`, `:578-640`). The game runs its movement code on it: a native game through
//! `csrs-pmove-world`, which converts this to and from `playermove_t` and answers the movement code's queries
//! from the world lent here. No C type appears in this crate.

use csrs_world::studio::{Bones, Studio};
use csrs_world::{Map, PhysEnt, PlayerHulls, Trace};

use crate::id::EntityId;
use crate::rng::XashRng;
use crate::types::Vec3;

/// `usercmd_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UserCmd {
    pub lerp_msec: i16,
    pub msec: u8,
    pub viewangles: Vec3,
    pub forwardmove: f32,
    pub sidemove: f32,
    pub upmove: f32,
    pub lightlevel: u8,
    pub buttons: u16,
    pub impulse: u8,
    pub weaponselect: u8,
    pub impact_index: i32,
    pub impact_position: Vec3,
}

/// What `pfnRunPlayerMove` takes besides the client (S4 task 9): the parts of a `usercmd_t` a bot sets. The rest
/// (light level, lerp, weapon selection, impact) stay zero, as C's designated initialiser leaves them
/// (`sv_game.c:3809-3818`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BotMove {
    pub viewangles: Vec3,
    pub forwardmove: f32,
    pub sidemove: f32,
    pub upmove: f32,
    pub buttons: u16,
    pub impulse: u8,
    pub msec: u8,
}

impl BotMove {
    /// The command the engine runs.
    pub fn usercmd(&self) -> UserCmd {
        UserCmd {
            viewangles: self.viewangles,
            forwardmove: self.forwardmove,
            sidemove: self.sidemove,
            upmove: self.upmove,
            buttons: self.buttons,
            impulse: self.impulse,
            msec: self.msec,
            ..UserCmd::default()
        }
    }
}

/// `movevars_t`'s movement fields (the engine fills them from its settings, `SV_UpdateMovevars`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveVars {
    pub gravity: f32,
    pub stopspeed: f32,
    pub maxspeed: f32,
    pub spectatormaxspeed: f32,
    pub accelerate: f32,
    pub airaccelerate: f32,
    pub wateraccelerate: f32,
    pub friction: f32,
    pub edgefriction: f32,
    pub waterfriction: f32,
    pub entgravity: f32,
    pub bounce: f32,
    pub stepsize: f32,
    pub maxvelocity: f32,
    pub zmax: f32,
    pub wave_height: f32,
    pub footsteps: bool,
    pub rollangle: f32,
    pub rollspeed: f32,
}

/// One entity of the movement code's lists (`physent_t`, `SV_CopyEdictToPhysEnt`, `sv_pmove.c:42-128`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MoveEnt {
    /// The entity (`pe->info` is its index).
    pub entity: Option<EntityId>,
    /// `pe->info`.
    pub info: i32,
    /// `pe->player`: the client number + 1 for players, else 0.
    pub player: i32,
    /// What collision reads.
    pub collision: PhysEnt,
    pub movetype: i32,
    pub takedamage: i32,
    pub team: i32,
    pub classnumber: i32,
    pub iuser: [i32; 4],
    pub fuser: [f32; 4],
    pub vuser: [Vec3; 4],
}

/// One contact the movement reported (`pmove->touchindex`): the trace, the physent index, the velocity then.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveTouch {
    pub trace: Trace,
    /// Index in [`PlayerMoveState::physents`].
    pub ent: i32,
    pub deltavelocity: Vec3,
}

/// The fields `SV_SetupPMove` writes into `playermove_t` and `SV_FinishPMove` reads back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerMoveState {
    pub player_index: i32,
    pub server: bool,
    pub multiplayer: bool,
    /// Milliseconds (`cl->timebase * 1000`).
    pub time: f32,
    pub frametime: f32,
    pub origin: Vec3,
    pub angles: Vec3,
    pub oldangles: Vec3,
    pub velocity: Vec3,
    pub movedir: Vec3,
    pub basevelocity: Vec3,
    pub view_ofs: Vec3,
    pub duck_time: f32,
    pub in_duck: i32,
    pub time_step_sound: i32,
    pub step_left: i32,
    pub fall_velocity: f32,
    pub punchangle: Vec3,
    pub swim_time: f32,
    pub effects: i32,
    pub flags: i32,
    pub usehull: i32,
    pub gravity: f32,
    pub friction: f32,
    pub oldbuttons: i32,
    pub waterjumptime: f32,
    pub dead: bool,
    pub deadflag: i32,
    pub spectator: i32,
    pub movetype: i32,
    pub onground: i32,
    pub waterlevel: i32,
    pub watertype: i32,
    pub maxspeed: f32,
    pub clientmaxspeed: f32,
    pub iuser: [i32; 4],
    pub fuser: [f32; 4],
    pub vuser: [Vec3; 4],
    pub cmd: UserCmd,
    pub runfuncs: bool,
    /// The client's physics info string (`\key\value...`).
    pub physinfo: String,
    pub physents: Vec<MoveEnt>,
    pub moveents: Vec<MoveEnt>,
    pub visents: Vec<MoveEnt>,
    /// Out: the contacts, in the order the movement code reported them.
    pub touches: Vec<MoveTouch>,
    pub hulls: PlayerHulls,
    pub movevars: MoveVars,
}

/// A sound the movement code started (`PM_PlaySound`), queued by the engine like any other sound.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveSound {
    pub channel: i32,
    pub sample: String,
    pub volume: f32,
    pub attenuation: f32,
    pub flags: i32,
    pub pitch: i32,
}

/// The engine's part of the movement world, lent to `player_move` for one command: the collision data, the
/// generator (`RandomLong`), the clock the stuck check reads, and where sounds go.
pub struct MoveWorld<'a> {
    pub map: &'a Map,
    pub studio: &'a Studio,
    pub bones: &'a dyn Bones,
    pub features: csrs_world::consts::Features,
    pub rng: &'a mut XashRng,
    /// `Sys_FloatTime`: the engine's real time; a deterministic server passes simulation time.
    pub real_time: f64,
    pub sounds: &'a mut Vec<MoveSound>,
    /// `sound/materials.txt` for `PM_Init` (the resource provider's copy), if the host has it.
    pub materials: Option<&'a [u8]>,
}

impl core::fmt::Debug for MoveWorld<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MoveWorld").field("real_time", &self.real_time).finish_non_exhaustive()
    }
}
