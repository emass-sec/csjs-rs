// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 9: ReGameDLL's own bots (zBot) hosted by the Rust engine on `de_dust2`, with the private zBot profile
//! (`configs/zbot/game_init.cfg` and the pinned archives' data, `docs/zbot-audit.md`) and the navigation mesh the C
//! reference generated (`refs/upstream/nav-meshes.tsv`):
//! 1. `GameDLLInit` runs `exec game_init.cfg` through the engine's command buffer (`bot_enable 1`), so the game
//!    allows bots and registers their commands and cvars;
//! 2. two terrorist and two counter-terrorist bots are added from the console (`bot_add_t`, `bot_add_ct`): the game's
//!    command runs `pfnCreateFakeClient` nested, and every frame its `StartFrame` runs `pfnRunPlayerMove` nested;
//! 3. one of S3's headless clients plays on the counter-terrorist side (human versus bot): it shoots at the nearest
//!    terrorist bot it can find, standing still;
//! 4. after rounds of play: `bot_kick` from the console queues the game's `kick` lines, which the same buffer run
//!    drops (`SV_DropClient` for a fake client), and the slots become free at the next frame.
//!
//! The checks: the bots navigate (each moves away from its spawn), buy (a primary weapon owned by a bot), fight (a
//! kill by a bot), speak (bot chatter: `SendAudio` with `radio/bot/` sample paths and `BotVoice` reaching the human),
//! pursue the bomb objective (the bomb picked up or planted); the human hits or kills a bot or is killed by one; no
//! navigation analysis (the mesh loaded); no unsupported or refused call (a fail-stop ends the test), no bad argument,
//! no world error; and the kick frees the slots.
//!
//! Inputs: `CSRS_GAMEDLL`, `GAME_DATA` (as M1), `CSRS_FS_STDIO` (the game's file system: bot chatter asks it which
//! sample files exist), and `CSRS_BOT_DATA` (the private game folder with `game_init.cfg`, the bot data and the meshes;
//! never committed). i686 Linux only; its own process.
#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::path::PathBuf;

use csrs_delta::encoders::ReGame;
use csrs_delta::table::Tables;
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_engine::Resources;
use csrs_engine::{Engine, Settings};
use csrs_game::{EntityStore, Record, StringStore};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;
use csrs_msg::svc::Svc;
use csrs_probe::{Command, Probe};

const IN_ATTACK: u16 = 1;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The view angles from `eye` to `at`.
fn aim(eye: [f32; 3], at: [f32; 3]) -> [f32; 3] {
    let (dx, dy, dz) = (at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]);
    [-dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees(), dy.atan2(dx).to_degrees(), 0.0]
}

const PRIMARY: &[&str] = &[
    "weapon_ak47", "weapon_m4a1", "weapon_galil", "weapon_famas", "weapon_mp5navy", "weapon_awp", "weapon_scout", "weapon_sg552", "weapon_aug",
    "weapon_p90", "weapon_ump45", "weapon_mac10", "weapon_tmp", "weapon_m3", "weapon_xm1014", "weapon_m249", "weapon_g3sg1", "weapon_sg550",
];

#[test]
fn bots_navigate_buy_fight_speak_and_pursue_the_bomb_with_a_human() {
    let _coverage = csrs_gamedll::report::CoverageOnDrop("bots");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data), Some(bot_data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA"), env_path("CSRS_BOT_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL, GAME_DATA and CSRS_BOT_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL, GAME_DATA or CSRS_BOT_DATA not set");
        return;
    };
    let fs = env_path("CSRS_FS_STDIO");
    assert!(fs.is_some() || !required, "CSRS_FS_STDIO is required: bot chatter asks the game's file system for its samples");
    let res = DirResources::open(&data).expect("game data").with_game_dir(&bot_data);
    let tables = Tables::from_delta_lst(&res.load("delta.lst").expect("delta.lst")).expect("delta.lst parses");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, 1 << 16).unwrap();
    let config = Config { filesystem: fs, ..Config::default() };
    let mut game = CGame::open(&lib, &mut store, config).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 8, max_edicts, ..Settings::default() }, 11);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_bones(game.bones().expect("ReGameDLL exports Server_GetBlendingInterface"));
    e.set_resources(Box::new(res));
    e.set_delta(tables.clone(), Box::new(ReGame::new(-1)));
    e.init(&mut game);
    let init_log = e.take_messages();
    eprintln!("bots: init messages {:?}", init_log.iter().filter(|m| m.contains("exec") || m.contains("bot")).collect::<Vec<_>>());
    assert!(init_log.iter().any(|m| m == "execing game_init.cfg"), "GameDLLInit's exec ran: {init_log:?}");
    assert_eq!(e.cvars().string("bot_enable"), "1", "game_init.cfg set bot_enable before the game decided");
    assert!(e.cvars().find("bot_quota").is_some(), "the game registered its bot cvars (bots allowed)");
    for (k, v) in [
        ("mp_freezetime", "2"), ("mp_roundtime", "2"), ("mp_logdetail", "3"), ("mp_autoteambalance", "0"), ("mp_limitteams", "0"),
        ("bot_join_after_player", "0"), ("mp_autokick", "0"), ("bot_chatter", "normal"), ("bot_difficulty", "1"), ("mp_buytime", "0.5"),
    ] {
        e.set_cvar(k, v);
    }
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");

    let mut net = NetServer::new(tables.clone(), 8);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 };
    let mut human = Probe::new("\\name\\human\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1", tables.clone(), 93);
    let files = DirResources::open(&data).expect("game data");
    human.set_files(Box::new(move |path| files.load(path)));
    for d in human.start() {
        tr.inbox.push_back((peer, d));
    }
    let mut clock = ManualClock(50.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut log: Vec<(u32, String)> = Vec::new();
    let mut added = false;
    let mut joined = false;
    let mut spawn_at: std::collections::BTreeMap<usize, [f32; 3]> = Default::default();
    let mut moved: std::collections::BTreeMap<usize, f32> = Default::default();
    let mut bought: std::collections::BTreeSet<String> = Default::default();
    let mut kicked_at: Option<u32> = None;
    let fakes = |e: &Engine<CEdictStore>| -> Vec<usize> { e.clients().iter().enumerate().filter(|(_, c)| c.fake && c.active).map(|(k, _)| k + 1).collect() };
    let human_slot = 1usize;
    const FRAMES: u32 = 36_000;
    for frame in 0..FRAMES {
        if !added && frame == 50 {
            for c in ["bot_add_t", "bot_add_t", "bot_add_ct", "bot_add_ct"] {
                e.console_command(&mut game, c);
            }
            added = true;
            eprintln!("bots: added {:?}; console {:?}", fakes(&e), e.take_messages().iter().filter(|m| !m.is_empty()).take(12).collect::<Vec<_>>());
        }
        if human.active() && !joined {
            human.queue_command("jointeam 2");
            human.queue_command("joinclass 1");
            joined = true;
        }
        // The human: aims at the nearest living terrorist bot and fires in bursts.
        let mut cmd = Command { msec: 10, ..Command::default() };
        let alive = |e: &Engine<CEdictStore>, i: usize| e.store().get(i).is_some_and(|r| r.deadflag() == 0 && r.health() > 0.0 && r.movetype().0 == 3);
        if alive(&e, human_slot) {
            let me = e.store().get(human_slot).unwrap();
            let eye = [me.origin()[0] + me.view_ofs()[0], me.origin()[1] + me.view_ofs()[1], me.origin()[2] + me.view_ofs()[2]];
            let target = fakes(&e)
                .into_iter()
                .filter(|&i| alive(&e, i) && e.store().get(i).is_some_and(|r| r.team() == 1))
                .map(|i| e.store().get(i).unwrap().origin())
                .min_by(|a, b| {
                    let d = |p: &[f32; 3]| (p[0] - eye[0]).powi(2) + (p[1] - eye[1]).powi(2);
                    d(a).total_cmp(&d(b))
                });
            if let Some(t) = target {
                cmd.viewangles = aim(eye, [t[0], t[1], t[2] + 20.0]);
                cmd.buttons = if (frame / 15) % 2 == 0 { IN_ATTACK } else { 0 };
            }
        }
        if human.active() {
            human.set_command(cmd);
        }
        if let Some(d) = human.tick() {
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut game, &mut tr, f);
        }
        for m in e.take_messages() {
            log.push((frame, m));
        }
        for (_, d) in std::mem::take(&mut tr.outbox) {
            for reply in human.receive(&d) {
                tr.inbox.push_back((peer, reply));
            }
        }
        // What the bots did: their distance from where each was first seen alive, and what they own.
        for i in fakes(&e) {
            let Some(r) = e.store().get(i) else { continue };
            if r.deadflag() != 0 || r.health() <= 0.0 {
                continue;
            }
            let o = r.origin();
            let s = *spawn_at.entry(i).or_insert(o);
            let d = ((o[0] - s[0]).powi(2) + (o[1] - s[1]).powi(2)).sqrt();
            let m = moved.entry(i).or_insert(0.0);
            *m = m.max(d);
        }
        if frame % 100 == 0 {
            let bots = fakes(&e);
            for k in 1..max_edicts {
                let Some(r) = e.store().get(k) else { continue };
                let class = e.store().string(r.classname());
                if PRIMARY.contains(&class.as_ref()) && r.owner().is_some_and(|o| bots.contains(&usize::from(o.index()))) {
                    bought.insert(class.to_string());
                }
            }
        }
        // Rounds played: kick every bot from the console, then let the slots free.
        if kicked_at.is_none() && frame == FRAMES - 600 {
            e.console_command(&mut game, "bot_kick");
            kicked_at = Some(frame);
            eprintln!("bots: after bot_kick, fake clients {:?}", fakes(&e));
        }
    }
    let r = report::snapshot();
    let named = |a: &[u64]| -> Vec<(&str, u64)> { a.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect() };
    let (unsupported, refused, partial) = (named(&r.unsupported), named(&r.refused), named(&r.partial));
    let logged = |s: &str| log.iter().filter(|(_, m)| m.contains(s)).count();
    let game_log: Vec<&String> = log.iter().map(|(_, m)| m).filter(|m| m.contains("triggered") || m.contains("killed") || m.contains("Error") || m.contains("rror")).collect();
    let chatter: Vec<String> = human
        .log
        .iter()
        .filter_map(|x| match &x.msg {
            // The game writes the chatter's sample paths with backslashes (`radio\bot\lead_the_way_sir.wav`).
            Svc::User(u) if u.name == b"SendAudio" => u.body.as_ref().map(|b| String::from_utf8_lossy(&b[1..]).split('\0').next().unwrap_or("").replace('\\', "/")),
            _ => None,
        })
        .collect();
    let bot_samples = chatter.iter().filter(|s| s.contains("radio/bot/")).count();
    let bot_voice = human.log.iter().filter(|x| matches!(&x.msg, Svc::User(u) if u.name == b"BotVoice")).count();
    eprintln!("bots: SendAudio samples, first 12: {:?}", chatter.iter().take(12).collect::<Vec<_>>());
    eprintln!("bots: moved {moved:?}");
    eprintln!("bots: bought {bought:?}");
    eprintln!("bots: chatter {} SendAudio ({} radio/bot samples, e.g. {:?}), {} BotVoice", chatter.len(), bot_samples, chatter.iter().filter(|s| s.contains("radio/bot/")).take(5).collect::<Vec<_>>(), bot_voice);
    eprintln!("bots: game log ({} lines) {:#?}", game_log.len(), game_log.iter().take(60).collect::<Vec<_>>());
    eprintln!("bots: calls CreateFakeClient {}, RunPlayerMove {}, GetFileSize {}, ServerCommand {}, ServerExecute {}", r.calls[103], r.calls[104], r.calls[146], r.calls[39], r.calls[40]);
    eprintln!("bots: FileExists {:?} (calls, found); GetApproxWavePlayLen {}", r.fs_file_exists, r.calls[147]);
    eprintln!("bots: unsupported {unsupported:?}, refused {refused:?}, partial {partial:?}, world errors {:?}", e.world_errors());
    eprintln!("bots: notes {:?}", r.notes.iter().filter(|n| !n.contains("only partly done") && !n.contains("GetGameDescription")).take(20).collect::<Vec<_>>());
    eprintln!("bots: engine messages about the console or analysis {:?}", log.iter().map(|(_, m)| m).filter(|m| m.contains("Unknown command") || m.contains("nalyz") || m.contains("not supported") || m.contains("kicked")).take(20).collect::<Vec<_>>());
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments {:?}", r.notes);
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert!(human.read_errors.is_empty(), "{:?}", human.read_errors);
    assert!(r.calls[103] >= 4 && r.calls[104] > 1000 && r.calls[146] > 0, "the bot services ran");
    assert_eq!(logged("nalyz"), 0, "no navigation analysis: the mesh loaded");
    assert!(moved.len() >= 4 && moved.values().all(|&d| d > 200.0), "every bot navigated away from its spawn: {moved:?}");
    assert!(!bought.is_empty(), "a bot bought a primary weapon");
    assert!(logged("killed") > 0, "a kill happened");
    assert!(bot_samples > 0 && bot_voice > 0, "bot chatter reached the human");
    assert!(logged("Got_The_Bomb") + logged("Planted_The_Bomb") > 0, "a bot pursued the bomb objective");
    assert!(log.iter().any(|(_, m)| m.contains("\"human<") && (m.contains("attacked") || m.contains("killed"))), "the human fought the bots");
    assert!(fakes(&e).is_empty(), "bot_kick dropped every bot");
    assert!(e.clients().iter().skip(1).all(|c| !c.active), "the bots' slots are free");
}

