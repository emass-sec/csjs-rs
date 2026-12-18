// SPDX-License-Identifier: GPL-3.0-or-later
//! Player commands: `SV_RunCmd` (`sv_pmove.c:878-1003`) with `SV_SetupPMove` (`:515-576`), the physent lists
//! (`SV_CopyEdictToPhysEnt`, `SV_AddLinksToPmove`, `SV_AddLaddersToPmove`, `:42-315`) and `SV_FinishPMove`
//! (`:578-640`).
//!
//! The movement itself is the game's (`Game::player_move`), on a native [`PlayerMoveState`]. Lag compensation
//! (`SV_GetTrueOrigin`, `SV_SetupMoveInterpolant`) is not in this slice: it only acts with lag compensation on and
//! a spawned client, which needs the network layer (5c).

use csrs_game::{ClientId, EntFlags, EntityStore, Game, MoveEnt, MoveType, PlayerMoveState, Record, Solid, UserCmd};
use csrs_world::consts::contents;
use csrs_world::studio::STUDIO_TRACE_HITBOX;
use csrs_world::{ModelRef, PhysEnt};

use crate::phys::{impact, player_run_think};
use crate::{is_null, trace_result, vec_ma, Cx, Engine};

/// `MAX_PHYSENTS`, `MAX_MOVEENTS` (`common/pm_defs.h`).
const MAX_PHYSENTS: usize = 600;
const MAX_MOVEENTS: usize = 64;

/// `SV_CheckGroupOp` (`server.h:709-721`).
pub(crate) fn group_op(op: i32, groupinfo: i32, mask: i32) -> bool {
    match op {
        0 => groupinfo & mask != 0,
        1 => groupinfo & mask == 0,
        _ => true,
    }
}

/// `SV_CopyEdictToPhysEnt`: `None` where the entity has no model (the C returns false and the slot is reused).
fn physent<S: EntityStore>(e: &Engine<S>, i: usize) -> Option<MoveEnt> {
    let model = e.model_of(i)?;
    let r = e.rec(i);
    let mut pe = PhysEnt { origin: r.origin(), angles: r.angles(), ..PhysEnt::default() };
    // A rewound player collides with the moving client where it really is (`SV_GetTrueOrigin`, `sv_pmove.c:53-56`).
    if r.flags().contains(EntFlags::CLIENT) {
        if let Some(o) = e.true_origin(i) {
            pe.origin = o;
        }
    }
    let studio = match model {
        ModelRef::Studio(s) => Some(s),
        _ => None,
    };
    match r.solid() {
        Solid::NOT | Solid::BSP => pe.model = Some(model),
        Solid::BBOX => {
            pe.studio = studio.filter(|s| s.flags & STUDIO_TRACE_HITBOX != 0);
            (pe.mins, pe.maxs) = (r.mins(), r.maxs());
        }
        Solid::CUSTOM => {
            pe.model = matches!(model, ModelRef::Brush(_)).then_some(model);
            pe.studio = studio;
            (pe.mins, pe.maxs) = (r.mins(), r.maxs());
        }
        _ => {
            pe.studio = studio;
            (pe.mins, pe.maxs) = (r.mins(), r.maxs());
        }
    }
    pe.solid = r.solid().0;
    pe.rendermode = r.rendermode();
    pe.skin = r.skin();
    pe.frame = r.frame();
    pe.sequence = r.sequence();
    pe.controller = r.controller();
    pe.blending = r.blending();
    let player = if r.flags().contains(EntFlags::CLIENT) { i as i32 } else { 0 };
    Some(MoveEnt {
        entity: Some(e.id_of(i)),
        info: i as i32,
        player,
        collision: pe,
        movetype: r.movetype().0,
        takedamage: r.takedamage() as i32,
        team: r.team(),
        classnumber: r.playerclass(),
        iuser: r.iuser(),
        fuser: r.fuser(),
        vuser: r.vuser(),
    })
}

fn bounds_intersect(a0: [f32; 3], a1: [f32; 3], b0: [f32; 3], b1: [f32; 3]) -> bool {
    csrs_world::math::bounds_intersect(a0, a1, b0, b1)
}

/// `SV_AddLinksToPmove`. `unlag` counts the game's `AllowLagCompensation` questions C asks on the way
/// ([`should_unlag`]): one for each client edict copied into either list (`SV_CopyEdictToPhysEnt` → `SV_GetTrueOrigin`,
/// `sv_pmove.c:53-56`), and one for each network client checked against the move's box (`SV_GetTrueMinMax`, `:238-245`).
fn add_links<S: EntityStore>(e: &Engine<S>, st: &mut PlayerMoveState, pl: usize, node: usize, lo: [f32; 3], hi: [f32; 3], unlag: &mut usize) {
    let Some(w) = e.world.as_ref() else { return };
    let n = &w.area.nodes[node];
    let pl_group = e.rec(pl).groupinfo();
    for &c in &n.lists[csrs_world::area::List::Solid as usize] {
        let c = c as usize;
        if !e.in_use(c) {
            continue;
        }
        let r = e.rec(c);
        if r.groupinfo() != 0 && !group_op(w.groupop, r.groupinfo(), pl_group) {
            continue;
        }
        let owner_is_player = r.owner().and_then(|o| e.resolve(o)) == Some(pl);
        if owner_is_player || r.solid() == Solid::TRIGGER {
            continue;
        }
        let client = r.flags().contains(EntFlags::CLIENT);
        if st.visents.len() < MAX_PHYSENTS {
            if let Some(pe) = physent(e, c) {
                st.visents.push(pe);
                *unlag += usize::from(client);
            }
        }
        if r.solid() == Solid::NOT && (r.skin() == contents::NONE || r.modelindex().0 == 0) {
            continue;
        }
        if r.flags().contains(EntFlags::MONSTERCLIP) && r.solid() == Solid::BSP {
            continue;
        }
        if c == pl {
            continue;
        }
        if r.movetype() != MoveType::PUSH && ((r.flags().intersects(EntFlags::CLIENT | EntFlags::FAKECLIENT) && r.health() <= 0.0) || r.deadflag() == 2) {
            continue;
        }
        if is_null(r.size()) {
            continue;
        }
        // `sv.current_client` is always set here: the moving client.
        *unlag += usize::from(client && !r.flags().contains(EntFlags::FAKECLIENT));
        // A rewound network client's real box (`SV_GetTrueMinMax`, `sv_pmove.c:238-245`).
        let (absmin, absmax) = if client && !r.flags().contains(EntFlags::FAKECLIENT) { e.true_min_max(c).unwrap_or((r.absmin(), r.absmax())) } else { (r.absmin(), r.absmax()) };
        if !bounds_intersect(lo, hi, absmin, absmax) {
            continue;
        }
        if st.physents.len() < MAX_PHYSENTS {
            if let Some(pe) = physent(e, c) {
                st.physents.push(pe);
                *unlag += usize::from(client);
            }
        }
    }
    if n.axis == -1 {
        return;
    }
    let (a, dist, ch) = (n.axis as usize, n.dist, n.children);
    if hi[a] > dist {
        add_links(e, st, pl, ch[0], lo, hi, unlag);
    }
    if lo[a] < dist {
        add_links(e, st, pl, ch[1], lo, hi, unlag);
    }
}

/// `SV_AddLaddersToPmove`. Returns false when the list is full (the C returns from the whole walk... of this
/// node only; the caller's recursion goes on, which the `bool` reproduces by stopping this node's list).
fn add_ladders<S: EntityStore>(e: &Engine<S>, st: &mut PlayerMoveState, node: usize, lo: [f32; 3], hi: [f32; 3]) {
    let Some(w) = e.world.as_ref() else { return };
    let n = &w.area.nodes[node];
    for &c in &n.lists[csrs_world::area::List::Solid as usize] {
        let c = c as usize;
        if !e.in_use(c) {
            continue;
        }
        let r = e.rec(c);
        if r.solid() != Solid::NOT || r.skin() != contents::LADDER {
            continue;
        }
        if !matches!(e.model_of(c), Some(ModelRef::Brush(_))) {
            continue;
        }
        if !bounds_intersect(lo, hi, r.absmin(), r.absmax()) {
            continue;
        }
        if st.moveents.len() == MAX_MOVEENTS {
            return;
        }
        if let Some(pe) = physent(e, c) {
            st.moveents.push(pe);
        }
    }
    if n.axis == -1 {
        return;
    }
    let (a, dist, ch) = (n.axis as usize, n.dist, n.children);
    if hi[a] > dist {
        add_ladders(e, st, ch[0], lo, hi);
    }
    if lo[a] < dist {
        add_ladders(e, st, ch[1], lo, hi);
    }
}

/// `SV_SetupPMove`.
/// `SV_SetupPMove`'s fields read from the player's edict (`sv_pmove.c`), everything except the command, the clock,
/// the entity lists and the hulls. Public so that oracles can apply the engine's exact rules to recorded state.
pub fn setup_from_record<R: Record + ?Sized>(r: &R, st: &mut PlayerMoveState, multiplayer: bool, last_onground: i32, maxspeed: f32) {
    st.multiplayer = multiplayer;
    st.origin = r.origin();
    st.angles = r.v_angle();
    st.oldangles = r.v_angle();
    st.velocity = r.velocity();
    st.basevelocity = r.basevelocity();
    st.view_ofs = r.view_ofs();
    st.movedir = r.movedir();
    st.duck_time = r.duck_time() as f32;
    st.in_duck = r.in_duck();
    st.usehull = i32::from(r.flags().contains(EntFlags::DUCKING));
    st.time_step_sound = r.time_step_sound();
    st.step_left = r.step_left();
    st.fall_velocity = r.fall_velocity();
    st.swim_time = r.swim_time() as f32;
    st.punchangle = r.punchangle();
    st.effects = r.effects();
    st.flags = r.flags().0;
    st.gravity = r.gravity();
    st.friction = r.friction();
    st.oldbuttons = r.oldbuttons();
    st.waterjumptime = r.teleport_time();
    st.dead = r.health() <= 0.0;
    st.deadflag = r.deadflag();
    st.spectator = 0;
    st.movetype = r.movetype().0;
    // Single player keeps `onground` from the last command (the C leaves the field as it was).
    st.onground = if multiplayer { -1 } else { last_onground };
    st.waterlevel = r.waterlevel();
    st.watertype = r.watertype();
    st.maxspeed = maxspeed;
    st.clientmaxspeed = r.maxspeed();
    st.iuser = r.iuser();
    st.fuser = r.fuser();
    st.vuser = r.vuser();
}

/// `SV_SetupPMove`, with the number of `AllowLagCompensation` questions C asks while building the lists.
fn setup<S: EntityStore>(e: &Engine<S>, c: ClientId, cmd: &UserCmd) -> (PlayerMoveState, usize) {
    let i = c.entity_index() as usize;
    let cl = &e.clients[usize::from(c.0)];
    let r = e.rec(i);
    let multiplayer = e.settings.max_clients > 1;
    let mut st = PlayerMoveState {
        frametime: f32::from(cmd.msec) * 0.001,
        player_index: i as i32 - 1,
        server: true,
        time: (cl.timebase * 1000.0) as f32,
        cmd: *cmd,
        runfuncs: true,
        physinfo: cl.physinfo.clone(),
        hulls: e.hulls,
        movevars: e.settings.movevars,
        ..PlayerMoveState::default()
    };
    setup_from_record(r, &mut st, multiplayer, e.last_onground, e.settings.movevars.maxspeed);
    let o = r.origin();
    let lo = [o[0] - 256.0, o[1] - 256.0, o[2] - 256.0];
    let hi = [o[0] + 256.0, o[1] + 256.0, o[2] + 256.0];
    if let Some(world) = physent(e, 0) {
        st.physents.push(world.clone());
        st.visents.push(world);
    }
    let mut unlag = 0;
    add_links(e, &mut st, i, 0, lo, hi, &mut unlag);
    add_ladders(e, &mut st, 0, lo, hi);
    (st, unlag)
}

/// `SV_ShouldUnlagForPlayer` (`sv_pmove.c:136-154`) for the moving client `c`: never in single player; otherwise the
/// game is asked (`AllowLagCompensation`), then `sv_unlag`, the client's `cl_lc` and its state decide whether the other
/// players are rewound to where this client saw them ([`crate::unlag`], S4-R R3). Bots never ask for it (no `cl_lc`).
pub(crate) fn should_unlag<S, G>(e: &mut Engine<S>, game: &mut G, c: ClientId) -> bool
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    if e.settings.max_clients <= 1 {
        return false;
    }
    let allow = e.event(game, "dll.AllowLagCompensation", None, |g, cx| g.allow_lag_compensation(cx));
    let cl = &e.clients[usize::from(c.0)];
    allow && e.cvars.float("sv_unlag") != 0.0 && cl.net.lag_compensation && cl.spawned()
}

/// `SV_FinishPMove`'s writes to the player's edict, except the ground entity's handle and the hull size (which need
/// the engine's slots and hulls). Public for the same reason as [`setup_from_record`].
pub fn finish_to_record<R: Record + ?Sized>(r: &mut R, st: &PlayerMoveState) {
    r.set_teleport_time(st.waterjumptime);
    r.set_origin(st.origin);
    r.set_view_ofs(st.view_ofs);
    r.set_velocity(st.velocity);
    r.set_basevelocity(st.basevelocity);
    r.set_punchangle(st.punchangle);
    r.set_movedir(st.movedir);
    r.set_time_step_sound(st.time_step_sound);
    r.set_fall_velocity(st.fall_velocity);
    r.set_oldbuttons(i32::from(st.cmd.buttons));
    r.set_waterlevel(st.waterlevel);
    r.set_watertype(st.watertype);
    r.set_maxspeed(st.clientmaxspeed);
    // The C field is an int written from a float: truncation, as the C conversion.
    r.set_duck_time(st.duck_time as i32);
    r.set_swim_time(st.swim_time as i32);
    r.set_step_left(st.step_left);
    r.set_movetype(MoveType(st.movetype));
    r.set_friction(st.friction);
    r.set_deadflag(st.deadflag);
    r.set_effects(st.effects);
    r.set_in_duck(st.in_duck);
    r.set_flags(EntFlags(st.flags));
    r.set_iuser(st.iuser);
    r.set_fuser(st.fuser);
    r.set_vuser(st.vuser);
    if st.onground == -1 {
        r.set_flags(r.flags().without(EntFlags::ONGROUND));
    } else if st.onground >= 0 && (st.onground as usize) < st.physents.len() {
        r.set_flags(r.flags().with(EntFlags::ONGROUND));
    }
    if r.fixangle() == 0 {
        let a = st.angles;
        r.set_v_angle(a);
        r.set_angles([-(a[0] / 3.0), a[1], a[2]]);
    }
}

/// `SV_FinishPMove`.
fn finish<S: EntityStore>(e: &mut Engine<S>, i: usize, st: &PlayerMoveState) {
    let ground = (st.onground >= 0).then(|| st.physents.get(st.onground as usize)).flatten().map(|p| p.info as usize);
    let ground_id = ground.and_then(|g| e.entity_at(g as u16));
    let r = e.rec_mut(i);
    finish_to_record(r, st);
    if st.onground >= 0 && (st.onground as usize) < st.physents.len() {
        r.set_groundentity(ground_id);
    }
    let h = st.usehull.clamp(0, 3) as usize;
    let (mins, maxs) = (e.hulls.mins[h], e.hulls.maxs[h]);
    crate::cx::set_min_max_size(e, i, mins, maxs, false);
    e.last_onground = st.onground;
}

/// `SV_RunCmd`.
pub(crate) fn run_cmd<S, G>(e: &mut Engine<S>, game: &mut G, c: ClientId, cmd: &UserCmd, seed: u32)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let i = c.entity_index() as usize;
    if !e.clients.get(usize::from(c.0)).is_some_and(|cl| cl.active) || !e.in_use(i) {
        return;
    }
    // The speed-hack gate (`sv_pmove.c:891-906`): a refused command only adds to the client's command clock.
    let realtime = e.realtime;
    let cl = &mut e.clients[usize::from(c.0)];
    let report = !cl.fake;
    if !cl.cmd_clock.admit(cmd.msec, realtime, report) {
        e.move_diag.refused += 1;
        return;
    }
    if cmd.msec > 50 {
        let half = UserCmd { msec: cmd.msec / 2, ..*cmd };
        run_cmd(e, game, c, &half, seed);
        let second = UserCmd { impulse: 0, ..half };
        run_cmd(e, game, c, &second, seed);
        return;
    }
    // Lag compensation for a network client (`sv_pmove.c:923-924`, `:999-1002`): the other players rewound for the
    // command and put back after it, however it ends.
    let fake = e.clients[usize::from(c.0)].fake;
    if !fake {
        crate::unlag::setup(e, game, c);
    }
    e.move_diag.ran += 1;
    run_moved(e, game, c, cmd, seed);
    if !fake {
        crate::unlag::restore(e, game, c);
    }
}

/// `SV_RunCmd` from `CmdStart` to `CmdEnd` (`sv_pmove.c:926-997`).
fn run_moved<S, G>(e: &mut Engine<S>, game: &mut G, c: ClientId, cmd: &UserCmd, seed: u32)
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let i = c.entity_index() as usize;
    e.event(game, "dll.CmdStart", Some(i), |g, cx| g.cmd_start(cx, c, cmd, seed));
    if !e.in_use(i) {
        return;
    }
    let ft = f64::from(cmd.msec) / 1000.0;
    let timebase = {
        let cl = &mut e.clients[usize::from(c.0)];
        cl.timebase += ft;
        cl.cmd_clock.cmdtime += ft;
        cl.timebase
    };
    // PM_CheckMovingGround (`sv_pmove.c:494-512`).
    crate::phys::update_base_velocity(e, i);
    let r = e.rec_mut(i);
    if !r.flags().contains(EntFlags::BASEVELOCITY) {
        r.set_velocity(vec_ma(r.velocity(), 1.0 + (ft as f32 * 0.5), r.basevelocity()));
        r.set_basevelocity([0.0; 3]);
    }
    r.set_flags(r.flags().without(EntFlags::BASEVELOCITY));
    if r.fixangle() == 0 {
        r.set_v_angle(cmd.viewangles);
    }
    r.set_clbasevelocity([0.0; 3]);
    r.set_button(i32::from(cmd.buttons));
    r.set_light_level(i32::from(cmd.lightlevel));
    if cmd.impulse != 0 {
        r.set_impulse(i32::from(cmd.impulse));
    }
    e.globals_time = timebase;
    e.event(game, "dll.PlayerPreThink", Some(i), |g, cx| g.pre_think(cx, c));
    if !e.in_use(i) || !player_run_think(e, game, i, ft, timebase) {
        return;
    }
    let r = e.rec_mut(i);
    if !is_null(r.basevelocity()) {
        r.set_clbasevelocity(r.basevelocity());
    }
    let (mut st, questions) = setup(e, c, cmd);
    // The true positions were already used (`SV_GetTrueOrigin`/`SV_GetTrueMinMax` ask before using them).
    // shortcut: the answers are ignored, right for ReGameDLL (always 1, `client.cpp:5461`); a game whose answer changes
    // within a command would need the lists built after asking.
    for _ in 0..questions {
        should_unlag(e, game, c);
    }
    e.event(game, "dll.PM_Move", Some(i), |g, cx| g.player_move(cx, c, &mut st));
    if !e.in_use(i) {
        return;
    }
    finish(e, i, &st);
    if e.rec(i).solid() != Solid::NOT {
        e.link_touch(game, i);
        if e.in_use(i) {
            let oldvel = e.rec(i).velocity();
            for t in &st.touches {
                let Some(touch) = st.physents.get(t.ent as usize).map(|p| p.info as usize) else { continue };
                if !e.in_use(i) {
                    break;
                }
                e.rec_mut(i).set_velocity(t.deltavelocity);
                // PM_ConvertTrace: the movement trace with the touched edict.
                let mut tr = t.trace;
                tr.ent = Some(touch as u32);
                let tr = trace_result(e, &tr);
                impact(e, game, touch, i, &tr);
            }
            if e.in_use(i) {
                e.rec_mut(i).set_velocity(oldvel);
            }
        }
    }
    // The movement code's sounds (`pfnPlaySound`, `sv_pmove.c:386-394`): started with `SND_FILTER_CLIENT`, so the
    // moving client, which predicts them, is not sent its own.
    let ent = e.id_of(i);
    for s in std::mem::take(&mut e.move_sounds) {
        e.start_sound(crate::SoundEvent { ent, channel: s.channel, sample: s.sample, volume: s.volume, attenuation: s.attenuation, flags: s.flags, pitch: s.pitch }, Some(c));
    }
    e.globals_time = timebase;
    e.globals_frametime = ft;
    if !e.in_use(i) {
        return;
    }
    e.event(game, "dll.PlayerPostThink", Some(i), |g, cx| g.post_think(cx, c));
    if e.in_use(i) {
        e.event(game, "dll.CmdEnd", Some(i), |g, cx| g.cmd_end(cx, c));
    }
}
