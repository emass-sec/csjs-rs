// SPDX-License-Identifier: GPL-3.0-or-later
//! The player movement code: a translation of ReGameDLL_CS `regamedll/pm_shared/pm_shared.cpp`
//! (copy in the CSJS fork, `game/cs16-client/3rdparty/ReGameDLL_CS`), which derives from the
//! Half-Life SDK's `pm_shared.c` (Valve SDK terms: `NOTICE`). The configuration is the reference
//! server's: `REGAMEDLL_FIXES`, `REGAMEDLL_ADD`, `REGAMEDLL_API` on; `CLIENT_DLL` off; `real_t` is
//! `float`. Function names follow the C (`PM_Friction` is `friction`), and each function keeps the
//! C statement order, because the order of world queries and every floating-point operation is
//! checked bit for bit against the SSE2 reference (`docs/float-determinism.md`).
//!
//! Precision: see `vecmath.rs`. Where the C promotes to `double` (a `double` literal or variable in
//! the expression), the code below converts to `f64` explicitly and rounds once on assignment;
//! everything else is `f32`. `float x = 0.35;` is written `0.35f64 as f32` (the C rounds the
//! `double` literal, not the decimal).
//!
//! Deliberate differences from the C, none reachable with sane input:
//! - `PM_FlyMove_New` (only with `mp_flymove_method` set) computes `endVelocity` from an
//!   uninitialised variable; those values never reach the movement state and are not computed here.
//! - `PM_AddToTouched` writes past the 600-entry touch list when it is full; here the entry is dropped.
//! - Out-of-range indices (player index, hit entity, entity counts) panic instead of reading wild memory.
//! - `mp_stamina_restore_rate > 0` needs `powf`, which is deferred (D16): it panics.

use core::ffi::{c_int, CStr};

use crate::abi::{MoveVars, PlayerMove, PmTrace, Trace, Vec3, MAX_PHYSENTS};
use crate::consts::*;
use crate::game::GameInputs;
use crate::state::{create_stuck_table, PmState};
use crate::vecmath::{add, angle_vectors, cross, dot, equal, is_nan, length, ma, max, min, normalize, scale, sub, ORIGIN};
use crate::world::{EntList, EntRef, World};

const PITCH: usize = 0;
const YAW: usize = 1;
const ROLL: usize = 2;

/// `PM_Init`: builds the stuck table and loads the texture types (once per library instance).
pub fn pm_init<W: World>(pm: &mut PlayerMove, w: &mut W, st: &mut PmState) {
    st.stuck_table = create_stuck_table();
    init_texture_types(pm, w, st);
    st.initialized = true;
}

/// `PM_Move`: one player command. `mv` is `*pm.movevars`.
pub fn pm_move<W: World>(pm: &mut PlayerMove, mv: &MoveVars, server: c_int, w: &mut W, st: &mut PmState, game: &GameInputs) {
    let mut c = Ctx { pm, mv: *mv, w, st, game };
    c.player_move(server != 0);
    if c.pm.onground != -1 {
        c.pm.flags |= FL_ONGROUND;
    } else {
        c.pm.flags &= !FL_ONGROUND;
    }
    if c.pm.multiplayer == 0 && c.pm.movetype == MOVETYPE_WALK {
        c.pm.friction = 1.0;
    }
}

/// `PM_FindTextureType`.
pub fn find_texture_type(st: &PmState, name: &[u8]) -> u8 {
    st.textures.find(name)
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `Q_strlcpy(dst, src, size)`: `strncpy(dst, src, size - 1)` (zero-padded), then a NUL at `size - 1`.
fn strlcpy(dst: &mut [u8], src: &[u8], size: usize) {
    let mut ended = false;
    for (i, d) in dst.iter_mut().enumerate().take(size - 1) {
        let c = if ended { 0 } else { src.get(i).copied().unwrap_or(0) };
        ended |= c == 0;
        *d = c;
    }
    dst[size - 1] = 0;
}

/// `PM_InitTextureTypes`.
fn init_texture_types<W: World>(pm: &mut PlayerMove, w: &mut W, st: &mut PmState) {
    let t = &mut st.textures;
    if t.loaded {
        return;
    }
    t.names = [[0; MAX_TEXTURENAME_LENGHT]; MAX_TEXTURES];
    t.types = [0; MAX_TEXTURES];
    t.count = 0;
    let mut buffer = [0u8; 512];
    let mut file_size: c_int = 0;
    let mut file_pos: c_int = 0;
    let mem = w.load_file(pm, c"sound/materials.txt", 5, &mut file_size);
    if mem.is_null() {
        return;
    }
    while w.memfgets(pm, mem, file_size, &mut file_pos, &mut buffer[..511]) && t.count < MAX_TEXTURES {
        let mut i = 0;
        while buffer[i] != 0 && is_space(buffer[i]) {
            i += 1;
        }
        if buffer[i] == 0 {
            continue;
        }
        if buffer[i] == b'/' || !buffer[i].is_ascii_alphabetic() {
            continue;
        }
        t.types[t.count] = buffer[i].to_ascii_uppercase();
        i += 1;
        while buffer[i] != 0 && is_space(buffer[i]) {
            i += 1;
        }
        if buffer[i] == 0 {
            continue;
        }
        let mut j = i;
        while buffer[j] != 0 && !is_space(buffer[j]) {
            j += 1;
        }
        if buffer[j] == 0 {
            continue;
        }
        j = j.min(MAX_TEXTURENAME_LENGHT - 1 + i);
        buffer[j] = 0;
        strlcpy(&mut t.names[t.count], &buffer[i..], MAX_TEXTURENAME_LENGHT);
        t.count += 1;
    }
    w.free_file(pm, mem);
    t.sort();
    t.loaded = true;
}

/// `PM_MapTextureTypeStepType`.
fn map_texture_type_step_type(ch: u8) -> c_int {
    match ch {
        CHAR_TEX_METAL => STEP_METAL,
        CHAR_TEX_DIRT => STEP_DIRT,
        CHAR_TEX_VENT => STEP_VENT,
        CHAR_TEX_GRATE => STEP_GRATE,
        CHAR_TEX_TILE => STEP_TILE,
        CHAR_TEX_SLOSH => STEP_SLOSH,
        CHAR_TEX_SNOW => STEP_SNOW,
        _ => STEP_CONCRETE,
    }
}

/// `PM_SplineFraction`.
fn spline_fraction(value: f32, scale: f32) -> f32 {
    let value = scale * value;
    let value_squared = value * value;
    3.0 * value_squared - 2.0 * value_squared * value
}

/// `PM_ClipVelocity`, by value (the C allows `in == out`: each component is read before it is written).
fn clip_velocity(input: Vec3, normal: Vec3, overbounce: f32) -> (Vec3, c_int) {
    let angle = normal[2];
    let mut blocked = 0;
    if angle > 0.0 {
        blocked |= 0x01;
    }
    if angle == 0.0 {
        blocked |= 0x02;
    }
    let backoff = dot(input, normal) * overbounce;
    let mut out = [0.0f32; 3];
    for i in 0..3 {
        let change = input[i] - normal[i] * backoff;
        out[i] = change;
        if (out[i] as f64) > -STOP_EPSILON && (out[i] as f64) < STOP_EPSILON {
            out[i] = 0.0;
        }
    }
    (out, blocked)
}

// Sound names in the order of `irand` 0..=3 (and 4 for tiles).
const SND_CONCRETE: [&CStr; 4] = [c"player/pl_step1.wav", c"player/pl_step3.wav", c"player/pl_step2.wav", c"player/pl_step4.wav"];
const SND_METAL: [&CStr; 4] = [c"player/pl_metal1.wav", c"player/pl_metal3.wav", c"player/pl_metal2.wav", c"player/pl_metal4.wav"];
const SND_DIRT: [&CStr; 4] = [c"player/pl_dirt1.wav", c"player/pl_dirt3.wav", c"player/pl_dirt2.wav", c"player/pl_dirt4.wav"];
const SND_VENT: [&CStr; 4] = [c"player/pl_duct1.wav", c"player/pl_duct3.wav", c"player/pl_duct2.wav", c"player/pl_duct4.wav"];
const SND_GRATE: [&CStr; 4] = [c"player/pl_grate1.wav", c"player/pl_grate3.wav", c"player/pl_grate2.wav", c"player/pl_grate4.wav"];
const SND_TILE: [&CStr; 5] =
    [c"player/pl_tile1.wav", c"player/pl_tile3.wav", c"player/pl_tile2.wav", c"player/pl_tile4.wav", c"player/pl_tile5.wav"];
const SND_SLOSH: [&CStr; 4] = [c"player/pl_slosh1.wav", c"player/pl_slosh3.wav", c"player/pl_slosh2.wav", c"player/pl_slosh4.wav"];
const SND_WADE: [&CStr; 4] = [c"player/pl_wade1.wav", c"player/pl_wade2.wav", c"player/pl_wade3.wav", c"player/pl_wade4.wav"];
const SND_LADDER: [&CStr; 4] =
    [c"player/pl_ladder1.wav", c"player/pl_ladder3.wav", c"player/pl_ladder2.wav", c"player/pl_ladder4.wav"];
const SND_SNOW: [&CStr; 4] = [c"player/pl_snow1.wav", c"player/pl_snow3.wav", c"player/pl_snow2.wav", c"player/pl_snow4.wav"];

struct Ctx<'a, W: World> {
    pm: &'a mut PlayerMove,
    mv: MoveVars,
    w: &'a mut W,
    st: &'a mut PmState,
    game: &'a GameInputs,
}

impl<W: World> Ctx<'_, W> {
    // ---- world queries in the forms the C code uses ----

    fn trace(&mut self, start: Vec3, end: Vec3) -> PmTrace {
        self.w.player_trace(self.pm, start, end, PM_NORMAL, -1)
    }
    fn contents(&mut self, p: Vec3) -> c_int {
        self.w.point_contents(self.pm, p, None)
    }
    fn test_pos(&mut self, p: Vec3) -> c_int {
        self.w.test_player_position(self.pm, p, None)
    }
    fn random_long(&mut self, lo: c_int, hi: c_int) -> c_int {
        self.w.random_long(self.pm, lo, hi)
    }
    fn sound(&mut self, sample: &CStr, volume: f32) {
        self.w.play_sound(self.pm, CHAN_BODY, sample, volume, ATTN_NORM, 0, PITCH_NORM);
    }
    fn hull(&self) -> usize {
        self.pm.usehull as usize
    }
    fn buttons(&self) -> c_int {
        self.pm.cmd.buttons as c_int
    }

    /// `PM_PlayStepSound`.
    fn play_step_sound(&mut self, step: c_int, fvol: f32) {
        self.pm.iStepLeft = (self.pm.iStepLeft == 0) as c_int;
        if self.pm.runfuncs == 0 {
            return;
        }
        let mut irand = self.random_long(0, 1) + self.pm.iStepLeft * 2;
        if self.pm.multiplayer != 0 && self.mv.footsteps == 0 {
            return;
        }
        let set: &[&CStr] = match step {
            STEP_METAL => &SND_METAL,
            STEP_DIRT => &SND_DIRT,
            STEP_VENT => &SND_VENT,
            STEP_GRATE => &SND_GRATE,
            STEP_TILE => {
                if self.random_long(0, 4) == 0 {
                    irand = 4;
                }
                &SND_TILE
            }
            STEP_SLOSH => &SND_SLOSH,
            STEP_WADE => {
                if self.st.skip_step == 0 {
                    self.st.skip_step += 1;
                    return;
                }
                let old = self.st.skip_step;
                self.st.skip_step += 1;
                if old == 3 {
                    self.st.skip_step = 0;
                }
                &SND_WADE
            }
            STEP_LADDER => &SND_LADDER,
            STEP_SNOW => &SND_SNOW,
            _ => &SND_CONCRETE,
        };
        if let Some(s) = usize::try_from(irand).ok().and_then(|i| set.get(i)) {
            self.sound(s, fvol);
        }
    }

    /// `PM_CatagorizeTextureType`.
    fn catagorize_texture_type(&mut self) {
        let start = self.pm.origin;
        let mut end = self.pm.origin;
        end[2] -= 64.0;
        self.pm.sztexturename[0] = 0;
        self.pm.chtexturetype = CHAR_TEX_CONCRETE;
        let ground = self.pm.onground;
        let Some(name) = self.w.trace_texture(self.pm, ground, start, end) else { return };
        let mut p = 0;
        if name[0] == b'-' || name[0] == b'+' {
            p += 2;
        }
        if matches!(name[p], b'{' | b'!' | b'~' | b' ') {
            p += 1;
        }
        strlcpy(&mut self.pm.sztexturename, &name[p..], MAX_TEXTURENAME_LENGHT);
        self.pm.chtexturetype = self.st.textures.find(&self.pm.sztexturename);
    }

    /// `PM_UpdateStepSound`.
    fn update_step_sound(&mut self) {
        if self.pm.flTimeStepSound > 0 {
            return;
        }
        if self.pm.flags & FL_FROZEN != 0 {
            return;
        }
        let speed = length(self.pm.velocity);
        if speed as f64 <= 150.0 {
            self.pm.flTimeStepSound = 400;
            return;
        }
        let f_ladder = self.pm.movetype == MOVETYPE_FLY;
        let onground = self.pm.onground != -1;
        if !(f_ladder || onground) {
            return;
        }
        self.catagorize_texture_type();
        let mut knee = self.pm.origin;
        let mut feet = self.pm.origin;
        let h = self.hull();
        let height = self.pm.player_maxs[h][2] - self.pm.player_mins[h][2];
        knee[2] = (self.pm.origin[2] as f64 - 0.3 * height as f64) as f32;
        feet[2] = (self.pm.origin[2] as f64 - 0.5 * height as f64) as f32;
        let step;
        let mut fvol: f32;
        if f_ladder {
            step = STEP_LADDER;
            fvol = 0.35f64 as f32;
            self.pm.flTimeStepSound = 350;
        } else if self.contents(knee) == CONTENTS_WATER {
            step = STEP_WADE;
            fvol = 0.65f64 as f32;
            self.pm.flTimeStepSound = 600;
        } else if self.contents(feet) == CONTENTS_WATER {
            step = STEP_SLOSH;
            fvol = 0.5;
            self.pm.flTimeStepSound = 300;
        } else {
            step = map_texture_type_step_type(self.pm.chtexturetype);
            fvol = match self.pm.chtexturetype {
                CHAR_TEX_DIRT => 0.55f64 as f32,
                CHAR_TEX_VENT => 0.7f64 as f32,
                _ => 0.5,
            };
            self.pm.flTimeStepSound = 300;
        }
        if self.pm.flags & FL_DUCKING != 0 || f_ladder {
            self.pm.flTimeStepSound += 100;
            if self.pm.flags & FL_DUCKING != 0 && (self.pm.flDuckTime as f64) < 950.0 {
                fvol = (fvol as f64 * 0.35) as f32;
            }
        }
        self.play_step_sound(step, fvol);
    }

    /// `PM_AddToTouched`.
    fn add_to_touched(&mut self, mut tr: PmTrace, impactvelocity: Vec3) -> bool {
        let n = self.pm.numtouch;
        let mut i = 0;
        while i < n {
            if self.pm.touchindex[i as usize].ent == tr.ent {
                break;
            }
            i += 1;
        }
        if i != n {
            return false;
        }
        tr.deltavelocity = impactvelocity;
        if n as usize >= MAX_PHYSENTS {
            self.w.con_dprintf(self.pm, c"Too many entities were touched!\n", &[]);
            return true;
        }
        self.pm.touchindex[n as usize] = tr;
        self.pm.numtouch = n + 1;
        true
    }

    /// `PM_CheckVelocity`.
    fn check_velocity(&mut self) {
        for i in 0..3 {
            if is_nan(self.pm.velocity[i]) {
                self.w.con_printf(self.pm, c"PM  Got a NaN velocity %i\n", &[i as c_int]);
                self.pm.velocity[i] = 0.0;
            }
            if is_nan(self.pm.origin[i]) {
                self.w.con_printf(self.pm, c"PM  Got a NaN origin on %i\n", &[i as c_int]);
                self.pm.origin[i] = 0.0;
            }
            if self.pm.velocity[i] > self.mv.maxvelocity {
                self.w.con_dprintf(self.pm, c"PM  Got a velocity too high on %i\n", &[i as c_int]);
                self.pm.velocity[i] = self.mv.maxvelocity;
            } else if self.pm.velocity[i] < -self.mv.maxvelocity {
                self.w.con_dprintf(self.pm, c"PM  Got a velocity too low on %i\n", &[i as c_int]);
                self.pm.velocity[i] = -self.mv.maxvelocity;
            }
        }
    }

    /// `PM_AddCorrectGravity`.
    fn add_correct_gravity(&mut self) {
        if self.pm.waterjumptime != 0.0 {
            return;
        }
        let ent_gravity = if self.pm.gravity != 0.0 { self.pm.gravity } else { 1.0 };
        self.pm.velocity[2] -= ent_gravity * self.mv.gravity * 0.5 * self.pm.frametime;
        self.pm.velocity[2] += self.pm.basevelocity[2] * self.pm.frametime;
        self.pm.basevelocity[2] = 0.0;
        self.check_velocity();
    }

    /// `PM_FixupGravityVelocity`.
    fn fixup_gravity_velocity(&mut self) {
        if self.pm.waterjumptime != 0.0 {
            return;
        }
        let ent_gravity = if self.pm.gravity != 0.0 { self.pm.gravity } else { 1.0 };
        let e = (self.mv.gravity * self.pm.frametime * ent_gravity) as f64 * 0.5;
        self.pm.velocity[2] = (self.pm.velocity[2] as f64 - e) as f32;
        self.check_velocity();
    }

    /// `PM_FlyMove_New` (`mp_flymove_method` != 0).
    fn fly_move_new(&mut self) -> c_int {
        let numbumps = 4;
        let mut planes = [[0.0f32; 3]; MAX_CLIP_PLANES];
        let mut time_left = self.pm.frametime;
        let mut blocked = 0;
        planes[0] = self.pm.velocity;
        normalize(&mut planes[0]);
        let mut numplanes = 1;
        for _ in 0..numbumps {
            let end = ma(self.pm.origin, time_left, self.pm.velocity);
            let trace = self.trace(self.pm.origin, end);
            if trace.allsolid != 0 {
                self.pm.velocity[2] = 0.0;
                return 4;
            }
            if trace.fraction > 0.0 {
                self.pm.origin = trace.endpos;
            }
            if trace.fraction == 1.0 {
                break;
            }
            self.add_to_touched(trace, self.pm.velocity);
            if trace.plane.normal[2] > 0.7 {
                blocked |= 0x01;
            }
            if trace.plane.normal[2] == 0.0 {
                blocked |= 0x02;
            }
            time_left -= time_left * trace.fraction;
            if numplanes >= MAX_CLIP_PLANES {
                self.pm.velocity = [0.0; 3];
                break;
            }
            let mut i = 0;
            while i < numplanes {
                if dot(trace.plane.normal, planes[i]) as f64 > 0.99 {
                    self.pm.velocity = add(trace.plane.normal, self.pm.velocity);
                    break;
                }
                i += 1;
            }
            if i < numplanes {
                continue;
            }
            planes[numplanes] = trace.plane.normal;
            numplanes += 1;
            for i in 0..numplanes {
                let into = dot(self.pm.velocity, planes[i]);
                if into as f64 >= 0.1 {
                    continue;
                }
                let mut clip = clip_velocity(self.pm.velocity, planes[i], 1.0).0;
                for j in 0..numplanes {
                    if j == i {
                        continue;
                    }
                    if dot(clip, planes[j]) as f64 >= 0.1 {
                        continue;
                    }
                    clip = clip_velocity(clip, planes[j], 1.0).0;
                    if dot(clip, planes[i]) >= 0.0 {
                        continue;
                    }
                    let mut dir = cross(planes[i], planes[j]);
                    normalize(&mut dir);
                    let d = dot(dir, self.pm.velocity);
                    clip = scale(dir, d);
                    for (k, plane) in planes.iter().enumerate().take(numplanes) {
                        if k == i || k == j {
                            continue;
                        }
                        if dot(clip, *plane) as f64 >= 0.1 {
                            continue;
                        }
                        self.pm.velocity = [0.0; 3];
                        return 4;
                    }
                }
                self.pm.velocity = clip;
                break;
            }
        }
        blocked
    }

    /// `PM_FlyMove`.
    fn fly_move(&mut self) -> c_int {
        if self.game.flymove_method != 0.0 {
            return self.fly_move_new();
        }
        let numbumps = 4;
        let mut blocked = 0;
        let mut numplanes = 0usize;
        let mut planes = [[0.0f32; 3]; MAX_CLIP_PLANES];
        let mut original_velocity = self.pm.velocity;
        let primal_velocity = self.pm.velocity;
        let mut new_velocity = [0.0f32; 3];
        let mut all_fraction = 0.0f32;
        let mut time_left = self.pm.frametime;
        for _ in 0..numbumps {
            let v = self.pm.velocity;
            if v[0] == 0.0 && v[1] == 0.0 && v[2] == 0.0 {
                break;
            }
            let mut end = [0.0f32; 3];
            for (i, e) in end.iter_mut().enumerate() {
                let fl_scale = time_left * self.pm.velocity[i];
                *e = self.pm.origin[i] + fl_scale;
            }
            let trace = self.trace(self.pm.origin, end);
            all_fraction += trace.fraction;
            if trace.allsolid != 0 {
                self.pm.velocity = ORIGIN;
                return 4;
            }
            if trace.fraction > 0.0 {
                self.pm.origin = trace.endpos;
                original_velocity = self.pm.velocity;
                numplanes = 0;
            }
            if trace.fraction == 1.0 {
                break;
            }
            self.add_to_touched(trace, self.pm.velocity);
            if trace.plane.normal[2] > 0.7 {
                blocked |= 0x01;
            }
            if trace.plane.normal[2] == 0.0 {
                blocked |= 0x02;
            }
            time_left -= time_left * trace.fraction;
            if numplanes >= MAX_CLIP_PLANES {
                self.pm.velocity = ORIGIN;
                break;
            }
            planes[numplanes] = trace.plane.normal;
            numplanes += 1;
            if numplanes == 1 && self.pm.movetype == MOVETYPE_WALK && (self.pm.onground == -1 || self.pm.friction != 1.0) {
                for plane in planes.iter().take(numplanes) {
                    if plane[2] > 0.7 {
                        new_velocity = clip_velocity(original_velocity, *plane, 1.0).0;
                        original_velocity = new_velocity;
                    } else {
                        let overbounce = (1.0 + self.mv.bounce as f64 * (1.0 - self.pm.friction as f64)) as f32;
                        new_velocity = clip_velocity(original_velocity, *plane, overbounce).0;
                    }
                }
                self.pm.velocity = new_velocity;
                original_velocity = new_velocity;
            } else {
                let mut i = 0;
                while i < numplanes {
                    self.pm.velocity = clip_velocity(original_velocity, planes[i], 1.0).0;
                    let mut j = 0;
                    while j < numplanes {
                        if j != i && dot(self.pm.velocity, planes[j]) < 0.0 {
                            break;
                        }
                        j += 1;
                    }
                    if j == numplanes {
                        break;
                    }
                    i += 1;
                }
                if i == numplanes {
                    if numplanes != 2 {
                        self.pm.velocity = ORIGIN;
                        break;
                    }
                    let dir = cross(planes[0], planes[1]);
                    let d = dot(dir, self.pm.velocity);
                    self.pm.velocity = scale(dir, d);
                }
                if dot(self.pm.velocity, primal_velocity) <= 0.0 {
                    self.pm.velocity = ORIGIN;
                    break;
                }
            }
        }
        if all_fraction == 0.0 {
            self.pm.velocity = ORIGIN;
        }
        blocked
    }

    /// `PM_Accelerate`.
    fn accelerate(&mut self, wishdir: Vec3, wishspeed: f32, accel: f32) {
        if self.pm.dead != 0 {
            return;
        }
        if self.pm.waterjumptime != 0.0 {
            return;
        }
        let currentspeed = dot(self.pm.velocity, wishdir);
        let addspeed = wishspeed - currentspeed;
        if addspeed <= 0.0 {
            return;
        }
        let mut accelspeed = accel * self.pm.frametime * wishspeed * self.pm.friction;
        if accelspeed > addspeed {
            accelspeed = addspeed;
        }
        for (i, w) in wishdir.iter().enumerate() {
            self.pm.velocity[i] += accelspeed * w;
        }
    }

    /// `PM_WalkMove`.
    fn walk_move(&mut self) {
        if self.pm.fuser2 as f64 > 0.0 {
            let fl_ratio = ((100.0 - self.pm.fuser2 as f64 * 0.001 * 19.0) * 0.01) as f32;
            if self.game.stamina_restore_rate > 0.0 {
                panic!("mp_stamina_restore_rate > 0 needs powf, which is deferred (D16)");
            }
            self.pm.velocity[0] *= fl_ratio;
            self.pm.velocity[1] *= fl_ratio;
        }
        let mut fmove = self.pm.cmd.forwardmove;
        let mut smove = self.pm.cmd.sidemove;
        let mut maxspeed = self.pm.maxspeed;
        if self.buttons() & IN_RUN != 0 && self.pm.fuser3 > 0.0 {
            fmove *= self.pm.fuser3;
            smove *= self.pm.fuser3;
            maxspeed *= 2.0;
        }
        self.pm.forward[2] = 0.0;
        self.pm.right[2] = 0.0;
        normalize(&mut self.pm.forward);
        normalize(&mut self.pm.right);
        let mut wishvel = [0.0f32; 3];
        for (i, w) in wishvel.iter_mut().enumerate().take(2) {
            *w = self.pm.forward[i] * fmove + self.pm.right[i] * smove;
        }
        wishvel[2] = 0.0;
        let mut wishdir = wishvel;
        let mut wishspeed = normalize(&mut wishdir);
        if wishspeed > maxspeed {
            // (wishvel is not used after this point in the C either)
            let _ = scale(wishvel, maxspeed / wishspeed);
            wishspeed = maxspeed;
        }
        self.pm.velocity[2] = 0.0;
        self.accelerate(wishdir, wishspeed, self.mv.accelerate);
        self.pm.velocity[2] = 0.0;
        self.pm.velocity = add(self.pm.velocity, self.pm.basevelocity);
        let spd = length(self.pm.velocity);
        if (spd as f64) < 1.0 {
            self.pm.velocity = [0.0; 3];
            return;
        }
        let oldonground = self.pm.onground;
        let o = self.pm.origin;
        let v = self.pm.velocity;
        let dest = [o[0] + v[0] * self.pm.frametime, o[1] + v[1] * self.pm.frametime, o[2]];
        let trace = self.trace(self.pm.origin, dest);
        if trace.fraction == 1.0 {
            self.pm.origin = trace.endpos;
            return;
        }
        if oldonground == -1 && self.pm.waterlevel == 0 {
            return;
        }
        if self.pm.waterjumptime != 0.0 {
            return;
        }
        let original = self.pm.origin;
        let originalvel = self.pm.velocity;
        self.fly_move();
        let down = self.pm.origin;
        let downvel = self.pm.velocity;
        self.pm.origin = original;
        self.pm.velocity = originalvel;
        let mut dest = self.pm.origin;
        dest[2] += self.mv.stepsize;
        let trace = self.trace(self.pm.origin, dest);
        if trace.startsolid == 0 && trace.allsolid == 0 {
            self.pm.origin = trace.endpos;
        }
        self.fly_move();
        let mut dest = self.pm.origin;
        dest[2] -= self.mv.stepsize;
        let trace = self.trace(self.pm.origin, dest);
        let use_down = if trace.plane.normal[2] < 0.7 {
            true
        } else {
            if trace.startsolid == 0 && trace.allsolid == 0 {
                self.pm.origin = trace.endpos;
            }
            self.pm.up = self.pm.origin;
            let up = self.pm.up;
            let downdist = (down[0] - original[0]) * (down[0] - original[0]) + (down[1] - original[1]) * (down[1] - original[1]);
            let updist = (up[0] - original[0]) * (up[0] - original[0]) + (up[1] - original[1]) * (up[1] - original[1]);
            downdist > updist
        };
        if use_down {
            self.pm.origin = down;
            self.pm.velocity = downvel;
        } else {
            self.pm.velocity[2] = downvel[2];
        }
    }

    /// `PM_Friction`.
    fn friction(&mut self) {
        if self.pm.waterjumptime != 0.0 {
            return;
        }
        let vel = self.pm.velocity;
        let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
        if speed < 0.1 {
            return;
        }
        let mut drop = 0.0f32;
        if self.pm.onground != -1 {
            let mut start = [0.0f32; 3];
            let mut stop = [0.0f32; 3];
            start[0] = self.pm.origin[0] + vel[0] / speed * 16.0;
            stop[0] = start[0];
            start[1] = self.pm.origin[1] + vel[1] / speed * 16.0;
            stop[1] = start[1];
            start[2] = self.pm.origin[2] + self.pm.player_mins[self.hull()][2];
            stop[2] = start[2] - 34.0;
            let trace = self.trace(start, stop);
            let mut friction = if trace.fraction == 1.0 { self.mv.friction * self.mv.edgefriction } else { self.mv.friction };
            friction *= self.pm.friction;
            let control = if speed < self.mv.stopspeed { self.mv.stopspeed } else { speed };
            drop += friction * (control * self.pm.frametime);
        }
        let mut newspeed = speed - drop;
        if newspeed < 0.0 {
            newspeed = 0.0;
        }
        newspeed /= speed;
        self.pm.velocity = [vel[0] * newspeed, vel[1] * newspeed, vel[2] * newspeed];
    }

    /// `PM_AirAccelerate`.
    fn air_accelerate(&mut self, wishdir: Vec3, wishspeed: f32, accel: f32) {
        if self.pm.dead != 0 || self.pm.waterjumptime != 0.0 {
            return;
        }
        let mut wishspd = wishspeed;
        if wishspd > 30.0 {
            wishspd = 30.0;
        }
        let currentspeed = dot(self.pm.velocity, wishdir);
        let addspeed = wishspd - currentspeed;
        if addspeed <= 0.0 {
            return;
        }
        let mut accelspeed = accel * wishspeed * self.pm.frametime * self.pm.friction;
        if accelspeed > addspeed {
            accelspeed = addspeed;
        }
        for (i, w) in wishdir.iter().enumerate() {
            self.pm.velocity[i] += accelspeed * w;
        }
    }

    /// `PM_WaterMove`.
    fn water_move(&mut self) {
        let cmd = self.pm.cmd;
        let mut wishvel = [0.0f32; 3];
        for (i, w) in wishvel.iter_mut().enumerate() {
            *w = (self.pm.forward[i] * cmd.forwardmove) + (cmd.sidemove * self.pm.right[i]);
        }
        if cmd.forwardmove == 0.0 && cmd.sidemove == 0.0 && cmd.upmove == 0.0 {
            wishvel[2] -= 60.0;
        } else {
            wishvel[2] += cmd.upmove;
        }
        let mut wishdir = wishvel;
        let mut wishspeed = normalize(&mut wishdir);
        if wishspeed > self.pm.maxspeed {
            wishvel = scale(wishvel, self.pm.maxspeed / wishspeed);
            wishspeed = self.pm.maxspeed;
        }
        wishspeed = (wishspeed as f64 * 0.8) as f32;
        self.pm.velocity = add(self.pm.velocity, self.pm.basevelocity);
        let mut temp = self.pm.velocity;
        let speed = normalize(&mut temp);
        let newspeed;
        if speed != 0.0 {
            let mut ns = speed - self.mv.friction * self.pm.friction * self.pm.frametime * speed;
            if ns < 0.0 {
                ns = 0.0;
            }
            self.pm.velocity = scale(self.pm.velocity, ns / speed);
            newspeed = ns;
        } else {
            newspeed = 0.0;
        }
        if wishspeed < 0.1 {
            return;
        }
        let addspeed = wishspeed - newspeed;
        if addspeed > 0.0 {
            normalize(&mut wishvel);
            let mut accelspeed = self.mv.accelerate * self.pm.friction * self.pm.frametime * wishspeed;
            if accelspeed > addspeed {
                accelspeed = addspeed;
            }
            for (i, w) in wishvel.iter().enumerate() {
                self.pm.velocity[i] += accelspeed * w;
            }
        }
        let dest = ma(self.pm.origin, self.pm.frametime, self.pm.velocity);
        let mut start = dest;
        start[2] += self.mv.stepsize + 1.0;
        let trace = self.trace(start, dest);
        if trace.startsolid == 0 && trace.allsolid == 0 {
            self.pm.origin = trace.endpos;
            return;
        }
        self.fly_move();
    }

    /// `PM_AirMove_internal`.
    fn air_move(&mut self) {
        let fmove = self.pm.cmd.forwardmove;
        let smove = self.pm.cmd.sidemove;
        self.pm.forward[2] = 0.0;
        self.pm.right[2] = 0.0;
        normalize(&mut self.pm.forward);
        normalize(&mut self.pm.right);
        let mut wishvel = [0.0f32; 3];
        for (i, w) in wishvel.iter_mut().enumerate().take(2) {
            *w = self.pm.forward[i] * fmove + self.pm.right[i] * smove;
        }
        wishvel[2] = 0.0;
        let mut wishdir = wishvel;
        let mut wishspeed = normalize(&mut wishdir);
        if wishspeed > self.pm.maxspeed {
            let _ = scale(wishvel, self.pm.maxspeed / wishspeed);
            wishspeed = self.pm.maxspeed;
        }
        self.air_accelerate(wishdir, wishspeed, self.mv.airaccelerate);
        self.pm.velocity = add(self.pm.velocity, self.pm.basevelocity);
        self.fly_move();
    }

    fn in_water(&self) -> bool {
        self.pm.waterlevel > 1
    }

    /// `PM_CheckWater`.
    fn check_water(&mut self) -> bool {
        self.pm.waterlevel = 0;
        self.pm.watertype = CONTENTS_EMPTY;
        if self.pm.dead != 0 || self.pm.deadflag != DEAD_NO {
            return false;
        }
        let h = self.hull();
        let (mins, maxs, o) = (self.pm.player_mins[h], self.pm.player_maxs[h], self.pm.origin);
        let mut point = [o[0] + (mins[0] + maxs[0]) * 0.5, o[1] + (mins[1] + maxs[1]) * 0.5, o[2] + mins[2] + 1.0];
        let mut truecont: c_int = 0;
        let cont = self.w.point_contents(self.pm, point, Some(&mut truecont));
        if cont <= CONTENTS_WATER && cont > CONTENTS_TRANSLUCENT {
            self.pm.watertype = cont;
            self.pm.waterlevel = 1;
            let height = mins[2] + maxs[2];
            let heightover2 = (height as f64 * 0.5) as f32;
            point[2] = self.pm.origin[2] + heightover2;
            let cont = self.contents(point);
            if cont <= CONTENTS_WATER && cont > CONTENTS_TRANSLUCENT {
                self.pm.waterlevel = 2;
                point[2] = self.pm.origin[2] + self.pm.view_ofs[2];
                let cont = self.contents(point);
                if cont <= CONTENTS_WATER && cont > CONTENTS_TRANSLUCENT {
                    self.pm.waterlevel = 3;
                }
            }
            if truecont <= CONTENTS_CURRENT_0 && truecont >= CONTENTS_CURRENT_DOWN {
                const CURRENT_TABLE: [Vec3; 6] =
                    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
                let s = (50.0 * self.pm.waterlevel as f64) as f32;
                self.pm.basevelocity = ma(self.pm.basevelocity, s, CURRENT_TABLE[(CONTENTS_CURRENT_0 - truecont) as usize]);
            }
        }
        self.pm.waterlevel > 1
    }

    /// `PM_CategorizePosition`.
    fn categorize_position(&mut self) {
        self.check_water();
        if self.game.movement_version.is_at_least(1, 0)
            && (self.pm.movetype == MOVETYPE_NOCLIP || self.pm.movetype == MOVETYPE_NONE)
        {
            self.pm.onground = -1;
            return;
        }
        let point = [self.pm.origin[0], self.pm.origin[1], self.pm.origin[2] - 2.0];
        if self.pm.velocity[2] > 180.0 {
            self.pm.onground = -1;
            return;
        }
        let tr = self.trace(self.pm.origin, point);
        if tr.plane.normal[2] < 0.7 {
            self.pm.onground = -1;
        } else {
            self.pm.onground = tr.ent;
        }
        if self.pm.onground != -1 {
            self.pm.waterjumptime = 0.0;
            if self.pm.waterlevel < 2 && tr.startsolid == 0 && tr.allsolid == 0 {
                self.pm.origin = tr.endpos;
            }
        }
        if tr.ent > 0 {
            self.add_to_touched(tr, self.pm.velocity);
        }
    }

    /// `PM_GetRandomStuckOffsets`: (table index, offset).
    fn get_random_stuck_offsets(&mut self, n: usize, server: usize) -> (usize, Vec3) {
        let idx = self.st.stuck_last[n][server];
        self.st.stuck_last[n][server] = idx.wrapping_add(1);
        // `idx % ARRAYSIZE(...)`: the C converts `idx` to the 32-bit `size_t`.
        let i = (idx as u32 % STUCK_TABLE as u32) as usize;
        (i, self.st.stuck_table[i])
    }

    /// `PM_ResetStuckOffsets`.
    fn reset_stuck_offsets(&mut self, n: usize, server: usize) {
        self.st.stuck_last[n][server] = 0;
    }

    /// `PM_CheckStuck`.
    fn check_stuck(&mut self) -> bool {
        let mut traceresult = PmTrace::default();
        let pi = self.pm.player_index as usize;
        let sv = self.pm.server as usize;
        let origin = self.pm.origin;
        let mut hitent = self.w.test_player_position(self.pm, origin, Some(&mut traceresult));
        if hitent == -1 {
            self.reset_stuck_offsets(pi, sv);
            return false;
        }
        let base = self.pm.origin;
        if self.pm.server == 0 && (hitent == 0 || !self.pm.physents[hitent as usize].model.is_null()) {
            let mut n_reps = 0;
            self.reset_stuck_offsets(pi, sv);
            loop {
                let (_, offset) = self.get_random_stuck_offsets(pi, sv);
                let test = add(base, offset);
                if self.w.test_player_position(self.pm, test, Some(&mut traceresult)) == -1 {
                    self.reset_stuck_offsets(pi, sv);
                    self.pm.origin = test;
                    return false;
                }
                n_reps += 1;
                if n_reps >= STUCK_TABLE {
                    break;
                }
            }
        }
        let idx = if self.pm.server != 0 { 0 } else { 1 };
        let f_time = self.w.sys_float_time(self.pm) as f32;
        if self.st.stuck_check_time[pi][idx] as f64 >= f_time as f64 - PM_CHECKSTUCK_MINTIME {
            return true;
        }
        self.st.stuck_check_time[pi][idx] = f_time;
        self.w.stuck_touch(self.pm, hitent, &mut traceresult);
        let (i, offset) = self.get_random_stuck_offsets(pi, sv);
        let test = add(base, offset);
        hitent = self.test_pos(test);
        if hitent == -1 {
            self.reset_stuck_offsets(pi, sv);
            if i >= STUCK_TABLE / 2 {
                self.pm.origin = test;
            }
            return false;
        }
        if self.buttons() & (IN_JUMP | IN_DUCK | IN_ATTACK) != 0 && self.pm.physents[hitent as usize].player != 0 {
            let xystep = 8.0f32;
            let zstep = 18.0f32;
            let xyminmax = xystep;
            let zminmax = 4.0 * zstep;
            let mut z = 0.0f32;
            while z <= zminmax {
                let mut x = -xyminmax;
                while x <= xyminmax {
                    let mut y = -xyminmax;
                    while y <= xyminmax {
                        let mut test = base;
                        test[0] += x;
                        test[1] += y;
                        test[2] += z;
                        if self.test_pos(test) == -1 {
                            self.pm.origin = test;
                            return false;
                        }
                        y += xystep;
                    }
                    x += xystep;
                }
                z += zstep;
            }
        }
        true
    }

    /// `PM_SpectatorMove`.
    fn spectator_move(&mut self) {
        if self.pm.iuser1 == OBS_ROAMING {
            let speed = length(self.pm.velocity);
            if speed as f64 >= 1.0 {
                let mut drop = 0.0f32;
                let friction = (self.mv.friction as f64 * 1.5) as f32;
                let control = if speed < self.mv.stopspeed { self.mv.stopspeed } else { speed };
                drop += friction * (control * self.pm.frametime);
                let mut newspeed = speed - drop;
                if newspeed < 0.0 {
                    newspeed = 0.0;
                }
                newspeed /= speed;
                self.pm.velocity = scale(self.pm.velocity, newspeed);
            } else {
                self.pm.velocity = ORIGIN;
            }
            let mut fmove = self.pm.cmd.forwardmove;
            let mut smove = self.pm.cmd.sidemove;
            let mut spectatormaxspeed = self.mv.spectatormaxspeed;
            if self.buttons() & IN_RUN != 0 {
                let fl_air_accelerate = if self.pm.fuser3 > 0.0 { self.pm.fuser3 } else { max(self.mv.airaccelerate / 100.0, 7.0) };
                fmove *= fl_air_accelerate;
                smove *= fl_air_accelerate;
                spectatormaxspeed *= 2.0;
            }
            normalize(&mut self.pm.forward);
            normalize(&mut self.pm.right);
            let mut wishvel = [0.0f32; 3];
            for (i, w) in wishvel.iter_mut().enumerate() {
                *w = self.pm.forward[i] * fmove + self.pm.right[i] * smove;
            }
            wishvel[2] += self.pm.cmd.upmove;
            let mut wishdir = wishvel;
            let mut wishspeed = normalize(&mut wishdir);
            if wishspeed > spectatormaxspeed {
                let _ = scale(wishvel, spectatormaxspeed / wishspeed);
                wishspeed = spectatormaxspeed;
            }
            let currentspeed = dot(self.pm.velocity, wishdir);
            let addspeed = wishspeed - currentspeed;
            if addspeed <= 0.0 && self.game.movement_version.is_less_than(1, 0) {
                return;
            }
            if addspeed > 0.0 {
                let mut accelspeed = self.mv.accelerate * self.pm.frametime * wishspeed;
                if accelspeed > addspeed {
                    accelspeed = addspeed;
                }
                for (i, w) in wishdir.iter().enumerate() {
                    self.pm.velocity[i] += accelspeed * w;
                }
            }
            self.pm.origin = ma(self.pm.origin, self.pm.frametime, self.pm.velocity);
        } else {
            if self.pm.iuser2 <= 0 {
                return;
            }
            let mut target = 0;
            while target < self.pm.numphysent {
                if self.pm.physents[target as usize].info == self.pm.iuser2 {
                    break;
                }
                target += 1;
            }
            if target == self.pm.numphysent {
                return;
            }
            self.pm.angles = self.pm.physents[target as usize].angles;
            self.pm.origin = self.pm.physents[target as usize].origin;
            self.pm.velocity = ORIGIN;
        }
    }

    /// `PM_FixPlayerCrouchStuck`.
    fn fix_player_crouch_stuck(&mut self, direction: c_int) {
        if self.test_pos(self.pm.origin) == -1 {
            return;
        }
        let test = self.pm.origin;
        let mut i = 0;
        while (i as f32) < HALF_HUMAN_HEIGHT {
            self.pm.origin[2] += direction as f32;
            if self.test_pos(self.pm.origin) == -1 {
                return;
            }
            i += 1;
        }
        self.pm.origin = test;
    }

    /// `PM_UnDuck`.
    fn un_duck(&mut self) {
        if (self.game.unduck_method != 0.0 || self.pm.iuser3 & PLAYER_PREVENT_DDUCK != 0)
            && (self.pm.bInDuck != 0 || self.pm.flags & FL_DUCKING == 0)
        {
            self.pm.usehull = 0;
            self.pm.flDuckTime = 0.0;
            self.pm.bInDuck = 0;
            self.pm.view_ofs[2] = PM_VEC_VIEW as f32;
            return;
        }
        let mut new_origin = self.pm.origin;
        if self.pm.onground != -1 {
            let offset = sub(self.pm.player_mins[1], self.pm.player_mins[0]);
            new_origin = add(new_origin, offset);
        }
        let trace = self.trace(new_origin, new_origin);
        if trace.startsolid == 0 {
            self.pm.usehull = 0;
            let trace = self.trace(new_origin, new_origin);
            if trace.startsolid != 0 {
                self.pm.usehull = 1;
                return;
            }
            self.pm.flags &= !FL_DUCKING;
            self.pm.bInDuck = 0;
            self.pm.view_ofs[2] = PM_VEC_VIEW as f32;
            self.pm.flDuckTime = 0.0;
            self.pm.flTimeStepSound -= 100;
            if self.pm.flTimeStepSound < 0 {
                self.pm.flTimeStepSound = 0;
            }
            self.pm.origin = new_origin;
            self.categorize_position();
        }
    }

    /// `PM_Duck`.
    fn duck(&mut self) {
        let buttons = self.buttons();
        let buttons_changed = self.pm.oldbuttons ^ buttons;
        let n_button_pressed = buttons_changed & buttons;
        if buttons & IN_DUCK != 0 {
            self.pm.oldbuttons |= IN_DUCK;
        } else {
            self.pm.oldbuttons &= !IN_DUCK;
        }
        if self.pm.iuser3 & PLAYER_PREVENT_DUCK == PLAYER_PREVENT_DUCK
            || (self.game.freezetime_duck == 0.0 && self.game.freeze_period)
        {
            if self.pm.flags & FL_DUCKING != 0 {
                self.un_duck();
            }
            return;
        }
        if self.pm.dead != 0 || (buttons & IN_DUCK == 0 && self.pm.bInDuck == 0 && self.pm.flags & FL_DUCKING == 0) {
            return;
        }
        let mut mult = PLAYER_DUCKING_MULTIPLIER as f32;
        if self.game.duck_speed_multiplier as f64 > 0.0 {
            mult = self.game.duck_speed_multiplier;
        }
        self.pm.cmd.forwardmove *= mult;
        self.pm.cmd.sidemove *= mult;
        self.pm.cmd.upmove *= mult;
        if buttons & IN_DUCK != 0 {
            if n_button_pressed & IN_DUCK != 0 && self.pm.flags & FL_DUCKING == 0 {
                self.pm.flDuckTime = 1000.0;
                self.pm.bInDuck = 1;
            }
            if self.pm.bInDuck != 0 {
                if (self.pm.flDuckTime as f64 / 1000.0) <= (1.0 - TIME_TO_DUCK) || self.pm.onground == -1 {
                    self.pm.usehull = 1;
                    self.pm.view_ofs[2] = PM_VEC_DUCK_VIEW as f32;
                    self.pm.flags |= FL_DUCKING;
                    self.pm.bInDuck = 0;
                    if self.pm.onground != -1 {
                        let new_origin = sub(self.pm.player_mins[1], self.pm.player_mins[0]);
                        self.pm.origin = sub(self.pm.origin, new_origin);
                        self.fix_player_crouch_stuck(STUCK_MOVEUP);
                        self.categorize_position();
                    }
                } else {
                    let mut duck_fraction = PM_VEC_VIEW as f32;
                    let time = (1.0 - self.pm.flDuckTime as f64 / 1000.0) as f32;
                    if time as f64 >= 0.0 {
                        duck_fraction = spline_fraction(time, (1.0 / TIME_TO_DUCK) as f32);
                    }
                    let f_more = self.pm.player_mins[1][2] - self.pm.player_mins[0][2];
                    self.pm.view_ofs[2] =
                        ((PM_VEC_DUCK_VIEW as f32 - f_more) * duck_fraction) + (PM_VEC_VIEW as f32 * (1.0 - duck_fraction));
                }
            }
        } else {
            self.un_duck();
        }
    }

    /// `PM_LadderMove`.
    fn ladder_move(&mut self, ladder: EntRef) {
        if self.pm.movetype == MOVETYPE_NOCLIP {
            return;
        }
        let model = self.pm.moveents[ladder.index].model;
        let mut modelmins = [0.0f32; 3];
        let mut modelmaxs = [0.0f32; 3];
        self.w.get_model_bounds(self.pm, model, &mut modelmins, &mut modelmaxs);
        let ladder_center = scale(add(modelmins, modelmaxs), 0.5);
        self.pm.movetype = MOVETYPE_FLY;
        let mut floor = self.pm.origin;
        floor[2] += self.pm.player_mins[self.hull()][2] - 1.0;
        let on_floor = self.contents(floor) == CONTENTS_SOLID;
        self.pm.gravity = 0.0;
        let mut trace = Trace::default();
        let origin = self.pm.origin;
        self.w.trace_model(self.pm, ladder, origin, ladder_center, &mut trace);
        if trace.fraction == 1.0 {
            return;
        }
        let mut forward = 0.0f32;
        let mut right = 0.0f32;
        let mut fl_speed = MAX_CLIMB_SPEED as f32;
        if fl_speed > self.pm.maxspeed {
            fl_speed = self.pm.maxspeed;
        }
        let (vpn, v_right, _) = angle_vectors(self.pm.angles);
        if self.pm.flags & FL_DUCKING != 0 {
            if self.game.duck_speed_multiplier as f64 > 0.0 {
                fl_speed *= self.game.duck_speed_multiplier;
            } else {
                fl_speed = (fl_speed as f64 * PLAYER_DUCKING_MULTIPLIER) as f32;
            }
        }
        let buttons = self.buttons();
        if buttons & IN_BACK != 0 {
            forward -= fl_speed;
        }
        if buttons & IN_FORWARD != 0 {
            forward += fl_speed;
        }
        if buttons & IN_MOVELEFT != 0 {
            right -= fl_speed;
        }
        if buttons & IN_MOVERIGHT != 0 {
            right += fl_speed;
        }
        let n = trace.plane.normal;
        if buttons & IN_JUMP != 0 {
            self.pm.movetype = MOVETYPE_WALK;
            self.pm.velocity = scale(n, 270.0);
        } else if forward != 0.0 || right != 0.0 {
            let mut velocity = scale(vpn, forward);
            velocity = ma(velocity, right, v_right);
            let mut tmp = [0.0f32, 0.0, 1.0];
            let mut perp = cross(tmp, n);
            normalize(&mut perp);
            let normal = dot(velocity, n);
            let cross_v = scale(n, normal);
            let lateral = sub(velocity, cross_v);
            tmp = cross(n, perp);
            self.pm.velocity = ma(lateral, -normal, tmp);
            if on_floor && normal > 0.0 {
                self.pm.velocity = ma(self.pm.velocity, MAX_CLIMB_SPEED as f32, n);
            }
        } else {
            self.pm.velocity = [0.0; 3];
        }
    }

    /// `PM_Ladder`.
    fn ladder(&mut self) -> Option<EntRef> {
        for i in 0..self.pm.nummoveent.max(0) as usize {
            let model = self.pm.moveents[i].model;
            if !model.is_null()
                && self.w.get_model_type(self.pm, model) == MOD_BRUSH
                && self.pm.moveents[i].skin == CONTENTS_LADDER
            {
                let r = EntRef { list: EntList::Move, index: i };
                let mut test = [0.0f32; 3];
                let hull = self.w.hull_for_bsp(self.pm, r, &mut test);
                let num = hull.firstclipnode;
                test = sub(self.pm.origin, test);
                if self.w.hull_point_contents(self.pm, hull, num, test) == CONTENTS_EMPTY {
                    continue;
                }
                return Some(r);
            }
        }
        None
    }

    /// `PM_WaterJump`.
    fn water_jump(&mut self) {
        if self.pm.waterjumptime > 10000.0 {
            self.pm.waterjumptime = 10000.0;
        }
        if self.pm.waterjumptime == 0.0 {
            return;
        }
        self.pm.waterjumptime -= self.pm.cmd.msec as f32;
        if self.pm.waterjumptime < 0.0 || self.pm.waterlevel == 0 {
            self.pm.waterjumptime = 0.0;
            self.pm.flags &= !FL_WATERJUMP;
        }
        self.pm.velocity[0] = self.pm.movedir[0];
        self.pm.velocity[1] = self.pm.movedir[1];
    }

    /// `PM_AddGravity`.
    fn add_gravity(&mut self) {
        let ent_gravity = if self.pm.gravity != 0.0 { self.pm.gravity } else { 1.0 };
        self.pm.velocity[2] -= ent_gravity * self.mv.gravity * self.pm.frametime;
        self.pm.velocity[2] += self.pm.basevelocity[2] * self.pm.frametime;
        self.pm.basevelocity[2] = 0.0;
        self.check_velocity();
    }

    /// `PM_PushEntity`.
    fn push_entity(&mut self, push: Vec3) -> PmTrace {
        let end = add(self.pm.origin, push);
        let trace = self.trace(self.pm.origin, end);
        self.pm.origin = trace.endpos;
        if trace.fraction < 1.0 && trace.allsolid == 0 {
            self.add_to_touched(trace, self.pm.velocity);
        }
        trace
    }

    /// `PM_Physics_Toss`.
    fn physics_toss(&mut self) {
        self.check_water();
        if self.pm.velocity[2] > 0.0 {
            self.pm.onground = -1;
        }
        if self.pm.onground != -1 && equal(self.pm.basevelocity, ORIGIN) && equal(self.pm.velocity, ORIGIN) {
            return;
        }
        self.check_velocity();
        let mt = self.pm.movetype;
        if mt != MOVETYPE_FLY && mt != MOVETYPE_BOUNCEMISSILE && mt != MOVETYPE_FLYMISSILE {
            self.add_gravity();
        }
        self.pm.velocity = add(self.pm.velocity, self.pm.basevelocity);
        self.check_velocity();
        let mv = scale(self.pm.velocity, self.pm.frametime);
        self.pm.velocity = sub(self.pm.velocity, self.pm.basevelocity);
        let mut trace = self.push_entity(mv);
        self.check_velocity();
        if trace.allsolid != 0 {
            self.pm.onground = trace.ent;
            self.pm.velocity = ORIGIN;
            return;
        }
        if trace.fraction == 1.0 {
            self.check_water();
            return;
        }
        let backoff = if mt == MOVETYPE_BOUNCE {
            2.0 - self.pm.friction
        } else if mt == MOVETYPE_BOUNCEMISSILE {
            2.0
        } else {
            1.0
        };
        self.pm.velocity = clip_velocity(self.pm.velocity, trace.plane.normal, backoff).0;
        if trace.plane.normal[2] > 0.7 {
            let base = [0.0f32; 3];
            if self.pm.velocity[2] < self.mv.gravity * self.pm.frametime {
                self.pm.onground = trace.ent;
                self.pm.velocity[2] = 0.0;
            }
            let vel = dot(self.pm.velocity, self.pm.velocity);
            if vel < (30 * 30) as f32 || (mt != MOVETYPE_BOUNCE && mt != MOVETYPE_BOUNCEMISSILE) {
                self.pm.onground = trace.ent;
                self.pm.velocity = ORIGIN;
            } else {
                let m = scale(self.pm.velocity, (1.0 - trace.fraction) * self.pm.frametime * 0.9);
                trace = self.push_entity(m);
            }
            let _ = trace;
            self.pm.velocity = sub(self.pm.velocity, base);
        }
        self.check_water();
    }

    /// `PM_NoClip`.
    fn no_clip(&mut self) {
        let mut fmove = self.pm.cmd.forwardmove;
        let mut smove = self.pm.cmd.sidemove;
        if self.buttons() & IN_RUN != 0 && self.pm.fuser3 > 0.0 {
            let fl_air_accelerate = self.pm.fuser3;
            fmove *= fl_air_accelerate;
            smove *= fl_air_accelerate;
        }
        normalize(&mut self.pm.forward);
        normalize(&mut self.pm.right);
        let mut wishvel = [0.0f32; 3];
        for (i, w) in wishvel.iter_mut().enumerate() {
            *w = self.pm.forward[i] * fmove + self.pm.right[i] * smove;
        }
        wishvel[2] += self.pm.cmd.upmove;
        self.pm.origin = ma(self.pm.origin, self.pm.frametime, wishvel);
        self.pm.velocity = [0.0; 3];
    }

    /// `PM_PreventMegaBunnyJumping`.
    fn prevent_mega_bunny_jumping(&mut self) {
        let maxscaledspeed = BUNNYJUMP_MAX_SPEED_FACTOR * self.pm.maxspeed;
        if maxscaledspeed <= 0.0 {
            return;
        }
        let spd = length(self.pm.velocity);
        if spd <= maxscaledspeed {
            return;
        }
        let fraction = ((maxscaledspeed / spd) as f64 * 0.8) as f32;
        self.pm.velocity = scale(self.pm.velocity, fraction);
    }

    /// `PM_JumpHeight`.
    fn jump_height(&self, longjump: bool) -> f32 {
        if longjump {
            if self.game.long_jump_height as f64 > 0.0 {
                return self.game.long_jump_height;
            }
        } else if self.game.jump_height_override as f64 > 0.0 {
            return self.game.jump_height_override;
        }
        let h = if longjump { 56.0f32 } else { max(self.game.jump_height, 0.0) };
        (2.0 * 800.0f32 as f64 * h as f64).sqrt() as f32
    }

    /// `PM_Jump`.
    fn jump(&mut self) {
        if self.pm.dead != 0 {
            self.pm.oldbuttons |= IN_JUMP;
            return;
        }
        if self.pm.waterjumptime != 0.0 {
            self.pm.waterjumptime -= self.pm.cmd.msec as f32;
            if self.pm.waterjumptime < 0.0 {
                self.pm.waterjumptime = 0.0;
            }
            return;
        }
        if self.pm.waterlevel >= 2 {
            self.pm.onground = -1;
            self.pm.velocity[2] = if self.pm.watertype == CONTENTS_WATER {
                100.0
            } else if self.pm.watertype == CONTENTS_SLIME {
                80.0
            } else {
                50.0
            };
            if self.pm.flSwimTime <= 0.0 {
                self.pm.flSwimTime = 1000.0;
                let r = self.random_long(0, 3);
                if let Some(s) = usize::try_from(r).ok().and_then(|i| SND_WADE.get(i)) {
                    self.sound(s, VOL_NORM);
                }
            }
            return;
        }
        if self.pm.iuser3 & PLAYER_PREVENT_JUMP == PLAYER_PREVENT_JUMP || (self.game.freezetime_jump == 0.0 && self.game.freeze_period) {
            return;
        }
        if self.pm.onground == -1 {
            self.pm.oldbuttons |= IN_JUMP;
            return;
        }
        if self.pm.oldbuttons & IN_JUMP != 0 && self.game.autobunnyhopping as f64 <= 0.0 && !self.game.auto_bunny_hopping {
            return;
        }
        if self.pm.bInDuck != 0 && self.pm.flags & FL_DUCKING != 0 {
            return;
        }
        self.catagorize_texture_type();
        self.pm.onground = -1;
        if self.game.enablebunnyhopping as f64 <= 0.0 && !self.game.mega_bunny_jumping {
            self.prevent_mega_bunny_jumping();
        }
        let mut fvel = length(self.pm.velocity);
        let fvol = 1.0f32;
        if fvel >= 150.0 {
            self.play_step_sound(map_texture_type_step_type(self.pm.chtexturetype), fvol);
        }
        let cansuperjump = self.w.physinfo_value_first_byte(self.pm, c"slj") == b'1';
        if self.pm.bInDuck != 0 || self.pm.flags & FL_DUCKING != 0 {
            if cansuperjump && self.buttons() & IN_DUCK != 0 && self.pm.flDuckTime > 0.0 && length(self.pm.velocity) > 50.0 {
                self.pm.punchangle[0] = -5.0;
                fvel = if self.game.long_jump_force as f64 > 0.0 { self.game.long_jump_force } else { PLAYER_LONGJUMP_SPEED * 1.6 };
                for i in 0..2 {
                    self.pm.velocity[i] = self.pm.forward[i] * fvel;
                }
                self.pm.velocity[2] = self.jump_height(true);
            } else {
                self.pm.velocity[2] = self.jump_height(false);
            }
        } else {
            self.pm.velocity[2] = self.jump_height(false);
        }
        if self.pm.fuser2 > 0.0 {
            let fl_ratio = ((100.0 - self.pm.fuser2 as f64 * 0.001 * 19.0) * 0.01) as f32;
            self.pm.velocity[2] *= fl_ratio;
        }
        self.pm.fuser2 = 1315.789429f64 as f32;
        self.fixup_gravity_velocity();
        self.pm.oldbuttons |= IN_JUMP;
    }

    /// `PM_CheckWaterJump`.
    fn check_water_jump(&mut self) {
        if self.pm.waterjumptime != 0.0 {
            return;
        }
        if self.pm.velocity[2] < -180.0 {
            return;
        }
        let mut flatvelocity = [self.pm.velocity[0], self.pm.velocity[1], 0.0];
        let curspeed = normalize(&mut flatvelocity);
        let mut flatforward = [self.pm.forward[0], self.pm.forward[1], 0.0];
        normalize(&mut flatforward);
        if curspeed as f64 != 0.0 && (dot(flatvelocity, flatforward) as f64) < 0.0 {
            return;
        }
        let mut vec_start = self.pm.origin;
        vec_start[2] += WJ_HEIGHT as f32;
        let mut vec_end = ma(vec_start, 24.0, flatforward);
        let savehull = self.pm.usehull;
        self.pm.usehull = 2;
        let mut tr = self.trace(vec_start, vec_end);
        if tr.fraction < 1.0 && tr.plane.normal[2].abs() < 0.1 {
            vec_start[2] += self.pm.player_maxs[savehull as usize][2] - WJ_HEIGHT as f32;
            vec_end = ma(vec_start, 24.0, flatforward);
            self.pm.movedir = ma(ORIGIN, -50.0, tr.plane.normal);
            tr = self.trace(vec_start, vec_end);
            if tr.fraction == 1.0 {
                self.pm.waterjumptime = 2000.0;
                self.pm.velocity[2] = 225.0;
                self.pm.oldbuttons |= IN_JUMP;
                self.pm.flags |= FL_WATERJUMP;
            }
        }
        self.pm.usehull = savehull;
    }

    /// `PM_CheckFalling`.
    fn check_falling(&mut self) {
        if self.pm.onground != -1 && self.pm.dead == 0 && self.pm.flFallVelocity >= PM_PLAYER_FALL_PUNCH_THRESHHOLD as f32 {
            let mut fvol = 0.5f32;
            if self.pm.waterlevel <= 0 {
                if self.pm.flFallVelocity > PM_PLAYER_MAX_SAFE_FALL_SPEED as f32 {
                    fvol = 1.0;
                } else if self.pm.flFallVelocity > (PM_PLAYER_MAX_SAFE_FALL_SPEED / 2) as f32 {
                    fvol = 0.85;
                } else if self.pm.flFallVelocity < PM_PLAYER_MIN_BOUNCE_SPEED as f32 {
                    fvol = 0.0;
                }
            }
            if fvol > 0.0 {
                self.catagorize_texture_type();
                self.play_step_sound(map_texture_type_step_type(self.pm.chtexturetype), fvol);
                self.pm.flTimeStepSound = 300;
                self.pm.punchangle[2] = (self.pm.flFallVelocity as f64 * 0.013) as f32;
                if self.pm.punchangle[0] > 8.0 {
                    self.pm.punchangle[0] = 8.0;
                }
            }
        }
        if self.pm.onground != -1 {
            self.pm.flFallVelocity = 0.0;
        }
    }

    /// `PM_PlayWaterSounds`.
    fn play_water_sounds(&mut self) {
        if self.pm.oldwaterlevel != 0 {
            if self.pm.waterlevel != 0 {
                return;
            }
        } else if self.pm.waterlevel == 0 {
            return;
        }
        let r = self.random_long(0, 3);
        if let Some(s) = usize::try_from(r).ok().and_then(|i| SND_WADE.get(i)) {
            self.sound(s, VOL_NORM);
        }
    }

    /// `PM_CalcRoll`.
    fn calc_roll(angles: Vec3, velocity: Vec3, rollangle: f32, rollspeed: f32) -> f32 {
        let (_, right, _) = angle_vectors(angles);
        let mut side = dot(velocity, right);
        let sign: f32 = if side < 0.0 { -1.0 } else { 1.0 };
        side = side.abs();
        let value = rollangle;
        if side < rollspeed {
            side = side * value / rollspeed;
        } else {
            side = value;
        }
        side * sign
    }

    /// `PM_DropPunchAngle`.
    fn drop_punch_angle(&mut self) {
        let mut p = self.pm.punchangle;
        let mut len = normalize(&mut p);
        len = (len as f64 - (10.0 + len as f64 * 0.5) * self.pm.frametime as f64) as f32;
        len = max(len, 0.0);
        self.pm.punchangle = scale(p, len);
    }

    /// `PM_CheckParameters`.
    fn check_parameters(&mut self) {
        let c = self.pm.cmd;
        let spd = (c.sidemove * c.sidemove + c.forwardmove * c.forwardmove + c.upmove * c.upmove).sqrt();
        let maxspeed = self.pm.clientmaxspeed;
        if maxspeed != 0.0 {
            self.pm.maxspeed = min(maxspeed, self.pm.maxspeed);
        }
        if spd != 0.0 && spd > self.pm.maxspeed {
            let f_ratio = self.pm.maxspeed / spd;
            self.pm.cmd.forwardmove *= f_ratio;
            self.pm.cmd.sidemove *= f_ratio;
            self.pm.cmd.upmove *= f_ratio;
        }
        if self.pm.flags & (FL_FROZEN | FL_ONTRAIN) != 0 || self.pm.dead != 0 {
            self.pm.cmd.forwardmove = 0.0;
            self.pm.cmd.sidemove = 0.0;
            self.pm.cmd.upmove = 0.0;
        }
        self.drop_punch_angle();
        if self.pm.dead == 0 {
            let v_angle = add(self.pm.cmd.viewangles, self.pm.punchangle);
            self.pm.angles[ROLL] = Self::calc_roll(v_angle, self.pm.velocity, self.mv.rollangle, self.mv.rollspeed) * 4.0;
            self.pm.angles[PITCH] = v_angle[PITCH];
            self.pm.angles[YAW] = v_angle[YAW];
        } else {
            self.pm.angles = self.pm.oldangles;
        }
        if self.pm.dead != 0 {
            if self.pm.bInDuck != 0 {
                self.un_duck();
                self.pm.bInDuck = 0;
            }
            self.pm.view_ofs[2] = PM_DEAD_VIEWHEIGHT as f32;
        }
        if self.pm.angles[YAW] > 180.0 {
            self.pm.angles[YAW] -= 360.0;
        }
    }

    /// `PM_ReduceTimers`.
    fn reduce_timers(&mut self) {
        let msec = self.pm.cmd.msec;
        if self.pm.flTimeStepSound > 0 {
            self.pm.flTimeStepSound -= msec as c_int;
            if self.pm.flTimeStepSound < 0 {
                self.pm.flTimeStepSound = 0;
            }
        }
        if self.pm.flDuckTime > 0.0 {
            self.pm.flDuckTime -= msec as f32;
            if self.pm.flDuckTime < 0.0 {
                self.pm.flDuckTime = 0.0;
            }
        }
        if self.pm.flSwimTime > 0.0 {
            self.pm.flSwimTime -= msec as f32;
            if self.pm.flSwimTime < 0.0 {
                self.pm.flSwimTime = 0.0;
            }
        }
        if self.pm.fuser2 as f64 > 0.0 {
            self.pm.fuser2 -= msec as f32;
            if (self.pm.fuser2 as f64) < 0.0 {
                self.pm.fuser2 = 0.0;
            }
        }
    }

    /// `PM_PlayerMove`.
    fn player_move(&mut self, server: bool) {
        self.pm.server = server as c_int;
        self.check_parameters();
        self.pm.numtouch = 0;
        self.pm.frametime = (self.pm.cmd.msec as f64 * 0.001) as f32;
        self.reduce_timers();
        let (f, r, u) = angle_vectors(self.pm.angles);
        self.pm.forward = f;
        self.pm.right = r;
        self.pm.up = u;
        if (self.pm.spectator != 0 || self.pm.iuser1 > 0) && (self.pm.iuser3 <= 0 || self.pm.deadflag == DEAD_DEAD) {
            self.spectator_move();
            self.categorize_position();
            return;
        }
        if self.pm.movetype != MOVETYPE_NOCLIP && self.pm.movetype != MOVETYPE_NONE && self.check_stuck() {
            return;
        }
        self.categorize_position();
        self.pm.oldwaterlevel = self.pm.waterlevel;
        if self.pm.onground == -1 {
            self.pm.flFallVelocity = -self.pm.velocity[2];
        }
        let mut ladder = None;
        if self.pm.dead == 0 && self.pm.flags & FL_ONTRAIN == 0 && self.pm.iuser3 & PLAYER_PREVENT_CLIMB == 0 {
            ladder = self.ladder();
        }
        self.duck();
        self.update_step_sound();
        if self.pm.dead == 0 && self.pm.flags & FL_ONTRAIN == 0 {
            if let Some(l) = ladder {
                self.ladder_move(l);
            } else if self.pm.movetype != MOVETYPE_WALK && self.pm.movetype != MOVETYPE_NOCLIP {
                self.pm.movetype = MOVETYPE_WALK;
            }
        }
        match self.pm.movetype {
            MOVETYPE_NONE => {}
            MOVETYPE_NOCLIP => self.no_clip(),
            MOVETYPE_TOSS | MOVETYPE_BOUNCE => self.physics_toss(),
            MOVETYPE_FLY => {
                self.check_water();
                if self.buttons() & IN_JUMP != 0 {
                    if ladder.is_none() {
                        self.jump();
                    }
                } else {
                    self.pm.oldbuttons &= !IN_JUMP;
                }
                self.pm.velocity = add(self.pm.velocity, self.pm.basevelocity);
                self.fly_move();
                self.pm.velocity = sub(self.pm.velocity, self.pm.basevelocity);
            }
            MOVETYPE_WALK => self.walk(ladder.is_some()),
            mt => {
                let sv = self.pm.server;
                self.w.con_dprintf(self.pm, c"Bogus pmove player movetype %i on (%i) 0=cl 1=sv\n", &[mt, sv]);
            }
        }
    }

    /// The `MOVETYPE_WALK` case of `PM_PlayerMove`.
    fn walk(&mut self, on_ladder: bool) {
        if !self.in_water() {
            self.add_correct_gravity();
        }
        if self.pm.waterjumptime != 0.0 {
            self.water_jump();
            self.fly_move();
            self.check_water();
            return;
        }
        if self.pm.waterlevel >= 2 {
            if self.pm.waterlevel == 2 {
                self.check_water_jump();
            }
            if self.pm.velocity[2] < 0.0 && self.pm.waterjumptime != 0.0 {
                self.pm.waterjumptime = 0.0;
            }
            if self.buttons() & IN_JUMP != 0 {
                self.jump();
            } else {
                self.pm.oldbuttons &= !IN_JUMP;
            }
            self.water_move();
            self.pm.velocity = sub(self.pm.velocity, self.pm.basevelocity);
            self.categorize_position();
        } else {
            if self.buttons() & IN_JUMP != 0 {
                if !on_ladder {
                    self.jump();
                }
            } else {
                self.pm.oldbuttons &= !IN_JUMP;
            }
            if self.pm.onground != -1 {
                self.pm.velocity[2] = 0.0;
                self.friction();
            }
            self.check_velocity();
            if self.pm.onground != -1 {
                self.walk_move();
            } else {
                self.air_move();
            }
            self.categorize_position();
            self.pm.velocity = sub(self.pm.velocity, self.pm.basevelocity);
            self.check_velocity();
            if !self.in_water() {
                self.fixup_gravity_velocity();
            }
            if self.pm.onground != -1 {
                self.pm.velocity[2] = 0.0;
            }
            self.check_falling();
        }
        self.play_water_sounds();
    }
}
