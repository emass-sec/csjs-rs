// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine side of the movement-coverage director (see `director.rs`). Active only when
//! `CSRS_SPY_SCENARIO` names a scenario file; otherwise every function here returns at once.
//!
//! Fake players join through the game's normal path (engine `pfnCreateFakeClient`, then the game's
//! `ClientConnect`, `ClientPutInServer`, and the `jointeam`/`joinclass` client commands) and move by
//! `pfnRunPlayerMove`, called from `StartFrame` as ReGameDLL's own bots do (`game_shared/bot/bot.cpp`,
//! `CBot::ExecuteCommand`). Client commands of fake players are given to the game by answering its
//! `Cmd_Argv`/`Cmd_Args`/`Cmd_Argc` calls from here for the duration of the call.
#![allow(clippy::missing_safety_doc)]

use core::ffi::{c_char, c_int, c_void};
use std::ffi::CString;
use std::sync::Mutex;

use crate::director::{self, place_candidates, Input, Place, Scenario, Target, Verb};
use crate::ffi::{dll_fn, orig, server_print};

const E_FIND_BY_STRING: usize = 14;
const E_SET_ORIGIN: usize = 28;
const E_TRACE_HULL: usize = 34;
const E_SERVER_COMMAND: usize = 39;
const E_INDEX_OF_EDICT: usize = 71;
const E_CMD_ARGS: usize = 82;
const E_CMD_ARGV: usize = 83;
const E_CMD_ARGC: usize = 84;
const E_CREATE_FAKE: usize = 103;
const E_RUN_PLAYER_MOVE: usize = 104;
const D_USE: usize = 3;
const D_CLIENT_CONNECT: usize = 15;
const D_CLIENT_KILL: usize = 17;
const D_PUT_IN_SERVER: usize = 18;

// i386 layouts, measured by `layout/run.sh`.
const EDICT_V: usize = 128;
const V_ORIGIN: usize = 8;
const V_VELOCITY: usize = 32;
const V_BASEVELOCITY: usize = 44;
const V_ANGLES: usize = 80;
const V_MOVETYPE: usize = 264;
const V_HEALTH: usize = 352;
const V_FLAGS: usize = 420;
const V_ABSMIN: usize = 196;
const V_ABSMAX: usize = 208;
const TR_ALLSOLID: usize = 0;
const TR_STARTSOLID: usize = 4;
const TR_ENDPOS: usize = 20;
const TR_SIZE: usize = 56;
const G_FRAMETIME: usize = 4;
const FL_ONGROUND: i32 = 1 << 9;
const FL_FROZEN: i32 = 1 << 12;
const FL_BASEVELOCITY: i32 = 1 << 22;
const MOVETYPE_WALK: i32 = 3;
const HULL_HUMAN: c_int = 1;

/// Seconds after map start before players are created, and the limit for them to spawn and land.
const JOIN_AT: f32 = 2.0;
const SETTLE_FOR: f32 = 1.0;
const JOIN_DELAY: f32 = 0.5;
const SETTLE_LIMIT: f32 = 20.0;
/// The longest the director waits for a queued `changelevel`, in seconds of the old map (the engine refuses one before
/// frame 15, `SV_QueueChangeLevel`, and prints why).
const LEVEL_LIMIT: f32 = 30.0;

struct Player {
    name: String,
    ed: usize,
    input: Input,
    home: [f32; 3],
    home_yaw: f32,
    base: [f32; 3],
    msec_frac: f32,
}

#[derive(PartialEq)]
enum Phase {
    WaitMap,
    /// `joined`: the team and class commands were sent. They wait `JOIN_DELAY` after ClientPutInServer, as the
    /// game's joining state machine (`CBasePlayer::JoiningThink`) must first leave its first state, as for a real client.
    Settling { since: f32, steady: Option<f32>, joined: bool },
    Running { t0: f32 },
    /// A `changelevel` was queued at scenario time `t` (S4 task 6c). The game's clock restarts on the new map
    /// (`sv.time` is set to 1.0 at activation); the first frame with an earlier time than `last` is the new map's.
    /// `waited`: seconds of the old map's frames since the command, for the time limit.
    Level { t: f32, map: String, last: f32, waited: f32 },
    Done,
}

struct Director {
    sc: Scenario,
    next: usize,
    phase: Phase,
    players: Vec<Player>,
}

static DIRECTOR: Mutex<Option<Option<Director>>> = Mutex::new(None);
/// Arguments of a fake client command while the game handles it: (argv, args).
static FAKE: Mutex<Option<(Vec<CString>, CString)>> = Mutex::new(None);

// ---- Cmd_Argv / Cmd_Args / Cmd_Argc: answered here during a fake client command -----------------

pub unsafe extern "C" fn h_cmd_argv(i: c_int) -> *const c_char {
    crate::ffi::count(E_CMD_ARGV);
    let r = argv_uncounted(i);
    crate::ffi_calllog::cmd(E_CMD_ARGV, Some(i), r, None);
    r
}

pub unsafe fn argv_uncounted(i: c_int) -> *const c_char {
    if let Ok(g) = FAKE.lock() {
        if let Some((argv, _)) = g.as_ref() {
            return argv.get(i as usize).map_or(c"".as_ptr(), |s| s.as_ptr());
        }
    }
    orig::<extern "C" fn(c_int) -> *const c_char>(E_CMD_ARGV)(i)
}

pub unsafe extern "C" fn h_cmd_args() -> *const c_char {
    crate::ffi::count(E_CMD_ARGS);
    let r = args_uncounted();
    crate::ffi_calllog::cmd(E_CMD_ARGS, None, r, None);
    r
}

pub unsafe fn args_uncounted() -> *const c_char {
    if let Ok(g) = FAKE.lock() {
        if let Some((_, args)) = g.as_ref() {
            return args.as_ptr();
        }
    }
    orig::<extern "C" fn() -> *const c_char>(E_CMD_ARGS)()
}

pub unsafe extern "C" fn h_cmd_argc() -> c_int {
    crate::ffi::count(E_CMD_ARGC);
    let fake = FAKE.lock().ok().and_then(|g| g.as_ref().map(|(argv, _)| argv.len() as c_int));
    let r = fake.unwrap_or_else(|| orig::<extern "C" fn() -> c_int>(E_CMD_ARGC)());
    crate::ffi_calllog::cmd(E_CMD_ARGC, None, core::ptr::null(), Some(r));
    r
}

/// Runs the game's ClientCommand for `ed` with `words` as the command line. The spy's own
/// ClientCommand wrapper records it like any other (format v2 CLIENT_COMMAND).
unsafe fn fake_command(ed: usize, words: &[&str]) {
    let argv: Vec<CString> = words.iter().map(|w| CString::new(*w).unwrap_or_default()).collect();
    let args = CString::new(words[1..].join(" ")).unwrap_or_default();
    *FAKE.lock().unwrap() = Some((argv, args));
    // Through the wrapped table entry, so the command is recorded.
    crate::ffi_calllog::spy_call("cmd", |j| { j.s("line", Some(words.join(" ").as_bytes())); }, || crate::ffi::h_client_command_pub(ed as *mut c_void));
    *FAKE.lock().unwrap() = None;
}

// ---- entity access ------------------------------------------------------------------------------

unsafe fn v<T: Copy>(ed: usize, off: usize) -> T {
    core::ptr::read_unaligned((ed + EDICT_V + off) as *const T)
}
unsafe fn set_v<T: Copy>(ed: usize, off: usize, val: T) {
    core::ptr::write_unaligned((ed + EDICT_V + off) as *mut T, val)
}

unsafe fn find(class: &str, n: u32) -> Option<usize> {
    let find: extern "C" fn(usize, *const c_char, *const c_char) -> usize = orig(E_FIND_BY_STRING);
    let index: extern "C" fn(usize) -> c_int = orig(E_INDEX_OF_EDICT);
    let (field, value) = match class.strip_prefix('@') {
        Some(name) => (c"targetname", CString::new(name).ok()?),
        None => (c"classname", CString::new(class).ok()?),
    };
    let mut ed = 0usize;
    for _ in 0..=n {
        ed = find(ed, field.as_ptr(), value.as_ptr());
        if ed == 0 || index(ed) == 0 {
            return None;
        }
    }
    Some(ed)
}

/// Hull trace from `a` to `b` with the standing player hull: (all solid, start solid, end position).
unsafe fn trace(a: [f32; 3], b: [f32; 3], no_monsters: bool, skip: usize) -> (bool, bool, [f32; 3]) {
    let f: extern "C" fn(*const f32, *const f32, c_int, c_int, usize, *mut u8) = orig(E_TRACE_HULL);
    let mut tr = [0u8; TR_SIZE];
    f(a.as_ptr(), b.as_ptr(), no_monsters as c_int, HULL_HUMAN, skip, tr.as_mut_ptr());
    let rd = |o: usize| core::ptr::read_unaligned(tr.as_ptr().add(o) as *const i32);
    let end: [f32; 3] = core::ptr::read_unaligned(tr.as_ptr().add(TR_ENDPOS) as *const [f32; 3]);
    (rd(TR_ALLSOLID) != 0, rd(TR_STARTSOLID) != 0, end)
}

unsafe fn index_of(ed: usize) -> c_int {
    orig::<extern "C" fn(usize) -> c_int>(E_INDEX_OF_EDICT)(ed)
}

fn fmt3(p: [f32; 3]) -> String {
    format!("({:.1} {:.1} {:.1})", p[0], p[1], p[2])
}

// ---- the director -------------------------------------------------------------------------------

fn load() -> Option<Director> {
    let path = std::env::var("CSRS_SPY_SCENARIO").ok()?;
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            server_print(&format!("director: cannot read {path}: {e}"));
            return None;
        }
    };
    match director::parse(&text) {
        Ok(sc) => {
            server_print(&format!("director: {} players, {} steps from {path}", sc.players.len(), sc.steps.len()));
            Some(Director { sc, next: 0, phase: Phase::WaitMap, players: Vec::new() })
        }
        Err(e) => {
            server_print(&format!("director: {path}: {e}"));
            None
        }
    }
}

/// Called after the game's StartFrame.
pub unsafe fn frame(now: f32, globals: *const f32) {
    let mut g = match DIRECTOR.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    let d = g.get_or_insert_with(load);
    let Some(d) = d.as_mut() else { return };
    let frametime = if globals.is_null() { 0.0 } else { *((globals as *const u8).add(G_FRAMETIME) as *const f32) };
    match d.phase {
        Phase::WaitMap => {
            if now >= JOIN_AT {
                join(d);
                d.phase = Phase::Settling { since: now, steady: None, joined: false };
            }
        }
        Phase::Settling { since, steady, joined } => {
            // Keep the spawn's facing (the game sets `angles` on spawn) until the scenario starts.
            for p in &mut d.players {
                p.input.yaw = v::<[f32; 3]>(p.ed, V_ANGLES)[1];
            }
            run_all(d, frametime);
            let joined = joined || {
                if now - since >= JOIN_DELAY {
                    for (p, (_, team)) in d.players.iter().zip(d.sc.players.iter()) {
                        fake_command(p.ed, &["jointeam", &team.to_string()]);
                        fake_command(p.ed, &["joinclass", "1"]);
                    }
                    true
                } else {
                    false
                }
            };
            let ok = d.players.iter().all(|p| {
                let flags: i32 = v(p.ed, V_FLAGS);
                v::<f32>(p.ed, V_HEALTH) > 0.0 && v::<i32>(p.ed, V_MOVETYPE) == MOVETYPE_WALK && flags & FL_ONGROUND != 0 && flags & FL_FROZEN == 0
            });
            let ok = ok && joined;
            let steady = if ok { Some(steady.unwrap_or(now)) } else { None };
            if steady.is_some_and(|s| now - s >= SETTLE_FOR) {
                for p in &mut d.players {
                    p.home = v(p.ed, V_ORIGIN);
                    p.home_yaw = v::<[f32; 3]>(p.ed, V_ANGLES)[1];
                    p.input.yaw = p.home_yaw;
                    server_print(&format!("director: {} ready at {} yaw {:.0}", p.name, fmt3(p.home), p.home_yaw));
                }
                crate::ffi_pm::mark(now, "director start");
                crate::ffi_calllog::mark(now, "director start");
                d.phase = Phase::Running { t0: now };
            } else if now - since > SETTLE_LIMIT {
                for p in &d.players {
                    let o: [f32; 3] = v(p.ed, V_ORIGIN);
                    server_print(&format!(
                        "director: {} not ready: health {} movetype {} flags {:#x} at {}",
                        p.name,
                        v::<f32>(p.ed, V_HEALTH),
                        v::<i32>(p.ed, V_MOVETYPE),
                        v::<i32>(p.ed, V_FLAGS),
                        fmt3(o)
                    ));
                }
                finish(d, now, "players did not spawn");
            } else {
                d.phase = Phase::Settling { since, steady, joined };
            }
        }
        Phase::Running { t0 } => {
            while d.next < d.sc.steps.len() && d.sc.steps[d.next].t <= now - t0 {
                let step = d.sc.steps[d.next].clone();
                d.next += 1;
                // The step itself and what the game does in response, as one spy call in the call log.
                crate::ffi_calllog::spy_call(
                    "step",
                    |j| {
                        j.s("player", step.player.as_deref().map(str::as_bytes)).s("verb", Some(format!("{:?}", step.verb).as_bytes()));
                    },
                    || apply(d, now, step.player.as_deref(), &step.verb),
                );
                if d.phase == Phase::Done {
                    return;
                }
                if let Verb::ChangeLevel(map) = &step.verb {
                    d.phase = Phase::Level { t: step.t, map: map.clone(), last: now, waited: 0.0 };
                    return;
                }
            }
            run_all(d, frametime);
        }
        Phase::Level { t, ref map, last, waited } => {
            if now < last {
                // The new map's first frame after its activation.
                let map = map.clone();
                server_print(&format!("director: level {map} started at {now}; scenario time {t}"));
                crate::ffi_pm::mark(now, &format!("level {map}"));
                crate::ffi_calllog::mark(now, &format!("level {map}"));
                d.phase = Phase::Running { t0: now - t };
            } else if waited > LEVEL_LIMIT {
                let map = map.clone();
                finish(d, now, &format!("changelevel {map} did not happen"));
            } else {
                d.phase = Phase::Level { t, map: map.clone(), last: now, waited: waited + (now - last) };
            }
        }
        Phase::Done => {}
    }
}

unsafe fn join(d: &mut Director) {
    let create: extern "C" fn(*const c_char) -> usize = orig(E_CREATE_FAKE);
    let connect: extern "C" fn(usize, *const c_char, *const c_char, *mut c_char) -> c_int = dll_fn(D_CLIENT_CONNECT);
    let put: extern "C" fn(usize) = dll_fn(D_PUT_IN_SERVER);
    for (name, team) in d.sc.players.clone() {
        let cname = CString::new(name.clone()).unwrap_or_default();
        // As ReGameDLL's bots join: the engine creates the client, the game is told it connected and is in.
        let joined = crate::ffi_calllog::spy_call("join", |j| { j.s("name", Some(name.as_bytes())); }, || {
            let ed = create(cname.as_ptr());
            if ed == 0 {
                return None;
            }
            let mut reject = [0 as c_char; 128];
            let ok = connect(ed, cname.as_ptr(), c"127.0.0.1".as_ptr(), reject.as_mut_ptr());
            put(ed);
            Some((ed, ok))
        });
        let Some((ed, ok)) = joined else {
            server_print(&format!("director: pfnCreateFakeClient({name}) failed"));
            continue;
        };
        server_print(&format!("director: {name} created (ClientConnect {ok}), team {team} after the join delay"));
        d.players.push(Player { name, ed, input: Input::default(), home: [0.0; 3], home_yaw: 0.0, base: [0.0; 3], msec_frac: 0.0 });
    }
}

unsafe fn run_all(d: &mut Director, frametime: f32) {
    let run: extern "C" fn(usize, *const f32, f32, f32, f32, u16, u8, u8) = orig(E_RUN_PLAYER_MOVE);
    for p in &mut d.players {
        p.msec_frac += frametime * 1000.0;
        // Whole 10 ms commands, at most 25 per frame (a stalled frame is not replayed in full).
        let mut n = 0;
        while p.msec_frac >= director::CMD_MSEC && n < 25 {
            p.msec_frac -= director::CMD_MSEC;
            n += 1;
            let on_ground = v::<i32>(p.ed, V_FLAGS) & FL_ONGROUND != 0;
            if p.base != [0.0; 3] {
                // As a conveyor or trigger_push does: the base velocity plus FL_BASEVELOCITY, without which the
                // engine folds it into the velocity and clears it before the move (Xash `sv_pmove.c:505-509`).
                set_v(p.ed, V_BASEVELOCITY, p.base);
                set_v(p.ed, V_FLAGS, v::<i32>(p.ed, V_FLAGS) | FL_BASEVELOCITY);
            }
            let (yaw, pitch, f, s, u, b) = p.input.frame(director::CMD_MSEC / 1000.0, on_ground);
            let angles = [pitch, yaw, 0.0f32];
            let ed = p.ed;
            crate::ffi_calllog::spy_call(
                "RunPlayerMove",
                |j| {
                    j.i("player", index_of(ed)).v3("ang", Some(angles)).f("f", f).f("s", s).f("u", u).i("buttons", b).i("msec", director::CMD_MSEC as u8);
                },
                || run(ed, angles.as_ptr(), f, s, u, b, 0, director::CMD_MSEC as u8),
            );
        }
        if n == 25 {
            p.msec_frac = 0.0;
        }
    }
}

impl Director {
    fn player(&self, name: &str) -> Option<usize> {
        self.players.iter().position(|p| p.name == name)
    }
}

unsafe fn finish(d: &mut Director, now: f32, why: &str) {
    let out = std::path::PathBuf::from(std::env::var("CSRS_SPY_OUT").unwrap_or_else(|_| "/out".into()));
    if let Some(msg) = crate::ffi_reask::run(&out) {
        server_print(&msg);
    }
    crate::ffi_pm::mark(now, &format!("director end: {why}"));
    crate::ffi_calllog::mark(now, &format!("director end: {why}"));
    crate::ffi_calllog::flush();
    // After the mark: wq-random mode closes the live stream and writes its own files.
    if let Some(msg) = crate::ffi_wqrandom::run(&out) {
        server_print(&msg);
    }
    // Visibility oracle (S4 task 5c): fat sets, CheckVisibility and probe links; run alone, not with WQRANDOM.
    if let Some(msg) = crate::ffi_visrandom::run(&out) {
        server_print(&msg);
    }
    server_print(&format!("director: end ({why})"));
    crate::ffi::flush_all();
    d.phase = Phase::Done;
    let cmd: extern "C" fn(*const c_char) = orig(E_SERVER_COMMAND);
    cmd(c"quit\n".as_ptr());
}

unsafe fn apply(d: &mut Director, now: f32, who: Option<&str>, verb: &Verb) {
    let i = who.and_then(|w| d.player(w));
    match (verb, i) {
        (Verb::Mark(label), _) => {
            crate::ffi_pm::mark(now, label);
            crate::ffi_calllog::mark(now, label);
            server_print(&format!("director: mark {label}"));
        }
        (Verb::End, _) => finish(d, now, "scenario complete"),
        (Verb::ChangeLevel(map), _) => {
            // The engine's own command, as an operator types it: `SV_ChangeLevel_f` queues the change, and the host
            // runs it after this frame (`SV_ChangeLevel`, `sv_save.c`). The frame loop then waits for the new map.
            crate::ffi_calllog::flush();
            server_print(&format!("director: changelevel {map}"));
            let cmd: extern "C" fn(*const c_char) = orig(E_SERVER_COMMAND);
            let line = CString::new(format!("changelevel {map}\n")).unwrap_or_default();
            cmd(line.as_ptr());
        }
        (Verb::Tp(target, yaw), Some(i)) => teleport(d, i, target, *yaw),
        (Verb::Look(yaw, pitch), Some(i)) => {
            let inp = &mut d.players[i].input;
            if let Some(y) = yaw {
                inp.yaw = *y;
            }
            inp.pitch = *pitch;
        }
        (Verb::Move(f, s, u), Some(i)) => {
            let inp = &mut d.players[i].input;
            (inp.forward, inp.side, inp.up) = (*f, *s, *u);
        }
        (Verb::Buttons(b), Some(i)) => d.players[i].input.buttons = *b,
        (Verb::Turn(r), Some(i)) => d.players[i].input.turn = *r,
        (Verb::Autojump(on), Some(i)) => d.players[i].input.autojump = *on,
        (Verb::Push(vel), Some(i)) => set_v(d.players[i].ed, V_VELOCITY, *vel),
        (Verb::Base(vel), Some(i)) => d.players[i].base = *vel,
        (Verb::Cmd(words), Some(i)) => {
            let w: Vec<&str> = words.iter().map(String::as_str).collect();
            if w == ["kill"] {
                // An engine command: the engine calls the game's ClientKill (Xash `sv_client.c`, "kill").
                dll_fn::<extern "C" fn(usize)>(D_CLIENT_KILL)(d.players[i].ed);
            } else {
                fake_command(d.players[i].ed, &w);
            }
            server_print(&format!("director: {} cmd {}", d.players[i].name, words.join(" ")));
        }
        (Verb::Use(class, n), Some(i)) => match find(class, *n) {
            Some(ent) => {
                let use_: extern "C" fn(usize, usize) = dll_fn(D_USE);
                use_(ent, d.players[i].ed);
                server_print(&format!("director: {} used {class} #{n}", d.players[i].name));
            }
            None => server_print(&format!("director: no {class} #{n}")),
        },
        (_, None) => server_print("director: step without a known player"),
    }
}

unsafe fn teleport(d: &mut Director, i: usize, target: &Target, yaw: Option<f32>) {
    let ed = d.players[i].ed;
    let here: [f32; 3] = v(ed, V_ORIGIN);
    let mut what = String::new();
    // (candidates: a position and an optional yaw; check against players too)
    type Candidates = Vec<([f32; 3], Option<f32>)>;
    let (cands, players_count): (Candidates, bool) = match target {
        Target::Home => (vec![(d.players[i].home, Some(d.players[i].home_yaw))], true),
        Target::Pos(p) => (vec![(*p, None)], true),
        Target::Near { player, offset } => match d.player(player) {
            Some(j) => {
                let o: [f32; 3] = v(d.players[j].ed, V_ORIGIN);
                (vec![([o[0] + offset[0], o[1] + offset[1], o[2] + offset[2]], None)], true)
            }
            None => (vec![], false),
        },
        Target::High => {
            let (_, _, end) = trace(here, [here[0], here[1], here[2] + 4000.0], true, ed);
            (vec![([end[0], end[1], end[2] - 2.0], None)], false)
        }
        Target::Ent { class, n, place } => match find(class, *n) {
            Some(ent) => {
                let (min, max): ([f32; 3], [f32; 3]) = (v(ent, V_ABSMIN), v(ent, V_ABSMAX));
                what = format!(" {class} #{n} box {}-{}", fmt3(min), fmt3(max));
                let c = place_candidates(min, max, *place);
                (c, *place != Place::Inside)
            }
            None => (vec![], true),
        },
    };
    let set: extern "C" fn(usize, *const f32) = orig(E_SET_ORIGIN);
    for (p, face) in &cands {
        let (all, start, _) = trace(*p, *p, !players_count, ed);
        let free = !all && !start;
        // Overlap is the point of `near`, and `inside` a volume a solid check would reject.
        // `near` with an offset under one hull width is meant to overlap (stuck tests); farther away it must be free.
        let overlap_wanted = match target {
            Target::Near { offset, .. } => offset[0].abs() < 32.0 && offset[1].abs() < 32.0 && offset[2].abs() < 72.0,
            Target::Ent { place: Place::Inside, .. } => true,
            _ => false,
        };
        let wanted = free || overlap_wanted;
        if wanted {
            set(ed, p.as_ptr());
            set_v(ed, V_VELOCITY, [0.0f32; 3]);
            if let Some(y) = yaw.or(*face) {
                d.players[i].input.yaw = y;
            }
            server_print(&format!("director: {} tp {}{what}{}", d.players[i].name, fmt3(*p), if free { "" } else { " (overlapping)" }));
            return;
        }
    }
    server_print(&format!("director: {} tp failed: no free spot among {} candidates{what}", d.players[i].name, cands.len()));
}
