// SPDX-License-Identifier: GPL-3.0-or-later
//! Lag compensation (S4-R R3, review H3): while a network client's command runs, the other players are moved back to
//! where that client saw them, its latency plus its interpolation time ago, then put back (`SV_SetupMoveInterpolant`,
//! `SV_RestoreMoveInterpolant`, `sv_pmove.c:680-875`). The positions come from the frames the client was sent: the
//! newest frame sent before the rewound time and the one after it, interpolated between their send times.
//!
//! Translated from the C reference, with one intentional difference (D6, `docs/s4r-remediation.md` section 4): every
//! player the rewind moved is put back exactly where it was. C skips one moved by no more than `ON_EPSILON` (0.1 unit)
//! on every axis (`sv_pmove.c:859-860`), skips all of them when the moving client stopped being eligible during its
//! own command (`:847-848`), and skips a player whose own client stopped being spawned meanwhile (`:854-855`); each
//! leaves a player displaced for good. Kept from C: a player whose origin changed during the command (it is no longer
//! where the rewind put it, `:865`) is left where the game put it, and the game's `AllowLagCompensation` is asked
//! exactly when C asks it.

use csrs_game::{ClientId, EntityStore, Game, Record, Vec3};

use crate::{Cx, Engine};

/// `EF_NOINTERP` (`const.h:113`).
const EF_NOINTERP: i32 = 32;

/// `sv_interp_t`: one client's rewind state for the current command.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Interp {
    pub active: bool,
    pub moving: bool,
    pub firstframe: bool,
    pub nointerp: bool,
    pub oldpos: Vec3,
    pub newpos: Vec3,
    pub curpos: Vec3,
    pub finalpos: Vec3,
    pub mins: Vec3,
    pub maxs: Vec3,
}

/// The rewind state of the command running now (`svgame.interp`, `has_update`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Unlag {
    pub interp: Vec<Interp>,
    pub has_update: bool,
}

fn vec_eq(a: Vec3, b: Vec3) -> bool {
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2]
}

fn same_bits(a: Vec3, b: Vec3) -> bool {
    (0..3).all(|k| a[k].to_bits() == b[k].to_bits())
}

/// `SV_UnlagCheckTeleport` (`sv_pmove.c:670-678`).
fn teleported(old: Vec3, new: Vec3) -> bool {
    (0..3).any(|k| (old[k] - new[k]).abs() > 64.0)
}

impl<S: EntityStore> Engine<S> {
    /// `SV_CalcClientTime` (`sv_client.c:1135-1180`): the client's latency, the mean of the last `sv_unlagsamples`
    /// acknowledged frames' ping times (at most 16), or 0 when the last four spread over more than 0.2 s.
    pub(crate) fn calc_client_time(&self, ci: usize) -> f32 {
        let n = &self.clients[ci].net;
        let backup = self.update_backup();
        if n.frames.is_empty() {
            return 0.0;
        }
        let ring = |i: usize| &n.frames[n.incoming_acknowledged.wrapping_sub(i as u32) as usize & (backup - 1)];
        let backtrack = (self.cvars.float("sv_unlagsamples") as i32).max(1).min(backup.min(16) as i32) as usize;
        let (mut ping, mut count) = (0.0f32, 0);
        for i in 0..backtrack {
            let f = ring(i);
            if f.ping_time > 0.0 {
                ping += f.ping_time;
                count += 1;
            }
        }
        if count == 0 {
            return 0.0;
        }
        ping /= count as f32;
        let (mut minping, mut maxping) = (9999.0f32, -9999.0f32);
        for i in 0..backup.min(4) {
            let f = ring(i);
            if f.ping_time <= 0.0 {
                continue;
            }
            minping = minping.min(f.ping_time);
            maxping = maxping.max(f.ping_time);
        }
        if maxping < minping || (maxping - minping).abs() <= 0.2 {
            ping
        } else {
            0.0
        }
    }

    /// `SV_GetTrueOrigin` (`sv_pmove.c:156-166`): where a rewound player really is, for the moving client's own
    /// movement (it collides with the players where they are, not where it saw them). `None`: not rewound.
    pub(crate) fn true_origin(&self, i: usize) -> Option<Vec3> {
        let l = self.unlag.interp.get(i.checked_sub(1)?)?;
        (l.active && l.moving).then_some(l.oldpos)
    }

    /// `SV_GetTrueMinMax` (`sv_pmove.c:168-181`): the rewound player's real absolute box.
    pub(crate) fn true_min_max(&self, i: usize) -> Option<(Vec3, Vec3)> {
        let l = self.unlag.interp.get(i.checked_sub(1)?)?;
        (l.active && l.moving).then_some((l.mins, l.maxs))
    }
}

/// What [`rewind`] reads: the moving client, the players, and the frames it was sent.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The moving client's number (0-based).
    pub me: usize,
    /// Each client's player when the client is spawned: origin, absmin, absmax (`None`: not spawned).
    pub players: Vec<Option<[Vec3; 3]>>,
    /// `cl->latency`, `cl->lastcmd.lerp_msec`, `cl->next_messageinterval`.
    pub latency: f32,
    pub lerp_msec: i16,
    pub next_messageinterval: f64,
    pub realtime: f64,
    /// `sv_maxunlag` (a negative value is read as 0, as C resets the cvar to), `sv_unlagpush`.
    pub maxunlag: f32,
    pub unlagpush: f32,
    /// The frames sent, newest first (`cl->frames[outgoing_sequence - (i + 1)]`, `SV_UPDATE_BACKUP` of them): send
    /// time and the entity states sent.
    pub frames: Vec<(f64, Vec<crate::wire::StateFields>)>,
}

/// `SV_SetupMoveInterpolant` after its `SV_ShouldUnlagForPlayer` (`sv_pmove.c:698-833`): each client's rewind state,
/// with `moving` set and `curpos` the rewound origin for each player the rewind moves; `None` when nothing is rewound
/// (no frame old enough, or more than 1 s older than the rewound time).
pub fn rewind(s: &Scene) -> Option<Vec<Interp>> {
    let mut interp = vec![Interp::default(); s.players.len()];
    for (k, p) in s.players.iter().enumerate() {
        if let (Some([oldpos, mins, maxs]), false) = (p, k == s.me) {
            interp[k] = Interp { oldpos: *oldpos, mins: *mins, maxs: *maxs, active: true, ..Interp::default() };
        }
    }
    let mut latency = s.latency.min(1.5);
    if s.maxunlag != 0.0 {
        latency = latency.min(s.maxunlag.max(0.0));
    }
    let mut lerp_msec = f32::from(s.lerp_msec) * 0.001;
    if lerp_msec > 0.1 {
        lerp_msec = 0.1;
    }
    // `float < double`: compared and assigned in double, as C.
    if f64::from(lerp_msec) < s.next_messageinterval {
        lerp_msec = s.next_messageinterval as f32;
    }
    let mut finalpush = ((s.realtime - f64::from(latency) - f64::from(lerp_msec)) + f64::from(s.unlagpush)) as f32;
    if f64::from(finalpush) > s.realtime {
        finalpush = s.realtime as f32;
    }
    let maxclients = s.players.len() as i32;
    let (mut found, mut newer) = (None, None);
    for (i, (senttime, states)) in s.frames.iter().enumerate() {
        for st in states {
            if st.number < 1 || st.number > maxclients {
                continue;
            }
            let lerp = &mut interp[st.number as usize - 1];
            if lerp.nointerp {
                continue;
            }
            if st.health <= 0 || st.effects & EF_NOINTERP != 0 {
                lerp.nointerp = true;
            }
            if lerp.firstframe {
                if teleported(st.origin, lerp.finalpos) {
                    lerp.nointerp = true;
                }
            } else {
                lerp.firstframe = true;
            }
            lerp.finalpos = st.origin;
        }
        if f64::from(finalpush) > *senttime {
            found = Some(i);
            break;
        }
        newer = Some(i);
    }
    let fi = found.filter(|&fi| f64::from(finalpush) - s.frames[fi].0 <= 1.0)?;
    let frame = &s.frames[fi];
    let (frame2, lerp_frac) = match newer {
        None => (frame, 0.0f32),
        Some(ni) => {
            let f2 = &s.frames[ni];
            if f2.0 - frame.0 == 0.0 {
                (f2, 0.0)
            } else {
                let x = ((f64::from(finalpush) - frame.0) / (f2.0 - frame.0)) as f32;
                (f2, x.clamp(0.0, 1.0))
            }
        }
    };
    for st in &frame.1 {
        if st.number < 1 || st.number > maxclients {
            continue;
        }
        let k = st.number as usize - 1;
        let Some(player) = s.players[k].filter(|_| k != s.me) else { continue };
        let lerp = &mut interp[k];
        if !lerp.active || lerp.nointerp {
            continue;
        }
        let curpos = match frame2.1.iter().find(|t| t.number == st.number) {
            None => st.origin,
            Some(t) => {
                let d = [t.origin[0] - st.origin[0], t.origin[1] - st.origin[1], t.origin[2] - st.origin[2]];
                [st.origin[0] + lerp_frac * d[0], st.origin[1] + lerp_frac * d[1], st.origin[2] + lerp_frac * d[2]]
            }
        };
        lerp.curpos = curpos;
        lerp.newpos = curpos;
        lerp.moving = !vec_eq(curpos, player[0]);
    }
    Some(interp)
}

/// `SV_SetupMoveInterpolant` (`sv_pmove.c:680-834`), before a network client's `CmdStart`: [`rewind`] on the engine's
/// state, and each player it moves put where its client saw it (`SV_LinkEdict` without touches).
pub(crate) fn setup<S, G>(e: &mut Engine<S>, game: &mut G, c: ClientId)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let maxclients = usize::from(e.settings.max_clients);
    e.unlag = Unlag { interp: vec![Interp::default(); maxclients], has_update: false };
    if !crate::pmove::should_unlag(e, game, c) {
        return;
    }
    e.unlag.has_update = true;
    if e.cvars.float("sv_maxunlag") < 0.0 {
        e.cvars.set("sv_maxunlag", "0");
    }
    let me = usize::from(c.0);
    let players = (0..maxclients)
        .map(|k| {
            (e.clients[k].spawned() && e.in_use(k + 1)).then(|| {
                let r = e.rec(k + 1);
                [r.origin(), r.absmin(), r.absmax()]
            })
        })
        .collect();
    let cl = &e.clients[me];
    let backup = e.update_backup();
    let out = cl.net.outgoing_sequence;
    // The frames from the newest sent back, as far as the walk can go (all of them only when none is old enough).
    let frames = if cl.net.frames.len() < backup {
        Vec::new()
    } else {
        (0..backup)
            .map(|i| {
                let f = &cl.net.frames[out.wrapping_sub(i as u32 + 1) as usize & (backup - 1)];
                (f.senttime, f.entities.iter().map(|b| crate::wire::entity_fields(b)).collect())
            })
            .collect()
    };
    let scene = Scene {
        me,
        players,
        latency: cl.net.latency,
        lerp_msec: cl.lastcmd.lerp_msec,
        next_messageinterval: cl.net.next_messageinterval,
        realtime: e.realtime,
        maxunlag: e.cvars.float("sv_maxunlag"),
        unlagpush: e.cvars.float("sv_unlagpush"),
        frames,
    };
    let Some(interp) = rewind(&scene) else {
        e.unlag = Unlag { interp: vec![Interp::default(); maxclients], has_update: false };
        return;
    };
    for (k, l) in interp.iter().enumerate() {
        if l.moving {
            e.rec_mut(k + 1).set_origin(l.curpos);
            e.link_no_touch(k + 1);
        }
    }
    e.unlag.interp = interp;
}

/// `SV_RestoreMoveInterpolant` (`sv_pmove.c:836-875`), after the command's `CmdEnd`; every rewound player back
/// exactly where it was (D6, see the module notes).
pub(crate) fn restore<S, G>(e: &mut Engine<S>, game: &mut G, c: ClientId)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    if !e.unlag.has_update {
        e.unlag.has_update = true;
        return;
    }
    // Asked as C asks (the call log); the answer no longer decides whether players are put back (D6).
    crate::pmove::should_unlag(e, game, c);
    let me = usize::from(c.0);
    for k in 0..e.unlag.interp.len() {
        if k == me || !e.in_use(k + 1) {
            continue;
        }
        let l = &e.unlag.interp[k];
        if l.active && l.moving {
            e.move_diag.rewound += 1;
        }
        if let Some(o) = put_back(l, e.rec(k + 1).origin()) {
            let (want, mins, maxs) = (l.oldpos, l.mins, l.maxs);
            let o = if e.unlag_restore_fault { [o[0] + 0.125, o[1], o[2]] } else { o };
            e.rec_mut(k + 1).set_origin(o);
            e.link_no_touch(k + 1);
            e.move_diag.restored += 1;
            let r = e.rec(k + 1);
            if !same_bits(r.origin(), want) || !same_bits(r.absmin(), mins) || !same_bits(r.absmax(), maxs) {
                e.move_diag.mismatch += 1;
            }
        } else if l.active && l.moving {
            // The game moved the rewound player during the command: it stays where the game put it (as in C).
            e.move_diag.left += 1;
        }
    }
    e.unlag = Unlag { interp: Vec::new(), has_update: true };
}

/// Where a player is put back after the command, given its origin then: where it was before the rewind, if the
/// rewind moved it and the game has not moved it since (`sv_pmove.c:862-869`); exactly, at any distance (D6).
pub fn put_back(l: &Interp, now: Vec3) -> Option<Vec3> {
    (l.active && l.moving && vec_eq(l.curpos, now)).then_some(l.oldpos)
}
