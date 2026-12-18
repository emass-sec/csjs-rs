// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 9 (D33): zBot, hosted by the Rust engine, against the C reference session with bots
//! (`e2e/s4/zbot-ref.sh`). ReGameDLL's `cs_server.so` runs with the zBot profile (`game_init.cfg` with
//! `bot_enable 1`, the profile and chatter databases, the pinned navigation mesh, the chatter samples), loads
//! `de_dust2`, takes the operator's console lines (`bot_add_t` twice, `bot_add_ct` twice) on the frames the C server
//! read them, and plays the frames the reference played, with the reference's own frame lengths (C's follow the wall
//! clock) and its random seed (`seed.txt` beside the log, recovered by `rng_oracle`).
//!
//! Compared as M1 and the level-change test compare (`calllog::compare`): the map load, then the whole frame stream
//! up to the operator's `quit`, call for call in order and depth, then edict, argument and answer, then every fact
//! both logs record, the game's random draws and the bots' command seeds included. The spy logs four slots the bots
//! use untyped (`CreateFakeClient`, `RunPlayerMove`, `GetFileSize`, `GetApproxWavePlayLen`: a name, before the
//! engine runs it, with what the engine calls from there at the same depth); the adapter's typed records of those
//! calls are lowered to that form before comparing ([`flatten_untyped`]).
//!
//! The operator's cvar lines (`bot_join_after_player 0`, `bot_difficulty 1`, `bot_chatter normal`, `mp_autokick 0`)
//! leave no trace in the log (the engine sets the game's cvars itself); the C server read them about a second before
//! the first `bot_add_t`, and here they are set on the frame of that `bot_add_t`, before it.
//!
//! Inputs (otherwise it says so and passes, unless `CSRS_REQUIRE_INPUTS` is set): `CSRS_GAMEDLL` (the library of the
//! reference, `target/refs/regamedll-x87/cs_server.so`), `GAME_DATA`, `CSRS_FS_STDIO` (as `bots.rs`), `CSRS_BOT_DATA` (the profile folder,
//! `private/s9/game-zbot`) and `CSRS_ZBOT_LOG` (default `private/s9/zbot-ref/dust2-1/spy/calllog.jsonl`, with
//! `seed.txt` beside it and `console.txt` one folder up). i686 Linux only; its own process (one hosting per process).
//! The same test takes the improved hostages' session (`PROFILE=private/s9/game-hostage-ai MAP=cs_office BOTS=
//! e2e/s4/zbot-ref.sh office-hostages-1`, with `CSRS_BOT_DATA` the hostage profile): no bots, no console lines
//! but `quit`, the Condition Zero hostages thinking with the pinned `cs_office.nav` from the load to the end.
//! Output: `target/gamedll-zbot/`.
#![cfg(all(target_os = "linux", target_arch = "x86"))]

mod calllog;

use std::path::{Path, PathBuf};

use csrs_delta::encoders::ReGame;
use csrs_delta::table::Tables;
use csrs_engine::net::{MemoryTransport, NetServer};
use csrs_engine::Resources;
use csrs_engine::{Engine, Settings};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;

const ARENA: usize = 1 << 20;

/// The reference server's command line (`e2e/s4/zbot-ref.sh`); `maxplayers` and `sys_ticrate` are settings here,
/// `sv_hibernate_when_empty` is the C host's own.
const REFERENCE_COMMAND_LINE: &[(&str, &str)] = &[
    ("mp_freezetime", "2"),
    ("mp_roundtime", "2"),
    ("mp_timelimit", "0"),
    ("mp_limitteams", "0"),
    ("mp_autoteambalance", "0"),
    ("mp_buytime", "0.5"),
    ("sv_cheats", "0"),
];

/// The slots the spy logs untyped (its `untyped` list in the log's header) that the bots call.
const UNTYPED: &[&str] = &["eng.CreateFakeClient", "eng.RunPlayerMove", "eng.GetFileSize", "eng.GetApproxWavePlayLen"];

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The adapter's record of an untyped slot, as the spy writes it: a leaf with no value, and what the engine called
/// from inside it one level up, at the slot's own depth (nested ones too).
fn flatten_untyped(calls: &mut [calllog::Call]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < calls.len() {
        if UNTYPED.contains(&calls[i].name.as_str()) {
            let d = calls[i].depth;
            calls[i].arg = None;
            calls[i].result = None;
            calls[i].facts.retain(|k, _| k == "t");
            let mut j = i + 1;
            while j < calls.len() && calls[j].depth > d {
                calls[j].depth -= 1;
                j += 1;
            }
            n += 1;
        }
        i += 1;
    }
    n
}

/// The console commands of the reference session that reached the game: a depth-0 `Cmd_Argv(0)` (the game's command
/// function reads its name), placed after the number of frames the session had run since the map's baselines.
fn console_points(text: &str) -> Vec<(usize, String)> {
    let mut baselines = false;
    let mut frames = 0usize;
    let mut out = Vec::new();
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect("JSON line");
        let k = v["k"].as_str().unwrap_or("");
        let name = v["fn"].as_str().unwrap_or("");
        if name == "dll.CreateBaseline" {
            baselines = true;
        }
        if !baselines {
            continue;
        }
        if k == "frame" {
            frames += 1;
        } else if k == "call" && name == "eng.Cmd_Argv" && v["d"].as_u64() == Some(0) && v["a"]["i"].as_i64() == Some(0) {
            out.push((frames, v["r"]["r"].as_str().unwrap_or("").to_owned()));
        } else if k == "call" && name == "dll.ServerDeactivate" {
            break;
        }
    }
    out
}

/// The frames (counted as [`console_points`] counts them) in which C refused a bot command: an `eng.RunPlayerMove`
/// not followed by its `CmdStart` (`SV_RunCmd`'s clock gate, `sv_pmove.c:891-906`); and the commands it admitted
/// (followed by its `CmdStart`), as (frame, the bot's edict from `CmdStart`). A refused command's bot is not in the
/// log (`RunPlayerMove` is untyped). One entry per map load, its frames counted from that load's baselines; a
/// depth-0 `ServerDeactivate` (a level change, or the final `quit`) ends a map's frames.
type Frames = std::collections::BTreeSet<usize>;
type Admitted = std::collections::BTreeSet<(usize, String)>;
fn refused_frames(text: &str) -> Vec<(Frames, Admitted)> {
    let (mut in_frames, mut frames, mut open_move) = (false, 0usize, false);
    let mut out: Vec<(Frames, Admitted)> = Vec::new();
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect("JSON line");
        let k = v["k"].as_str().unwrap_or("");
        let name = v["fn"].as_str().unwrap_or("");
        if name == "dll.CreateBaseline" && !in_frames {
            in_frames = true;
            frames = 0;
            open_move = false;
            out.push((Frames::new(), Admitted::new()));
        }
        if !in_frames || (k != "frame" && k != "call" && k != "enter") {
            continue;
        }
        let (refused, admitted) = out.last_mut().unwrap();
        if open_move {
            if name == "dll.CmdStart" {
                admitted.insert((frames, v["a"]["e"].as_str().unwrap_or("").to_owned()));
            } else {
                refused.insert(frames);
            }
        }
        open_move = name == "eng.RunPlayerMove";
        if k == "frame" {
            frames += 1;
        } else if name == "dll.ServerDeactivate" && v["d"].as_u64() == Some(0) {
            in_frames = false;
        }
    }
    out
}

/// C's host clock at the first frame after the load. `SV_CheckCmdTimes` (`sv_main.c:247-292`) runs once a second of
/// host time (`host.realtime`, the wall clock since the main loop began, `host.c:1435`, `:1466-1468`), first at 1 s;
/// the log has each frame's length (`host.frametime`), not the clock. Each check after the first follows from the
/// frame lengths, so the clock's start only decides which frame holds the first check. A check that finds a bot's
/// command clock more than `net_clockwindow` (0.5 s) ahead refuses that bot's commands for 0.5 s of host time; a bot
/// moves only on some frames, so a refusal seen from frame `s` to frame `t` (refused frames at most four apart) needs
/// a check at or before `s` whose window still covers `t` (S4-R R10: the check may be before the run, when one bot's
/// window was cut in two runs by a gap of five frames between its moves, as on `levels-bots-1`'s second map; until
/// then the check had to be on one of the four frames up to `s`). A check refuses each bot whose clock is
/// ahead, for the whole window, so a bot C admitted after the check and before `s` was not one it refused: it must
/// also be admitted somewhere in `s..=t` (a refused bot is not), or the check is not the one (S4-R R2: without this
/// the probe session `probe-dust2-1` was given a check before two admitted commands of the bots refused after it). The start chosen is the first that gives every
/// refusal such a check; the checks are computed as the engine computes them, from the clock this test feeds it.
/// After a level change (S4-R R10, `after`: the clock at the last frame of the map before) the clock goes on, but C
/// checks in every host frame, the level change's own included, which the log does not hold: the last check before
/// the map's first frame is unknown as the first start was. The clock goes on from `after` by the first frame's
/// length, and the first check is placed on each candidate frame in turn by the time of the last check before it
/// ([`Clock::reset`], given to the engine).
struct Clock {
    /// The clock at the first frame.
    r0: f64,
    first_check: usize,
    /// After a level change: the time of the last check before the map's first frame.
    reset: Option<f64>,
    /// The clock at the last frame.
    end: f64,
}
fn host_clock_start(frames: &[(f32, f32)], refused: &Frames, admitted: &Admitted, after: Option<f64>) -> Option<Clock> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &f in refused {
        match runs.last_mut() {
            Some(r) if f - r.1 <= 4 => r.1 = f,
            _ => runs.push((f, f)),
        }
    }
    let sums: Vec<f64> = frames
        .iter()
        .scan(0.0f64, |s, &(_, ft)| {
            let here = *s;
            *s += f64::from(ft);
            Some(here)
        })
        .collect();
    (0..frames.len().min(400)).find_map(|k1| {
        let (r0, last0) = match after {
            None => {
                let r0 = if k1 == 0 { 1.0 } else { 1.0 - sums[k1] + f64::from(frames[k1].1) * 0.5 };
                (r0, 0.0)
            }
            Some(a) => {
                let r0 = a + f64::from(frames[0].1);
                // The clock at frame `k1` (each frame after the first adds its length), one second after the reset.
                let at_k1 = r0 + frames[1..=k1].iter().map(|f| f64::from(f.1)).sum::<f64>();
                (r0, at_k1 - 1.0)
            }
        };
        if r0 < 0.0 {
            return None;
        }
        // The engine's rule: a check when `realtime - last >= 1`, `last` starting at 0 (at the reset after a level
        // change). Frames are counted as `console_points` counts them: the frame's index plus one.
        let (mut realtime, mut last) = (r0, last0);
        let mut clock = vec![0.0f64; frames.len() + 1];
        let mut checks = std::collections::BTreeSet::new();
        for (n, &(_, ft)) in frames.iter().enumerate() {
            if n > 0 {
                realtime += f64::from(ft);
            }
            clock[n + 1] = realtime;
            if realtime - last >= 1.0 {
                last = realtime;
                checks.insert(n + 1);
            }
        }
        let covered = |&(s, t): &(usize, usize)| {
            let in_run = |bot: &String| admitted.iter().any(|(f, b)| (s..=t).contains(f) && b == bot);
            let fits = |c: usize| admitted.iter().filter(|(f, _)| (c..s).contains(f)).all(|(_, b)| in_run(b));
            checks.range(..=s).any(|&c| clock[c] + 0.5 > clock[t] && fits(c))
        };
        runs.iter().all(covered).then_some(Clock { r0, first_check: k1, reset: after.map(|_| last0), end: realtime })
    })
}

fn clean(stage: &str) {
    let r = report::snapshot();
    assert!(r.panics.is_empty(), "{stage}: panics {:?}", r.panics);
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    assert!(unsupported.is_empty(), "{stage}: unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "{stage}: refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "{stage}: bad arguments {:?}", r.notes);
    assert_eq!(r.unresolved_strings + r.arena_full, 0, "{stage}: strings {:?}", r.notes);
}

#[test]
fn rust_hosted_zbot_session_matches_the_c_reference() {
    let _coverage = csrs_gamedll::report::CoverageOnDrop("zbot_ref");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data), Some(bot_data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA"), env_path("CSRS_BOT_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL, GAME_DATA and CSRS_BOT_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL, GAME_DATA or CSRS_BOT_DATA not set");
        return;
    };
    let log = env_path("CSRS_ZBOT_LOG").unwrap_or_else(|| root().join("private/s9/zbot-ref/dust2-1/spy/calllog.jsonl"));
    if !log.exists() {
        assert!(!required, "missing input: {}", log.display());
        csrs_gamedll::report::skipped(module_path!(), &format!("no zBot reference log at {}", log.display()));
        return;
    }
    let out = root().join("target/gamedll-zbot");
    std::fs::create_dir_all(&out).unwrap();

    // The operator's lines (console.txt, written by the script) and where the game saw them.
    // Every recording file read is pinned (S4-R R10): the log once, then parsed from that text.
    let (text, pin) = calllog::read_pinned(&log);
    eprintln!("zbot: recording {} (engine {}, game library {})", pin.path, pin.engine, pin.library);
    calllog::assert_recorded_with(&pin, &lib);
    let console: Vec<String> = calllog::read_pinned(&log.parent().unwrap().with_file_name("console.txt")).0.lines().map(str::to_owned).collect();
    let points = console_points(&text);
    let commands: Vec<&String> = console.iter().filter(|l| l.starts_with("bot_add")).collect();
    let cvars: Vec<&String> = console.iter().filter(|l| !l.starts_with("bot_add") && *l != "quit").collect();
    assert_eq!(points.iter().map(|p| &p.1).collect::<Vec<_>>(), commands, "the console commands the reference log shows");
    eprintln!("zbot: console commands after frames {:?}", points.iter().map(|p| p.0).collect::<Vec<_>>());

    // One map, or several with level changes typed by the operator (S4-R R10: `LEVELS` in the script), the bots kept
    // in the game across them as C keeps them.
    let loads = calllog::session_of(&text);
    assert!(!loads.is_empty(), "a map load");
    let clocks = refused_frames(&text);
    drop(text);
    assert_eq!(clocks.len(), loads.len(), "one set of refusals per map load");
    eprintln!("zbot: maps {:?}", loads.iter().map(|l| l.map.as_str()).collect::<Vec<_>>());
    let seed = calllog::reference_seed(&log);
    assert!(seed.is_some() || !required, "no seed.txt next to the reference log");

    let res = DirResources::open(&data).expect("game data").with_game_dir(&bot_data);
    let tables = Tables::from_delta_lst(&res.load("delta.lst").expect("delta.lst")).expect("delta.lst parses");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, ARENA).unwrap();
    let fs = env_path("CSRS_FS_STDIO");
    assert!(fs.is_some() || !required, "CSRS_FS_STDIO is required: bot chatter asks the game's file system for its samples");
    let mut game = CGame::open(&lib, &mut store, Config { call_log: true, filesystem: fs, ..Config::default() }).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 8, max_edicts, ..Settings::default() }, seed.unwrap_or(7));
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_bones(game.bones().expect("ReGameDLL exports Server_GetBlendingInterface"));
    // The maps as C finds them: the profile's game folder first (a probe profile carries its own BSP, S4-R R2).
    let bsps: Vec<Vec<u8>> = loads.iter().map(|l| res.load(&format!("maps/{}.bsp", l.map)).expect("the map")).collect();
    e.set_resources(Box::new(res));
    e.set_delta(tables.clone(), Box::new(ReGame::new(-1)));
    e.init(&mut game);
    for (k, v) in REFERENCE_COMMAND_LINE {
        e.set_cvar(k, v);
    }
    clean("init");

    // C's whole frame (`SV_Frame`), the send phase included: `SV_UpdateToReliableMessages` applies a changed userinfo
    // (`SV_FullClientUpdate` runs `SV_UserinfoChanged`, the game's `ClientUserInfoChanged`). No network client.
    let mut net = NetServer::new(tables, 8);
    let mut tr = MemoryTransport::default();
    // Per map: where its load begins and ends in our log.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut after: Option<f64> = None;
    let mut next = 0;
    for (m, load) in loads.iter().enumerate() {
        // The first load from the start of the log (the game's `GameInit` is in it, as in C's).
        let begin = if m == 0 { 0 } else { report::snapshot().log.len() };
        if m == 0 {
            e.load_map(&mut game, &load.map, &bsps[m]).expect("map load");
        } else {
            // The operator's `changelevel` (`SV_ChangeLevel`), between frames.
            e.change_level(&mut game, &load.map, &bsps[m]).expect("level change");
        }
        clean(&format!("load {m}"));
        let loaded = report::snapshot().log.len();
        spans.push((begin, loaded));
        let (refused, admitted) = &clocks[m];
        let clock = host_clock_start(&load.frames, refused, admitted, after).expect("a host clock start that puts a check on every refusal");
        eprintln!(
            "zbot: map {m} ({}): C refused bot commands in {} frames; host clock at the first frame {:.4} s (first check on frame {})",
            load.map,
            refused.len(),
            clock.r0,
            clock.first_check
        );
        if let Some(t) = clock.reset {
            e.set_cmd_times_reset(t);
        }
        let mut realtime = clock.r0;
        for (n, &(_, ft)) in load.frames.iter().enumerate() {
            let ft = f64::from(ft);
            if n > 0 {
                realtime += ft;
            }
            let host = csrs_engine::time::HostFrame { realtime, frametime: ft };
            net.frame(&mut e, &mut game, &mut tr, host);
            // The operator's lines reached the game on the first map only.
            while m == 0 && next < points.len() && points[next].0 == n + 1 {
                if next == 0 {
                    for l in &cvars {
                        e.console_command(&mut game, l);
                    }
                }
                e.console_command(&mut game, &points[next].1);
                next += 1;
            }
        }
        clean(&format!("frames {m}"));
        after = Some(clock.end);
    }
    // The operator's `quit` (`SV_Shutdown` → `SV_DeactivateServer`, `sv_main.c:1180-1215`): the bots dropped
    // (`ClientDisconnect` each, `SV_InactivateClients`), then `ServerDeactivate`. Compared up to `ServerDeactivate`,
    // where the reference's frames end.
    e.deactivate(&mut game);
    clean("quit");
    let r = report::snapshot();
    let messages = e.messages().join("\n");
    std::fs::write(out.join("engine-messages.txt"), &messages).unwrap();
    std::fs::write(out.join("notes.txt"), r.notes.join("\n")).unwrap();

    // Each map's load, then its frames. A level change's load begins, on both sides, at its depth-0
    // `ServerDeactivate` (`calllog::reference_loads`); what comes before it (the bots' `ClientDisconnect`) ends the
    // frames of the map before.
    let force_cam = loads[0].calls.iter().find(|c| c.name == "eng.RegUserMsg" && c.arg.as_deref() == Some("ForceCam")).and_then(|c| c.result.clone()).expect("ForceCam registered");
    let deactivate = |calls: &[calllog::Call]| calls.iter().position(|c| c.depth == 0 && c.name == "dll.ServerDeactivate");
    for (m, load) in loads.iter().enumerate() {
        let tag = if m == 0 { String::new() } else { format!("{m}-") };
        let (begin, loaded) = spans[m];
        let mut got = calllog::ours(&r.log[begin..loaded]);
        if m > 0 {
            let d = deactivate(&got).expect("the level change's ServerDeactivate");
            got.drain(..d);
        }
        // The load ends at the baselines, on both sides (`calllog::reference_loads`): here the engine has the delta
        // tables (for the send phase) and makes them through the game's `CreateBaseline`, last in the load.
        if let Some(b) = got.iter().position(|c| c.depth == 0 && c.name == "dll.CreateBaseline") {
            got.truncate(b);
        }
        flatten_untyped(&mut got);
        let dropped = calllog::drop_force_cam(&load.calls, &mut got, &force_cam);
        calllog::dump(&out.join(format!("load-{tag}reference.txt")), &load.calls);
        calllog::dump(&out.join(format!("load-{tag}ours.txt")), &got);
        let s = calllog::compare(&load.calls, &got, &out, &format!("load-{tag}"), &format!("zbot: load {m} ({})", load.map));
        let mut frames = calllog::ours(&r.log[loaded..spans.get(m + 1).map_or(r.log.len(), |n| n.1)]);
        if let Some(d) = deactivate(&frames) {
            frames.truncate(d);
        }
        let flattened = flatten_untyped(&mut frames);
        let dropped_frames = calllog::drop_force_cam(&load.frame_calls, &mut frames, &force_cam);
        calllog::dump(&out.join(format!("frames-{tag}reference.txt")), &load.frame_calls);
        calllog::dump(&out.join(format!("frames-{tag}ours.txt")), &frames);
        // Where the sequences part, the values before it are compared first: a difference in them is the cause.
        let same = load.frame_calls.iter().zip(&frames).take_while(|(a, b)| a.depth == b.depth && a.name == b.name).count();
        if same < load.frame_calls.len().max(frames.len()) {
            eprintln!("zbot: map {m}: the sequences part at {same}; the {same} calls before it compared first");
            // And within those, the facts before the first differing edict, argument or answer.
            let differs = |a: &Option<String>, b: &Option<String>| matches!((a, b), (Some(x), Some(y)) if x != y);
            let first = load.frame_calls[..same].iter().zip(&frames[..same]).position(|(a, b)| differs(&a.entity, &b.entity) || differs(&a.arg, &b.arg) || differs(&a.result, &b.result));
            if let Some(fd) = first {
                eprintln!("zbot: the first differing value at {fd}: {:?} {:?} / {:?}", load.frame_calls[fd].name, load.frame_calls[fd].arg, frames[fd].arg);
                calllog::compare(&load.frame_calls[..fd], &frames[..fd], &out, &format!("prefix-{tag}"), "zbot: frames before the first differing value");
            }
            calllog::compare(&load.frame_calls[..same], &frames[..same], &out, &format!("prefix-{tag}"), "zbot: frames before the parting");
        }
        let f = calllog::compare(&load.frame_calls, &frames, &out, &format!("frames-{tag}"), &format!("zbot: map {m}: {} frames", load.frames.len()));
        eprintln!(
            "zbot: map {m} ({}): load {} calls, frames {} calls equal in order and depth; facts {}/{} and {}/{} equal; untyped records lowered {flattened}; ForceCam dropped {dropped} + {dropped_frames}",
            load.map,
            load.calls.len(),
            load.frame_calls.len(),
            s.facts.0,
            s.facts.1,
            f.facts.0,
            f.facts.1
        );
    }
    let load = &loads[0];
    let count = |name: &str| load.frame_calls.iter().filter(|c| c.name == name).count();
    eprintln!(
        "zbot: the reference frames hold {} CreateFakeClient, {} RunPlayerMove, {} CmdStart, {} TraceLine, {} GetApproxWavePlayLen",
        count("eng.CreateFakeClient"),
        count("eng.RunPlayerMove"),
        count("dll.CmdStart"),
        count("eng.TraceLine"),
        count("eng.GetApproxWavePlayLen")
    );
    assert!(messages.contains("execing game_init.cfg"));
    // As many bots as the operator added; with none (the improved hostages' session on `cs_office`), the hostages'
    // own thinking: their voices timed at the load, and their `Think` every frame.
    assert_eq!(count("eng.CreateFakeClient"), commands.len());
    if commands.is_empty() {
        let voices = load.calls.iter().filter(|c| c.name == "eng.GetApproxWavePlayLen").count();
        eprintln!("zbot: no bots; the improved hostages timed {voices} voices at the load and thought {} times", count("dll.Think"));
        assert!(voices > 0, "the improved hostages' voices (SimpleChatter::AddSound)");
        assert!(count("dll.Think") > 1000);
    } else {
        assert!(count("eng.RunPlayerMove") > 1000);
    }
}
