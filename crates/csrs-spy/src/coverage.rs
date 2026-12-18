// SPDX-License-Identifier: GPL-3.0-or-later
//! Movement coverage from a format v2 stream: which `PM_PlayerMove` code paths and behaviours each
//! recorded call exercised. Tags are **inferred** from the recorded state before and after the call
//! and from its queries, following the dispatch in ReGameDLL `pm_shared/pm_shared.cpp:3130-3378`.
//! Each tag documents the rule that sets it (`TAGS`). The world-query counts are exact.

use std::collections::{BTreeMap, HashMap};

use crate::pmq::{chunks, kind, layout as L, Dec, Fn, Query, FNS};
use crate::record::pm;

// i386 `playermove_t` head offsets (measured, `layout/run.sh`).
const H_BINDUCK: usize = 144;
const H_FALLVEL: usize = 156;
const H_BASEVEL: usize = 116;
const H_OLDBUTTONS: usize = 200;
const H_WATERJUMPTIME: usize = 204;
const H_SPECTATOR: usize = 216;
const H_IUSER1: usize = 508;
// physent_t offsets.
const PE_PLAYER: usize = 32;
const PE_MOVETYPE: usize = 124;
const PE_SOLID: usize = 96;
// pmtrace_t offsets.
const T_FRACTION: usize = 16;
const T_NORMAL: usize = 32;
const T_ENT: usize = 48;

const FL_DUCKING: i32 = 1 << 14;
const FL_ONTRAIN: i32 = 1 << 24;
const IN_JUMP: u16 = 1 << 1;
const IN_DUCK: u16 = 1 << 2;
const MOVETYPE_WALK: i32 = 3;
const MOVETYPE_FLY: i32 = 5;
const MOVETYPE_NOCLIP: i32 = 8;
const MOVETYPE_PUSH: i32 = 7;
const STEPSIZE: f32 = 18.0;
const FALL_PUNCH: f32 = 250.0; // PM_PLAYER_FALL_PUNCH_THRESHHOLD, pm_shared.h:71
const SAFE_FALL: f32 = 580.0; // PM_PLAYER_MAX_SAFE_FALL_SPEED, pm_shared.h:69
const BUNNY_FACTOR: f32 = 1.2; // BUNNYJUMP_MAX_SPEED_FACTOR, pm_shared.h:74

/// (tag, rule). Paths first (one per call, in dispatch order), then behaviours (any number per call).
pub const TAGS: &[(&str, &str)] = &[
    ("path:spectator", "spectator or iuser1 > 0 before: PM_SpectatorMove (:3136)"),
    ("path:stuck-return", "stuck detected and no PointContents query: PM_CheckStuck returned true (:3143) before PM_CategorizePosition"),
    ("path:noclip", "movetype NOCLIP: PM_NoClip (:3226)"),
    ("path:ladder", "movetype FLY after the call: PM_LadderMove set it (:2234), then the FLY case (:3234)"),
    ("path:waterjump", "waterjumptime != 0 before, movetype WALK: PM_WaterJump (:3265)"),
    ("path:swim", "waterlevel >= 2, movetype WALK: PM_WaterMove (:3301)"),
    ("path:walk", "on ground at dispatch (PM_CategorizePosition's trace 2 units down hit a plane with normal.z >= 0.7), waterlevel < 2: PM_Friction + PM_WalkMove (:3329-3338)"),
    ("path:air", "not on ground at dispatch, waterlevel < 2: PM_AirMove (:3343)"),
    ("path:dead", "dead != 0 before"),
    ("path:other", "movetype not covered above (NONE, TOSS, BOUNCE)"),
    ("stuck:detected", "first TestPlayerPosition (start origin) hit something: PM_CheckStuck's stuck branch (:1711-1777)"),
    ("stuck:touch", "PM_StuckTouch query (server side of PM_CheckStuck)"),
    ("stuck:time", "Sys_FloatTime query (PM_CheckStuck's per-player check interval, :1767)"),
    ("stuck:too-soon", "stuck, Sys_FloatTime asked, no StuckTouch: checked again within 0.05 s, returns (:1766)"),
    ("stuck:freed", "stuck, and the call went on to PM_CategorizePosition: a stuck-table offset was free (:1781-1788)"),
    ("stuck:player-search", "stuck, more than two TestPlayerPosition queries: the grid search for a player stuck in a player with jump, duck or attack held (:1790-1815)"),
    ("stuck:nudged", "stuck detected and the origin changed in the call"),
    ("jump", "IN_JUMP newly pressed (not in oldbuttons), on ground at dispatch, vertical speed > 0 after, not on ground after"),
    ("jump:chained", "jump in the call right after the player's landing call (bunny hop)"),
    ("jump:speed-capped", "jump with speed before > 1.2 x maxspeed (the clamped maxspeed, read after the call): PM_PreventMegaBunnyJumping (:2742)"),
    ("jump:ducked", "jump with IN_DUCK held"),
    ("jump:ladder-off", "IN_JUMP on a ladder (movetype FLY before): jump off in PM_LadderMove"),
    ("duck:held", "IN_DUCK in the command"),
    ("duck:in-progress", "bInDuck after (duck transition, PM_Duck)"),
    ("duck:full", "FL_DUCKING after"),
    ("duck:unduck", "FL_DUCKING before, not after: PM_UnDuck"),
    ("duck:in-air", "IN_DUCK while airborne (crouch jump)"),
    ("air:strafe", "airborne, sidemove != 0 and yaw changed since the player's previous call"),
    ("air:gain", "airborne and horizontal speed after > before (air acceleration)"),
    ("land", "airborne at dispatch, on ground after"),
    ("fall:punch", "land with flFallVelocity >= 250: PM_CheckFalling punch and sound (:2894)"),
    ("fall:hard", "land with flFallVelocity > 580 (fall damage on the game side)"),
    ("step:up", "on ground at dispatch and after, 0.5 < dz <= 18, and a trace raised by stepsize (PM_WalkMove step)"),
    ("step:stairs", "step:up on flat ground (ground plane normal.z >= 0.999 at dispatch)"),
    ("slope:ramp", "ground trace (2 units down) hit a plane with 0.7 <= normal.z < 0.999"),
    ("slope:steep", "ground trace hit a plane with 0 < normal.z < 0.7 (too steep to stand)"),
    ("water:enter", "waterlevel 0 before, > 0 after"),
    ("water:under", "waterlevel 3"),
    ("water:jump-check", "waterlevel 2: PM_CheckWaterJump"),
    ("basevelocity", "basevelocity non-zero before or after (conveyor, trigger_push, moving ground)"),
    ("ontrain", "FL_ONTRAIN"),
    ("ground:pusher", "standing on a physent with movetype PUSH (door, plat, train)"),
    ("ground:player", "standing on another player"),
    ("ground:entity", "standing on a non-world, non-player physent"),
    ("velocity:clamped", "a velocity component above sv_maxvelocity before or after: PM_CheckVelocity clamps it and prints (Con_DPrintf, :545-552)"),
    ("velocity:nan", "a NaN velocity or origin component before the call: PM_CheckVelocity zeroes it and prints (Con_Printf, :534-540)"),
    ("hit:player", "a PlayerTrace or touch hit a player physent"),
    ("hit:entity", "a PlayerTrace or touch hit a non-world, non-player physent"),
    ("touch", "numtouch > 0 after"),
    ("moveents", "nummoveent > 0 (ladders, water volumes near the player)"),
    ("usehull:ducked", "usehull 1 before"),
    ("sound:step", "PlaySound of a footstep surface (pl_step, pl_metal, pl_dirt, pl_duct, pl_grate, pl_tile, pl_snow)"),
    ("sound:ladder", "PlaySound pl_ladder"),
    ("sound:water", "PlaySound pl_slosh or pl_wade"),
    ("sound:other", "PlaySound of anything else (e.g. fall and jump sounds)"),
];

fn i32_at(b: &[u8], o: usize) -> i32 {
    b.get(o..o + 4).map_or(0, |s| i32::from_le_bytes(s.try_into().unwrap()))
}
fn f32_at(b: &[u8], o: usize) -> f32 {
    b.get(o..o + 4).map_or(0.0, |s| f32::from_le_bytes(s.try_into().unwrap()))
}
fn v3_at(b: &[u8], o: usize) -> [f32; 3] {
    [f32_at(b, o), f32_at(b, o + 4), f32_at(b, o + 8)]
}
fn hlen(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// One recorded `PM_Move` call, as far as coverage needs it.
#[derive(Default)]
pub struct Call {
    pub seq: u32,
    pub player: i32,
    pub before: Vec<u8>,
    pub cmd: Vec<u8>,
    pub nummoveent: i32,
    pub after: Vec<u8>,
    pub touches: Vec<Vec<u8>>,
    pub physents: Vec<Vec<u8>>,
    pub queries: Vec<Query>,
}

impl Call {
    fn physent(&self, i: i32) -> Option<&[u8]> {
        self.physents.get(usize::try_from(i).ok()?).map(|v| v.as_slice())
    }
    fn is_player(&self, i: i32) -> bool {
        i > 0 && self.physent(i).is_some_and(|p| i32_at(p, PE_PLAYER) != 0)
    }
}

/// Per-player memory between calls, for rules that look at the previous call.
#[derive(Default, Clone, Copy)]
pub struct Prev {
    pub airborne: bool,
    pub landed: bool,
    pub yaw: f32,
    pub seen: bool,
}

pub fn classify(c: &Call, prev: &mut Prev) -> Vec<&'static str> {
    let (b, a) = (&c.before, &c.after);
    let mut t = Vec::new();
    let buttons = u16::from_le_bytes([c.cmd[pm::C_BUTTONS], c.cmd[pm::C_BUTTONS + 1]]);
    let side = f32_at(&c.cmd, pm::C_FORWARDMOVE + 4);
    let yaw = f32_at(&c.cmd, pm::C_VIEWANGLES + 4);
    let (mt_b, mt_a) = (i32_at(b, pm::H_MOVETYPE), i32_at(a, pm::H_MOVETYPE));
    let (og_b, og_a) = (i32_at(b, pm::H_ONGROUND), i32_at(a, pm::H_ONGROUND));
    let (wl_b, wl_a) = (i32_at(b, pm::H_WATERLEVEL), i32_at(a, pm::H_WATERLEVEL));
    let (fl_b, fl_a) = (i32_at(b, pm::H_FLAGS), i32_at(a, pm::H_FLAGS));
    let (o_b, o_a) = (v3_at(b, pm::H_ORIGIN), v3_at(a, pm::H_ORIGIN));
    let (v_b, v_a) = (v3_at(b, pm::H_VELOCITY), v3_at(a, pm::H_VELOCITY));
    let dead = i32_at(b, pm::H_DEAD) != 0;
    let spectator = i32_at(b, H_SPECTATOR) != 0 || i32_at(b, H_IUSER1) > 0;
    // The engine sets onground to -1 before every multiplayer call (Xash `sv_pmove.c:549`), and
    // PM_CategorizePosition recomputes it first (:3149): from a trace 2 units down from the start origin,
    // skipped (airborne) when the vertical speed exceeds 180. Read the dispatch-time value from that trace.
    let _ = og_b;
    let ground_trace = c.queries.iter().find(|q| {
        q.depth == 0 && q.fn_id == Fn::PlayerTrace as u16 && {
            let (s, e) = (v3_at(&q.args, 0), v3_at(&q.args, 12));
            s == o_b && e[0] == s[0] && e[1] == s[1] && (s[2] - e[2] - 2.0).abs() < 1e-3
        }
    });
    let airborne_b = !ground_trace.is_some_and(|q| f32_at(&q.result, T_NORMAL + 8) >= 0.7);

    // Stuck check: PM_CheckStuck's first query is TestPlayerPosition at the start origin.
    let first = c.queries.iter().find(|q| q.depth == 0);
    let stuck = !spectator
        && mt_b != MOVETYPE_NOCLIP
        && first.is_some_and(|q| q.fn_id == Fn::TestPlayerPosition as u16 && i32_at(&q.result, 0) != -1 && v3_at(&q.args, 0) == o_b);
    // After PM_CheckStuck, PM_CategorizePosition always asks PointContents (PM_CheckWater); a call without it
    // ended in PM_CheckStuck.
    let returned_early = !c.queries.iter().any(|q| q.fn_id == Fn::PointContents as u16);
    let tpp = c.queries.iter().filter(|q| q.fn_id == Fn::TestPlayerPosition as u16).count();
    let has = |f: Fn| c.queries.iter().any(|q| q.fn_id == f as u16);

    let path = if spectator {
        "path:spectator"
    } else if stuck && returned_early {
        "path:stuck-return"
    } else if dead {
        "path:dead"
    } else if mt_b == MOVETYPE_NOCLIP {
        "path:noclip"
    } else if mt_a == MOVETYPE_FLY {
        "path:ladder"
    } else if mt_a != MOVETYPE_WALK {
        "path:other"
    } else if f32_at(b, H_WATERJUMPTIME) != 0.0 {
        "path:waterjump"
    } else if wl_b >= 2 || wl_a >= 2 {
        "path:swim"
    } else if airborne_b {
        "path:air"
    } else {
        "path:walk"
    };
    t.push(path);

    if stuck {
        t.push("stuck:detected");
        if has(Fn::SysFloatTime) && !has(Fn::StuckTouch) {
            t.push("stuck:too-soon");
        }
        if !returned_early {
            t.push("stuck:freed");
        }
        if tpp > 2 {
            t.push("stuck:player-search");
        }
        if o_a != o_b {
            t.push("stuck:nudged");
        }
    }
    if has(Fn::StuckTouch) {
        t.push("stuck:touch");
    }
    if has(Fn::SysFloatTime) {
        t.push("stuck:time");
    }

    let jump_new = buttons & IN_JUMP != 0 && i32_at(b, H_OLDBUTTONS) as u16 & IN_JUMP == 0;
    if jump_new && !airborne_b && og_a == -1 && v_a[2] > 0.0 && mt_a == MOVETYPE_WALK && wl_b < 2 {
        t.push("jump");
        if prev.seen && prev.landed {
            t.push("jump:chained");
        }
        let speed = (v_b[0] * v_b[0] + v_b[1] * v_b[1] + v_b[2] * v_b[2]).sqrt();
        // maxspeed before the call is the engine's sv_maxspeed; PM_CheckParameters clamps it to the player's
        // own (:3131), so the value after the call is the one PM_PreventMegaBunnyJumping used.
        if speed > BUNNY_FACTOR * f32_at(a, pm::H_MAXSPEED) {
            t.push("jump:speed-capped");
        }
        if buttons & IN_DUCK != 0 {
            t.push("jump:ducked");
        }
    }
    if mt_b == MOVETYPE_FLY && buttons & IN_JUMP != 0 {
        t.push("jump:ladder-off");
    }
    if buttons & IN_DUCK != 0 {
        t.push("duck:held");
        if airborne_b {
            t.push("duck:in-air");
        }
    }
    if i32_at(a, H_BINDUCK) != 0 {
        t.push("duck:in-progress");
    }
    if fl_a & FL_DUCKING != 0 {
        t.push("duck:full");
    }
    if fl_b & FL_DUCKING != 0 && fl_a & FL_DUCKING == 0 {
        t.push("duck:unduck");
    }
    if airborne_b && mt_a == MOVETYPE_WALK && wl_b < 2 {
        if side != 0.0 && prev.seen && (yaw - prev.yaw).abs() > 1e-3 {
            t.push("air:strafe");
        }
        if hlen(v_a) > hlen(v_b) + 1e-3 {
            t.push("air:gain");
        }
    }
    if airborne_b && og_a != -1 {
        t.push("land");
        let fall = f32_at(b, H_FALLVEL).max(-v_b[2]);
        if fall >= FALL_PUNCH {
            t.push("fall:punch");
        }
        if fall > SAFE_FALL {
            t.push("fall:hard");
        }
    }
    let raised = c.queries.iter().any(|q| {
        q.fn_id == Fn::PlayerTrace as u16 && {
            let (s, e) = (v3_at(&q.args, 0), v3_at(&q.args, 12));
            s[0] == e[0] && s[1] == e[1] && (e[2] - s[2] - STEPSIZE).abs() < 1e-3
        }
    });
    let dz = o_a[2] - o_b[2];
    if !airborne_b && og_a != -1 && dz > 0.5 && dz <= STEPSIZE + 0.01 && raised {
        t.push("step:up");
        if ground_trace.is_some_and(|q| f32_at(&q.result, T_NORMAL + 8) >= 0.999) {
            t.push("step:stairs");
        }
    }
    for q in &c.queries {
        if q.fn_id != Fn::PlayerTrace as u16 {
            continue;
        }
        let (s, e) = (v3_at(&q.args, 0), v3_at(&q.args, 12));
        let r = &q.result;
        if s[0] == e[0] && s[1] == e[1] && (s[2] - e[2] - 2.0).abs() < 1e-3 && f32_at(r, T_FRACTION) < 1.0 {
            let nz = f32_at(r, T_NORMAL + 8);
            if (0.7..0.999).contains(&nz) && !t.contains(&"slope:ramp") {
                t.push("slope:ramp");
            }
            if nz > 0.0 && nz < 0.7 && !t.contains(&"slope:steep") {
                t.push("slope:steep");
            }
        }
    }
    if wl_b == 0 && wl_a > 0 {
        t.push("water:enter");
    }
    if wl_b == 3 || wl_a == 3 {
        t.push("water:under");
    }
    if wl_b == 2 && mt_a == MOVETYPE_WALK {
        t.push("water:jump-check");
    }
    if v3_at(b, H_BASEVEL) != [0.0; 3] || v3_at(a, H_BASEVEL) != [0.0; 3] {
        t.push("basevelocity");
    }
    if fl_b & FL_ONTRAIN != 0 {
        t.push("ontrain");
    }
    if og_a > 0 {
        if c.is_player(og_a) {
            t.push("ground:player");
        } else if c.physent(og_a).is_some_and(|p| i32_at(p, PE_MOVETYPE) == MOVETYPE_PUSH) {
            t.push("ground:pusher");
        } else {
            t.push("ground:entity");
        }
    }
    let mut hits: Vec<i32> = c.touches.iter().map(|tr| i32_at(tr, T_ENT)).collect();
    hits.extend(c.queries.iter().filter(|q| q.fn_id == Fn::PlayerTrace as u16 && f32_at(&q.result, T_FRACTION) < 1.0).map(|q| i32_at(&q.result, T_ENT)));
    if hits.iter().any(|&e| c.is_player(e)) {
        t.push("hit:player");
    }
    if hits.iter().any(|&e| e > 0 && !c.is_player(e) && c.physent(e).is_some_and(|p| i32_at(p, PE_SOLID) != 0)) {
        t.push("hit:entity");
    }
    if c.queries.iter().any(|q| q.fn_id == Fn::ConDPrintf as u16) || v_b.iter().chain(v_a.iter()).any(|x| x.abs() > 2000.0) {
        t.push("velocity:clamped");
    }
    if has(Fn::ConPrintf) || v_b.iter().chain(o_b.iter()).any(|x| x.is_nan()) {
        t.push("velocity:nan");
    }
    if !c.touches.is_empty() {
        t.push("touch");
    }
    if c.nummoveent > 0 {
        t.push("moveents");
    }
    if i32_at(b, pm::H_USEHULL) == 1 {
        t.push("usehull:ducked");
    }
    for q in c.queries.iter().filter(|q| q.fn_id == Fn::PlaySound as u16) {
        let mut d = Dec(&q.args);
        let _ = d.i32();
        let name = d.str().flatten().map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_default();
        let tag = if name.contains("pl_ladder") {
            "sound:ladder"
        } else if name.contains("pl_slosh") || name.contains("pl_wade") {
            "sound:water"
        } else if ["pl_step", "pl_metal", "pl_dirt", "pl_duct", "pl_grate", "pl_tile", "pl_snow"].iter().any(|s| name.contains(s)) {
            "sound:step"
        } else {
            "sound:other"
        };
        if !t.contains(&tag) {
            t.push(tag);
        }
    }

    prev.airborne = og_a == -1;
    prev.landed = airborne_b && og_a != -1;
    prev.yaw = yaw;
    prev.seen = true;
    t
}

/// Coverage of one stream: tag counts overall and per segment (MARK label), callback counts.
#[derive(Default)]
pub struct Coverage {
    pub calls: u64,
    pub tags: BTreeMap<&'static str, u64>,
    pub segments: Vec<(String, u64, BTreeMap<&'static str, u64>)>,
    /// Per segment: (min z, max z, max horizontal speed, total msec, distinct players).
    pub seg_stats: Vec<(f32, f32, f32, u64, std::collections::BTreeSet<i32>)>,
    pub fns: BTreeMap<u16, u64>,
    /// Sound sample names played, with counts.
    pub sounds: BTreeMap<String, u64>,
}

pub fn analyse(stream: &[u8]) -> Coverage {
    let mut cov = Coverage::default();
    cov.segments.push(("(before the first mark)".into(), 0, BTreeMap::new()));
    cov.seg_stats.push((f32::INFINITY, f32::NEG_INFINITY, 0.0, 0, Default::default()));
    let mut prev: HashMap<i32, Prev> = HashMap::new();
    let mut cur: Option<Call> = None;
    for (k, p) in chunks(stream) {
        let mut d = Dec(p);
        match k {
            kind::MARK => {
                let _ = d.f32();
                let label = d.str().flatten().map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_default();
                cov.segments.push((label, 0, BTreeMap::new()));
                cov.seg_stats.push((f32::INFINITY, f32::NEG_INFINITY, 0.0, 0, Default::default()));
            }
            kind::CALL_BEGIN => {
                let (seq, entry) = (d.u32().unwrap_or(0), d.u8().unwrap_or(0));
                let (_, _, player) = (d.i32(), d.f32(), d.i32().unwrap_or(-1));
                // PM_Init calls are kept for their query counts and not classified.
                cur = Some(Call { seq, player: if entry == 1 { player } else { i32::MIN }, ..Default::default() });
            }
            kind::STATE_BEFORE => {
                if let Some(c) = cur.as_mut() {
                    c.before = d.take(pm::HEAD).unwrap_or_default().to_vec();
                    c.cmd = d.take(pm::CMD_SIZE).unwrap_or_default().to_vec();
                    c.nummoveent = d.i32().unwrap_or(0);
                }
            }
            kind::ENTITIES => {
                if let (Some(c), Some(0), Some(n)) = (cur.as_mut(), d.u8(), d.u32()) {
                    for _ in 0..n {
                        let Some(raw) = d.take(L::PHYSENT_SIZE) else { break };
                        c.physents.push(raw.to_vec());
                        let _ = (d.str(), d.i32());
                    }
                }
            }
            kind::QUERY => {
                if let (Some(c), Some(q)) = (cur.as_mut(), Query::decode(p)) {
                    *cov.fns.entry(q.fn_id).or_default() += 1;
                    if q.fn_id == Fn::PlaySound as u16 {
                        let mut a = Dec(&q.args);
                        let _ = a.i32();
                        if let Some(Some(s)) = a.str() {
                            *cov.sounds.entry(String::from_utf8_lossy(s).into_owned()).or_default() += 1;
                        }
                    }
                    c.queries.push(q);
                }
            }
            kind::STATE_AFTER => {
                if let Some(c) = cur.as_mut() {
                    c.after = d.take(pm::HEAD).unwrap_or_default().to_vec();
                    let n = d.i32().unwrap_or(0).max(0) as usize;
                    for _ in 0..n.min(L::MAX_TOUCH) {
                        if let Some(tr) = d.take(L::PMTRACE_SIZE) {
                            c.touches.push(tr.to_vec());
                        }
                    }
                }
            }
            kind::CALL_END => {
                if let Some(c) = cur.take() {
                    if c.player != i32::MIN && c.before.len() == pm::HEAD && c.after.len() == pm::HEAD && c.cmd.len() == pm::CMD_SIZE {
                        let tags = classify(&c, prev.entry(c.player).or_default());
                        cov.calls += 1;
                        let st = cov.seg_stats.last_mut().unwrap();
                        let z = v3_at(&c.after, pm::H_ORIGIN)[2];
                        st.0 = st.0.min(z);
                        st.1 = st.1.max(z);
                        st.2 = st.2.max(hlen(v3_at(&c.after, pm::H_VELOCITY)));
                        st.3 += c.cmd[pm::C_MSEC] as u64;
                        st.4.insert(c.player);
                        let seg = cov.segments.last_mut().unwrap();
                        seg.1 += 1;
                        for tag in tags {
                            *cov.tags.entry(tag).or_default() += 1;
                            *seg.2.entry(tag).or_default() += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    cov
}

/// Callbacks ReGameDLL's movement code references (`grep pmove->` over `pm_shared/*.cpp`, 2026-12-07).
/// The others cannot be exercised by this game library, whatever the session does.
pub const REFERENCED_BY_REGAMEDLL: &[Fn] = &[
    Fn::InfoValueForKey,
    Fn::Particle,
    Fn::TestPlayerPosition,
    Fn::ConDPrintf,
    Fn::ConPrintf,
    Fn::SysFloatTime,
    Fn::StuckTouch,
    Fn::PointContents,
    Fn::HullPointContents,
    Fn::PlayerTrace,
    Fn::RandomLong,
    Fn::GetModelType,
    Fn::GetModelBounds,
    Fn::HullForBsp,
    Fn::TraceModel,
    Fn::ComLoadFile,
    Fn::ComFreeFile,
    Fn::Memfgets,
    Fn::PlaySound,
    Fn::TraceTexture,
];

pub fn fn_name(id: u16) -> &'static str {
    FNS.iter().find(|f| f.0 as u16 == id).map_or("?", |f| f.1)
}
