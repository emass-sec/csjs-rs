// SPDX-License-Identifier: GPL-3.0-or-later
//! Routine regression test without the private recordings: a synthetic world (a flat floor and a
//! wall, as axis-aligned planes) answers the movement code's queries, and 2,400 commands walk,
//! turn, strafe, jump, duck and run into the wall. A digest of the movement state after every
//! command, and of the queries' side effects (sounds, touches), must equal the pinned value.
//!
//! What it proves: the port's results do not change by accident, and are the same on every target
//! (`scripts/test-pmove.sh` runs it on x86_64, i686 and wasm32). What it does not prove: parity
//! with the C code. That is `scripts/s2-parity.sh` on the recordings (`docs/s2-results.md`); the
//! pinned digest was taken from the build that passed it. If a deliberate change alters the digest,
//! rerun the parity script before updating the value.

use core::ffi::{c_int, c_void, CStr};

use csrs_pmove::abi::{MoveVars, PlayerMove, PmTrace, Trace, Vec3};
use csrs_pmove::world::{ConArgs, EntRef, HullRef};
use csrs_pmove::{pm_init, pm_move, GameInputs, PmState, World};

const IN_JUMP: u16 = 1 << 1;
const IN_DUCK: u16 = 1 << 2;
const IN_FORWARD: u16 = 1 << 3;
const IN_MOVELEFT: u16 = 1 << 9;
const IN_MOVERIGHT: u16 = 1 << 10;
const WALL_X: f32 = 500.0;
const DIST_EPSILON: f32 = 0.03125;

struct Digest(u64);
impl Digest {
    fn u32(&mut self, v: u32) {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn f(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
    fn v(&mut self, v: Vec3) {
        v.iter().for_each(|&x| self.f(x));
    }
}

/// Floor at z = 0 and a wall at x = `WALL_X`, for the player's current hull.
struct Planes {
    sounds: u32,
    rng: u32,
    time: f64,
    events: Digest,
}

impl Planes {
    /// Signed distances of a position from the planes (inside the world when all are >= 0) and their normals.
    fn dists(pm: &PlayerMove, p: Vec3) -> [(f32, Vec3); 2] {
        let h = pm.usehull as usize;
        [(p[2] + pm.player_mins[h][2], [0.0, 0.0, 1.0]), (WALL_X - (p[0] + pm.player_maxs[h][0]), [-1.0, 0.0, 0.0])]
    }
    fn trace(pm: &PlayerMove, start: Vec3, end: Vec3) -> PmTrace {
        let mut t = PmTrace { fraction: 1.0, endpos: end, ent: -1, ..Default::default() };
        let (s, e) = (Self::dists(pm, start), Self::dists(pm, end));
        if s.iter().any(|d| d.0 < 0.0) {
            t.startsolid = 1;
            t.allsolid = (e.iter().any(|d| d.0 < 0.0)) as c_int;
            t.fraction = 0.0;
            t.endpos = start;
            t.ent = 0;
            return t;
        }
        for i in 0..2 {
            if e[i].0 < 0.0 {
                let f = ((s[i].0 - DIST_EPSILON) / (s[i].0 - e[i].0)).max(0.0);
                if f < t.fraction {
                    t.fraction = f;
                    t.plane.normal = s[i].1;
                    t.ent = 0;
                }
            }
        }
        if t.fraction < 1.0 {
            let f = t.fraction;
            t.endpos = [start[0] + f * (end[0] - start[0]), start[1] + f * (end[1] - start[1]), start[2] + f * (end[2] - start[2])];
        }
        t
    }
}

impl World for Planes {
    fn player_trace(&mut self, pm: &mut PlayerMove, start: Vec3, end: Vec3, _: c_int, _: c_int) -> PmTrace {
        Self::trace(pm, start, end)
    }
    fn test_player_position(&mut self, pm: &mut PlayerMove, pos: Vec3, trace: Option<&mut PmTrace>) -> c_int {
        let t = Self::trace(pm, pos, pos);
        if let Some(out) = trace {
            *out = t;
        }
        if t.startsolid != 0 {
            0
        } else {
            -1
        }
    }
    fn point_contents(&mut self, _: &mut PlayerMove, _: Vec3, truecontents: Option<&mut c_int>) -> c_int {
        if let Some(t) = truecontents {
            *t = -1;
        }
        -1
    }
    fn hull_point_contents(&mut self, _: &mut PlayerMove, _: HullRef, _: c_int, _: Vec3) -> c_int {
        unreachable!("no move entities")
    }
    fn hull_for_bsp(&mut self, _: &mut PlayerMove, _: EntRef, _: &mut Vec3) -> HullRef {
        unreachable!("no move entities")
    }
    fn get_model_type(&mut self, _: &mut PlayerMove, _: *mut c_void) -> c_int {
        unreachable!("no move entities")
    }
    fn get_model_bounds(&mut self, _: &mut PlayerMove, _: *mut c_void, _: &mut Vec3, _: &mut Vec3) {
        unreachable!("no ladders")
    }
    fn trace_model(&mut self, _: &mut PlayerMove, _: EntRef, _: Vec3, _: Vec3, _: &mut Trace) -> f32 {
        unreachable!("no ladders")
    }
    fn stuck_touch(&mut self, _: &mut PlayerMove, hitent: c_int, _: &mut PmTrace) {
        self.events.u32(0x5700_0000 | hitent as u32);
    }
    fn trace_texture(&mut self, _: &mut PlayerMove, _: c_int, _: Vec3, _: Vec3) -> Option<[u8; 32]> {
        let mut name = [0u8; 32];
        name[..8].copy_from_slice(b"-0METAL1");
        Some(name)
    }
    fn physinfo_value_first_byte(&mut self, _: &mut PlayerMove, _: &CStr) -> u8 {
        0
    }
    fn random_long(&mut self, _: &mut PlayerMove, lo: c_int, hi: c_int) -> c_int {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        lo + (self.rng >> 8) as c_int % (hi - lo + 1)
    }
    fn sys_float_time(&mut self, _: &mut PlayerMove) -> f64 {
        self.time
    }
    fn play_sound(&mut self, _: &mut PlayerMove, channel: c_int, sample: &CStr, volume: f32, _: f32, _: c_int, _: c_int) {
        self.sounds += 1;
        self.events.u32(channel as u32);
        sample.to_bytes().iter().for_each(|&b| self.events.u32(b as u32));
        self.events.f(volume);
    }
    fn con_printf(&mut self, _: &mut PlayerMove, fmt: &CStr, _: ConArgs) {
        self.events.u32(fmt.to_bytes().len() as u32);
    }
    fn con_dprintf(&mut self, _: &mut PlayerMove, fmt: &CStr, _: ConArgs) {
        self.events.u32(fmt.to_bytes().len() as u32);
    }
    fn load_file(&mut self, _: &mut PlayerMove, _: &CStr, _: c_int, _: &mut c_int) -> *mut u8 {
        core::ptr::null_mut()
    }
    fn memfgets(&mut self, _: &mut PlayerMove, _: *mut u8, _: c_int, _: &mut c_int, _: &mut [u8]) -> bool {
        false
    }
    fn free_file(&mut self, _: &mut PlayerMove, _: *mut u8) {}
}

fn movevars() -> MoveVars {
    // SAFETY: all-zero is valid for this plain C struct.
    let mut mv: MoveVars = unsafe { core::mem::zeroed() };
    mv.gravity = 800.0;
    mv.stopspeed = 75.0;
    mv.maxspeed = 320.0;
    mv.spectatormaxspeed = 500.0;
    mv.accelerate = 5.0;
    mv.airaccelerate = 10.0;
    mv.friction = 4.0;
    mv.edgefriction = 2.0;
    mv.entgravity = 1.0;
    mv.bounce = 1.0;
    mv.stepsize = 18.0;
    mv.maxvelocity = 2000.0;
    mv.footsteps = 1;
    mv.rollangle = 0.0;
    mv.rollspeed = 0.0;
    mv
}

fn player() -> Box<PlayerMove> {
    // SAFETY: all-zero is valid for `playermove_t` (null pointers, `None` callbacks, numbers), and the
    // allocation has its layout. (`Box::new_zeroed` would need Rust 1.92, above the crate's 1.84.)
    let layout = std::alloc::Layout::new::<PlayerMove>();
    let mut pm: Box<PlayerMove> = unsafe {
        let p = std::alloc::alloc_zeroed(layout) as *mut PlayerMove;
        assert!(!p.is_null());
        Box::from_raw(p)
    };
    pm.multiplayer = 1;
    pm.movetype = 3;
    pm.gravity = 1.0;
    pm.friction = 1.0;
    pm.maxspeed = 900.0;
    pm.clientmaxspeed = 250.0;
    pm.onground = -1;
    pm.runfuncs = 1;
    pm.numphysent = 1;
    pm.origin = [0.0, 0.0, 40.0];
    pm.view_ofs = [0.0, 0.0, 17.0];
    pm.player_mins = [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]];
    pm.player_maxs = [[16.0, 16.0, 36.0], [16.0, 16.0, 18.0], [0.0; 3], [32.0, 32.0, 32.0]];
    pm
}

/// How often the course reached each behaviour (asserted, so a change to the course cannot silently drop one).
#[derive(Debug, Default)]
struct Reached {
    ground: u32,
    air: u32,
    ducked: u32,
    jumps: u32,
    wall: u32,
    sounds: u32,
}

fn run() -> (u64, Box<PlayerMove>, Reached) {
    let mut r = Reached::default();
    let mut pm = player();
    let mv = movevars();
    let mut w = Planes { sounds: 0, rng: 1, time: 0.0, events: Digest(0xcbf2_9ce4_8422_2325) };
    let mut st = PmState::default();
    let game = GameInputs::default();
    pm_init(&mut pm, &mut w, &mut st);
    let mut d = Digest(0xcbf2_9ce4_8422_2325);
    for i in 0..2400u32 {
        // The engine's part between commands: the clamp to sv_maxspeed and the multiplayer ground reset.
        pm.maxspeed = 900.0;
        pm.onground = -1;
        pm.oldangles = pm.angles;
        pm.angles = pm.cmd.viewangles;
        let phase = i / 200;
        let mut buttons = IN_FORWARD;
        let side = match phase % 3 {
            0 => 0.0,
            1 => {
                buttons |= IN_MOVELEFT;
                -250.0
            }
            _ => {
                buttons |= IN_MOVERIGHT;
                250.0
            }
        };
        if i % 197 < 2 {
            buttons |= IN_JUMP;
        }
        if (phase == 4 || phase == 9) && i % 200 > 20 {
            buttons |= IN_DUCK;
        }
        pm.cmd.msec = 10;
        pm.cmd.buttons = buttons;
        pm.cmd.forwardmove = 250.0;
        pm.cmd.sidemove = side;
        pm.cmd.upmove = 0.0;
        // Even phases face the wall (yaw within 60 degrees of +x), odd phases turn through every quadrant; pitch swings.
        let yaw = if phase % 2 == 0 { ((i % 240) as f32 - 120.0) * 0.5 } else { (i as f32 * 0.731) % 360.0 - 180.0 };
        pm.cmd.viewangles = [((i % 180) as f32 - 90.0) * 0.37, yaw, 0.0];
        w.time += 0.01;
        let was_on_ground = pm.flags & (1 << 9) != 0;
        pm_move(&mut pm, &mv, 1, &mut w, &mut st, &game);
        if pm.onground != -1 { r.ground += 1 } else { r.air += 1 }
        r.ducked += (pm.usehull == 1) as u32;
        r.jumps += (was_on_ground && pm.velocity[2] > 200.0) as u32;
        r.wall += pm.touchindex[..pm.numtouch as usize].iter().any(|t| t.plane.normal[0] != 0.0) as u32;
        d.v(pm.origin);
        d.v(pm.velocity);
        d.v(pm.angles);
        d.v(pm.view_ofs);
        d.v(pm.punchangle);
        d.v(pm.forward);
        d.v(pm.right);
        d.v(pm.up);
        d.v(pm.basevelocity);
        for x in [pm.flDuckTime, pm.flFallVelocity, pm.fuser2, pm.frametime, pm.cmd.forwardmove, pm.cmd.sidemove] {
            d.f(x);
        }
        for x in [pm.flags, pm.onground, pm.usehull, pm.bInDuck, pm.flTimeStepSound, pm.iStepLeft, pm.oldbuttons, pm.numtouch] {
            d.u32(x as u32);
        }
        d.u32(pm.chtexturetype as u32);
        for t in &pm.touchindex[..pm.numtouch as usize] {
            d.v(t.endpos);
            d.f(t.fraction);
            d.v(t.deltavelocity);
        }
    }
    d.u32(w.events.0 as u32);
    d.u32((w.events.0 >> 32) as u32);
    r.sounds = w.sounds;
    (d.0, pm, r)
}

/// Taken from the build that passed `scripts/s2-parity.sh`; equal on x86_64, i686 and wasm32.
const PINNED: u64 = 0xaac7_19f8_e9f3_386a;

#[test]
fn synthetic_course_is_pinned() {
    let (digest, pm, r) = run();
    eprintln!("reached: {r:?}");
    assert!(r.ground > 500 && r.air > 100 && r.ducked > 100 && r.jumps >= 10 && r.wall > 20 && r.sounds > 10, "course too narrow: {r:?}");
    // Sanity: the player ends inside the world, on the floor or above it.
    assert!(pm.origin[2] >= 36.0 - DIST_EPSILON && pm.origin[0] <= WALL_X - 16.0, "left the world: {:?}", pm.origin);
    assert_eq!(digest, PINNED, "digest {digest:#018x}");
}
