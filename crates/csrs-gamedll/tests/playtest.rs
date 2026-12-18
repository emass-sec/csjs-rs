// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 M3, the first manual playtest's stop: one human counter-terrorist on ReGameDLL hosted by the Rust engine. In
//! the playtest the server stopped about a minute in, when the game called `pfnClientCommand` (engine slot 41), then
//! unimplemented. The call is `CLIENT_COMMAND(player, "slot10\n")` in `BuyZoneIcon_Clear` (`dlls/player.cpp:2046-2067`):
//! the player's buy zone signal drops (it left the zone, or died: `CBasePlayer::Killed`, `:2592`) while the server
//! still has its buy menu open (`m_iMenu` from `Menu_Buy` to `Menu_BuyItem`; `buy` opens it, `client.cpp:3616-3621`,
//! and the browser's menu can close without telling the server). `slot10` closes the client's menu.
//!
//! In order, as one session:
//! 1. the player opens the buy menu and survives the round's expiry (`mp_roundtime 1`, `#Target_Saved`) and the
//!    respawn that follows: the condition first suspected; the game sends no command (as with C, run
//!    `e2e/s4/stufftext.sh c expiry`);
//! 2. it opens the buy menu and is moved to the terrorists' spawn, outside its own buy zone (an operator's `setpos`,
//!    [`Engine::place_entity`]): one `slot10`;
//! 3. moved back to its spawn, it opens the buy menu and dies by `kill`: two `slot10`, as C sends
//!    (`e2e/s4/stufftext.sh c kill`).
//!
//! Each reaches the client as `svc_stufftext`; the server never stops; the adapter refused and lacked nothing.
//!
//! Inputs: `CSRS_GAMEDLL`, `GAME_DATA` (as M1). i686 Linux only; its own process (one hosting per process).
#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::path::PathBuf;

use csrs_delta::encoders::ReGame;
use csrs_delta::table::Tables;
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_engine::Resources;
use csrs_engine::{Engine, Settings};
use csrs_game::{EntityStore, Record};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;
use csrs_msg::svc::Svc;
use csrs_probe::{Command, Probe};

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The origin of the first entity of `class` in the BSP's entity lump.
fn spawn_point(bsp: &[u8], class: &[u8]) -> [f32; 3] {
    let word = |at: usize| u32::from_le_bytes(bsp[at..at + 4].try_into().unwrap()) as usize;
    let (ofs, len) = (word(4), word(8));
    let ents = csrs_bsp::entities::spawn_pairs(&bsp[ofs..ofs + len]).expect("entity lump");
    let v = ents
        .iter()
        .filter(|p| p.iter().any(|(k, v)| k == b"classname" && v == class))
        .find_map(|p| p.iter().find(|(k, _)| k == b"origin"))
        .map(|(_, v)| v.clone())
        .expect("a spawn point");
    let f: Vec<f32> = std::str::from_utf8(&v).unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();
    [f[0], f[1], f[2]]
}

/// The phases of the session, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Joining; then the buy menu is opened.
    Join,
    /// Waiting for the round to expire and the player to respawn.
    Expiry,
    /// Opening the buy menu, then moving the player out of its buy zone.
    Leave,
    /// Back at its spawn: opening the buy menu and `kill`.
    Kill,
    Done,
}

#[test]
fn a_lone_player_with_the_buy_menu_open_survives_the_round_and_leaving_the_zone() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("playtest");
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL and GAME_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL or GAME_DATA not set");
        return;
    };
    let res = DirResources::open(&data).expect("game data");
    let tables = Tables::from_delta_lst(&res.load("delta.lst").expect("delta.lst")).expect("delta.lst parses");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, 1 << 16).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config::default()).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 4, max_edicts, ..Settings::default() }, 7);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_bones(game.bones().expect("ReGameDLL exports Server_GetBlendingInterface"));
    e.set_resources(Box::new(res));
    e.set_delta(tables.clone(), Box::new(ReGame::new(-1)));
    e.init(&mut game);
    e.set_cvar("mp_freezetime", "0");
    e.set_cvar("mp_roundtime", "1");
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    let t_spawn = spawn_point(&bsp, b"info_player_deathmatch");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 };
    let mut p = Probe::new("\\name\\human\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1", tables.clone(), 77);
    let files = DirResources::open(&data).expect("game data");
    p.set_files(Box::new(move |path| files.load(path)));
    for d in p.start() {
        tr.inbox.push_back((peer, d));
    }
    let mut clock = ManualClock(50.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let player = 1usize;
    let alive = |e: &Engine<CEdictStore>| e.store().get(player).is_some_and(|r| r.movetype().0 == 3 && r.deadflag() == 0 && r.health() > 0.0);
    let mut home = [0.0f32; 3];
    // The game's commands the client read (`svc_stufftext`, the engine's own `fullserverinfo` left out), with the
    // phase each arrived in.
    let stuffed = |p: &Probe| -> Vec<Vec<u8>> {
        p.log
            .iter()
            .filter_map(|r| match &r.msg {
                Svc::StuffText(t) if !t.bytes.starts_with(b"fullserverinfo") => Some(t.bytes.clone()),
                _ => None,
            })
            .collect()
    };
    let texts = |p: &Probe| -> Vec<String> {
        p.log
            .iter()
            .filter_map(|r| match &r.msg {
                Svc::User(u) if u.name == b"TextMsg" => Some(String::from_utf8_lossy(u.body.as_deref().unwrap_or(&[])).replace('\0', "|")),
                _ => None,
            })
            .collect()
    };
    let mut phase = Phase::Join;
    let mut mark = 0u32;
    let mut joined = false;
    let mut expired_at: Option<u32> = None;
    let mut seen: Vec<(Phase, usize)> = Vec::new();
    for frame in 0..12_000u32 {
        if p.active() && !joined {
            p.queue_command("jointeam 2");
            p.queue_command("joinclass 1");
            joined = true;
            mark = frame;
        }
        match phase {
            Phase::Join if joined && alive(&e) && frame > mark + 150 => {
                p.queue_command("buy");
                phase = Phase::Expiry;
                mark = frame;
            }
            Phase::Expiry => {
                if expired_at.is_none() && texts(&p).iter().any(|t| t.contains("#Target_Saved")) {
                    expired_at = Some(frame);
                }
                // The next round has respawned the player (5 s after the round end).
                if expired_at.is_some_and(|t| frame > t + 700) && alive(&e) {
                    seen.push((Phase::Expiry, stuffed(&p).len()));
                    p.queue_command("buy");
                    phase = Phase::Leave;
                    mark = frame;
                }
            }
            Phase::Leave if frame == mark + 50 => {
                home = e.store().get(player).unwrap().origin();
                assert!(e.place_entity(player, [t_spawn[0], t_spawn[1], t_spawn[2] + 1.0]), "the player is in use");
            }
            Phase::Leave if frame == mark + 200 => {
                seen.push((Phase::Leave, stuffed(&p).len()));
                assert!(e.place_entity(player, home), "the player is in use");
                phase = Phase::Kill;
                mark = frame;
            }
            Phase::Kill if frame == mark + 100 => p.queue_command("buy"),
            Phase::Kill if frame == mark + 150 => p.queue_command("kill"),
            Phase::Kill if frame > mark + 400 => {
                seen.push((Phase::Kill, stuffed(&p).len()));
                phase = Phase::Done;
            }
            Phase::Done => break,
            _ => {}
        }
        if p.active() {
            p.set_command(Command { msec: 10, ..Command::default() });
        }
        if let Some(d) = p.tick() {
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut game, &mut tr, f);
        }
        for (to, d) in std::mem::take(&mut tr.outbox) {
            for reply in p.receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
    }
    let r = report::snapshot();
    let unsupported: Vec<_> = r.unsupported.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect();
    eprintln!("playtest: phases reached {phase:?}, commands by phase {seen:?}, round expired at frame {expired_at:?}");
    eprintln!("playtest: game commands {:?}", stuffed(&p).iter().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>());
    eprintln!("playtest: TextMsg {:?}", texts(&p));
    eprintln!("playtest: ClientCommand calls {}, unsupported {unsupported:?}, engine messages {:?}", r.calls[41], e.take_messages().iter().filter(|m| m.contains("stuff")).collect::<Vec<_>>());
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments {:?}", r.notes);
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert_eq!(phase, Phase::Done, "the session did not finish: {seen:?}");
    assert!(expired_at.is_some(), "the round never expired: {:?}", texts(&p));
    // 1. Surviving the round's expiry with the buy menu open: no command. 2. Leaving the zone: one. 3. `kill`: two.
    assert_eq!(seen, [(Phase::Expiry, 0), (Phase::Leave, 1), (Phase::Kill, 3)], "commands read by the end of each phase");
    assert!(stuffed(&p).iter().all(|b| b == b"slot10\n"), "{:?}", stuffed(&p));
    assert_eq!(r.calls[41], 3, "ClientCommand calls");
    assert!(p.read_errors.is_empty(), "{:?}", p.read_errors);
}
