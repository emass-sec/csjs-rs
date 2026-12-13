// SPDX-License-Identifier: GPL-3.0-or-later
//! The native movement state ([`csrs_game::PlayerMoveState`]) to and from ReGameDLL's `playermove_t`, and
//! [`PlayerMover`], which runs `csrs_pmove` on it against the world the engine lends (`MoveWorld`).
//!
//! The split follows the C engine: [`write_state`] writes exactly what `SV_SetupPMove` writes
//! (`sv_pmove.c:515-576`), and [`read_state`] reads what `SV_FinishPMove` reads (`:578-640`) plus the contacts.
//! Every other field of `playermove_t` (`oldwaterlevel`, the texture name and type, `forward`/`right`/`up`,
//! `flNextPrimaryAttack`) keeps what the last command left, because the C engine's single `svgame.pmove` struct
//! keeps it too: [`PlayerMover`] owns one struct for the game's lifetime, as the engine owns one.

use core::ffi::CStr;

use csrs_game::{MoveSound, MoveTouch, MoveWorld, PlayerMoveState};
use csrs_pmove::abi::{MoveVars as CMoveVars, PhysEnt as CPhysEnt, PlayerMove, PmTrace, UserCmd as CUserCmd, MAX_MOVEENTS, MAX_PHYSENTS, MAX_PHYSINFO_STRING};
use csrs_pmove::{GameInputs, PmState};
use csrs_world::{Error, Trace, TracePlane};

use crate::{new_player_move, zero_movevars, zero_physent, Adapter, ModelToken, MoveEnv, MoveHost};

fn c_physent(e: &csrs_game::MoveEnt) -> CPhysEnt {
    let mut pe = zero_physent();
    let c = &e.collision;
    if e.player != 0 {
        for (d, s) in pe.name.iter_mut().zip(b"player") {
            *d = *s as _;
        }
    }
    pe.player = e.player;
    pe.origin = c.origin;
    pe.model = c.model.map_or(core::ptr::null_mut(), |m| ModelToken::of_model(m).to_ptr());
    pe.studiomodel = c.studio.map_or(core::ptr::null_mut(), |s| ModelToken::Studio(s.id).to_ptr());
    pe.mins = c.mins;
    pe.maxs = c.maxs;
    pe.info = e.info;
    pe.angles = c.angles;
    pe.solid = c.solid;
    pe.skin = c.skin;
    pe.rendermode = c.rendermode;
    pe.frame = c.frame;
    pe.sequence = c.sequence;
    pe.controller = c.controller;
    pe.blending = c.blending;
    pe.movetype = e.movetype;
    pe.takedamage = e.takedamage;
    pe.team = e.team;
    pe.classnumber = e.classnumber;
    pe.iuser = e.iuser;
    pe.fuser = e.fuser;
    pe.vuser = e.vuser;
    pe
}

/// `usercmd_t` from the native command (also the game library's `CmdStart` argument).
pub fn c_usercmd(c: &csrs_game::UserCmd) -> CUserCmd {
    CUserCmd {
        lerp_msec: c.lerp_msec,
        msec: c.msec,
        viewangles: c.viewangles,
        forwardmove: c.forwardmove,
        sidemove: c.sidemove,
        upmove: c.upmove,
        lightlevel: c.lightlevel,
        buttons: c.buttons,
        impulse: c.impulse,
        weaponselect: c.weaponselect,
        impact_index: c.impact_index,
        impact_position: c.impact_position,
    }
}

/// `svgame.movevars` as the movement code reads it (the fields `csrs-game` carries; the sky fields are zero).
pub fn c_movevars(m: &csrs_game::MoveVars) -> CMoveVars {
    let mut v = zero_movevars();
    v.gravity = m.gravity;
    v.stopspeed = m.stopspeed;
    v.maxspeed = m.maxspeed;
    v.spectatormaxspeed = m.spectatormaxspeed;
    v.accelerate = m.accelerate;
    v.airaccelerate = m.airaccelerate;
    v.wateraccelerate = m.wateraccelerate;
    v.friction = m.friction;
    v.edgefriction = m.edgefriction;
    v.waterfriction = m.waterfriction;
    v.entgravity = m.entgravity;
    v.bounce = m.bounce;
    v.stepsize = m.stepsize;
    v.maxvelocity = m.maxvelocity;
    v.zmax = m.zmax;
    v.wave_height = m.wave_height;
    v.footsteps = i32::from(m.footsteps);
    v.rollangle = m.rollangle;
    v.rollspeed = m.rollspeed;
    v
}

/// Writes what `SV_SetupPMove` writes. A list longer than the C array is refused (the engine caps its lists at
/// the same sizes, so this means a caller bug, not a big map).
pub fn write_state(pm: &mut PlayerMove, st: &PlayerMoveState) -> Result<(), Error> {
    if st.physents.len() > MAX_PHYSENTS || st.visents.len() > MAX_PHYSENTS || st.moveents.len() > MAX_MOVEENTS {
        return Err(Error::Malformed("movement entity list longer than the C array"));
    }
    pm.player_index = st.player_index;
    pm.server = i32::from(st.server);
    pm.multiplayer = i32::from(st.multiplayer);
    pm.time = st.time;
    pm.frametime = st.frametime;
    pm.origin = st.origin;
    pm.angles = st.angles;
    pm.oldangles = st.oldangles;
    pm.velocity = st.velocity;
    pm.basevelocity = st.basevelocity;
    pm.view_ofs = st.view_ofs;
    pm.movedir = st.movedir;
    pm.flDuckTime = st.duck_time;
    pm.bInDuck = st.in_duck;
    pm.usehull = st.usehull;
    pm.flTimeStepSound = st.time_step_sound;
    pm.iStepLeft = st.step_left;
    pm.flFallVelocity = st.fall_velocity;
    pm.flSwimTime = st.swim_time;
    pm.punchangle = st.punchangle;
    pm.effects = st.effects;
    pm.flags = st.flags;
    pm.gravity = st.gravity;
    pm.friction = st.friction;
    pm.oldbuttons = st.oldbuttons;
    pm.waterjumptime = st.waterjumptime;
    pm.dead = i32::from(st.dead);
    pm.deadflag = st.deadflag;
    pm.spectator = st.spectator;
    pm.movetype = st.movetype;
    pm.onground = st.onground;
    pm.waterlevel = st.waterlevel;
    pm.watertype = st.watertype;
    pm.maxspeed = st.maxspeed;
    pm.clientmaxspeed = st.clientmaxspeed;
    [pm.iuser1, pm.iuser2, pm.iuser3, pm.iuser4] = st.iuser;
    [pm.fuser1, pm.fuser2, pm.fuser3, pm.fuser4] = st.fuser;
    [pm.vuser1, pm.vuser2, pm.vuser3, pm.vuser4] = st.vuser;
    pm.cmd = c_usercmd(&st.cmd);
    pm.runfuncs = i32::from(st.runfuncs);
    pm.physinfo = [0; MAX_PHYSINFO_STRING];
    for (d, s) in pm.physinfo.iter_mut().zip(st.physinfo.bytes().take(MAX_PHYSINFO_STRING - 1)) {
        *d = s as _;
    }
    for (d, s) in pm.physents.iter_mut().zip(&st.physents) {
        *d = c_physent(s);
    }
    for (d, s) in pm.visents.iter_mut().zip(&st.visents) {
        *d = c_physent(s);
    }
    for (d, s) in pm.moveents.iter_mut().zip(&st.moveents) {
        *d = c_physent(s);
    }
    pm.numphysent = st.physents.len() as i32;
    pm.numvisent = st.visents.len() as i32;
    pm.nummoveent = st.moveents.len() as i32;
    pm.numtouch = 0;
    pm.player_mins = st.hulls.mins;
    pm.player_maxs = st.hulls.maxs;
    Ok(())
}

fn trace_of(t: &PmTrace) -> Trace {
    Trace {
        allsolid: t.allsolid != 0,
        startsolid: t.startsolid != 0,
        inopen: t.inopen != 0,
        inwater: t.inwater != 0,
        fraction: t.fraction,
        endpos: t.endpos,
        plane: TracePlane { normal: t.plane.normal, dist: t.plane.dist },
        ent: u32::try_from(t.ent).ok(),
        hitgroup: t.hitgroup,
        ..Trace::default()
    }
}

/// Reads what `SV_FinishPMove` reads, and the contacts (`touchindex`) for `SV_RunCmd`'s impacts.
pub fn read_state(pm: &PlayerMove, st: &mut PlayerMoveState) -> Result<(), Error> {
    st.waterjumptime = pm.waterjumptime;
    st.origin = pm.origin;
    st.angles = pm.angles;
    st.view_ofs = pm.view_ofs;
    st.velocity = pm.velocity;
    st.basevelocity = pm.basevelocity;
    st.punchangle = pm.punchangle;
    st.movedir = pm.movedir;
    st.time_step_sound = pm.flTimeStepSound;
    st.fall_velocity = pm.flFallVelocity;
    st.waterlevel = pm.waterlevel;
    st.watertype = pm.watertype;
    st.clientmaxspeed = pm.clientmaxspeed;
    st.duck_time = pm.flDuckTime;
    st.swim_time = pm.flSwimTime;
    st.step_left = pm.iStepLeft;
    st.movetype = pm.movetype;
    st.friction = pm.friction;
    st.deadflag = pm.deadflag;
    st.effects = pm.effects;
    st.in_duck = pm.bInDuck;
    st.flags = pm.flags;
    st.iuser = [pm.iuser1, pm.iuser2, pm.iuser3, pm.iuser4];
    st.fuser = [pm.fuser1, pm.fuser2, pm.fuser3, pm.fuser4];
    st.vuser = [pm.vuser1, pm.vuser2, pm.vuser3, pm.vuser4];
    st.onground = pm.onground;
    st.usehull = pm.usehull;
    let n = usize::try_from(pm.numtouch).ok().filter(|&n| n <= pm.touchindex.len()).ok_or(Error::Malformed("touch count out of range"))?;
    st.touches = pm.touchindex[..n].iter().map(|t| MoveTouch { trace: trace_of(t), ent: t.ent, deltavelocity: t.deltavelocity }).collect();
    Ok(())
}

/// The engine's side of the movement callbacks, from the lent `MoveWorld`: its generator, its clock, its sound
/// queue, and `sound/materials.txt` from its resources.
struct WorldHost<'w> {
    rng: &'w mut csrs_game::XashRng,
    real_time: f64,
    sounds: &'w mut Vec<MoveSound>,
    materials: Option<&'w [u8]>,
}

impl MoveHost for WorldHost<'_> {
    fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
        self.rng.random_long(lo, hi)
    }
    fn sys_float_time(&mut self) -> f64 {
        self.real_time
    }
    fn play_sound(&mut self, channel: i32, sample: &CStr, volume: f32, attenuation: f32, flags: i32, pitch: i32) {
        self.sounds.push(MoveSound { channel, sample: sample.to_string_lossy().into_owned(), volume, attenuation, flags, pitch });
    }
    fn load_file(&mut self, path: &CStr) -> Option<Vec<u8>> {
        let p = path.to_bytes();
        (p.eq_ignore_ascii_case(b"sound/materials.txt")).then(|| self.materials.map(<[u8]>::to_vec)).flatten()
    }
}

/// One command's movement world as a [`csrs_pmove::World`], for movement code that is not `csrs_pmove`: the C game
/// library's own `PM_Move`, reached through `csrs-gamedll`'s `playermove_t` trampolines (S4 task 6c). The struct
/// `pm` gives must hold the command's state already ([`write_state`]); its entity lists are read once, here, and the
/// borrow ends there: it is got through a closure, not held as an argument for the call, because the movement code
/// writes the struct while `f` runs. `f` runs the movement code; the first query the world could not answer comes
/// back as the error afterwards (the result is then not meaningful), as does an entity list that could not be read
/// (and `f` is not run).
pub fn with_world<'p, R>(
    pm: impl FnOnce() -> &'p PlayerMove,
    st: &PlayerMoveState,
    world: MoveWorld<'_>,
    f: impl FnOnce(&mut dyn csrs_pmove::World) -> R,
) -> Result<R, Error> {
    let MoveWorld { map, studio, bones, features, rng, real_time, sounds, materials } = world;
    let env = MoveEnv { map, hulls: &st.hulls, studio: Some(studio), bones, features };
    let mut host = WorldHost { rng, real_time, sounds, materials };
    let mut a = Adapter::new(env, &mut host, pm());
    if let Some(e) = a.error() {
        return Err(e.clone());
    }
    let r = f(&mut a);
    a.error().map_or(Ok(r), |e| Err(e.clone()))
}

/// A native game's movement: one `playermove_t` and one `PmState` for the game's lifetime (as the C engine has
/// one `svgame.pmove` and the game library one set of statics), `PM_Init` on first use.
pub struct PlayerMover {
    pm: Box<PlayerMove>,
    state: Box<PmState>,
    pub inputs: GameInputs,
}

impl core::fmt::Debug for PlayerMover {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PlayerMover").field("initialized", &self.state.initialized).finish_non_exhaustive()
    }
}

impl Default for PlayerMover {
    fn default() -> Self {
        PlayerMover { pm: new_player_move(), state: Box::default(), inputs: GameInputs::default() }
    }
}

impl PlayerMover {
    /// One command's movement: `st` in (as `SV_SetupPMove` filled it), `st` out (as `SV_FinishPMove` reads it).
    /// A query the world could not answer is an error, and `st` is then left as it came in.
    pub fn run(&mut self, st: &mut PlayerMoveState, world: MoveWorld<'_>) -> Result<(), Error> {
        let MoveWorld { map, studio, bones, features, rng, real_time, sounds, materials } = world;
        write_state(&mut self.pm, st)?;
        let mv = c_movevars(&st.movevars);
        let env = MoveEnv { map, hulls: &st.hulls, studio: Some(studio), bones, features };
        let mut host = WorldHost { rng, real_time, sounds, materials };
        if !self.state.initialized {
            let mut a = Adapter::new(env, &mut host, &self.pm);
            csrs_pmove::pm_init(&mut self.pm, &mut a, &mut self.state);
            if let Some(e) = a.error() {
                return Err(e.clone());
            }
        }
        let mut a = Adapter::new(env, &mut host, &self.pm);
        csrs_pmove::pm_move(&mut self.pm, &mv, i32::from(st.server), &mut a, &mut self.state, &self.inputs);
        if let Some(e) = a.error() {
            return Err(e.clone());
        }
        read_state(&self.pm, st)
    }
}
