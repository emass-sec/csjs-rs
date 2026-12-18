// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6e: a level change **the game asks for** while clients play. ReGameDLL is hosted by the Rust engine on
//! de_dust2 with two of S3's headless clients joined. A short time limit (`mp_timelimit` 0.1, six seconds) ends the
//! map: the game sets `mp_timeleft` once a second (`pfnCvar_DirectSet`, `multiplay_gamerules.cpp:2693`), goes to
//! intermission, and after `mp_chattime` (one second) picks the next map from its map cycle (`pfnIsMapValid` for each
//! line, `pfnInfo_RemoveKey` on a line's rules, `:4563-4598`) and asks for it (`pfnChangeLevel`, `:5043`). The engine
//! changes the level at its next frame and tells both clients to reconnect (`SV_FinalMessage`, twice); they
//! disconnect and connect again from `getchallenge`, as the CSJS client does, and must be playing on the next map.
//!
//! The map cycle is a small file served over the game data (the CSJS game data has none): `de_inferno` with rules
//! (`minplayers`, `maxplayers`, removed by the game, and one command, `mp_friendlyfire 1`, which the game passes to
//! `pfnServerCommand` and the engine's command buffer runs, S4 task 9), then `de_dust2`.
//!
//! The checks: one `ChangeLevel` reached the engine and the level changed once, to `de_inferno`; `mp_timeleft` was set
//! through `Cvar_DirectSet`; each client read `reconnect`, then a second `svc_serverdata` naming `de_inferno`,
//! and is active again; no unsupported or refused call, no bad argument, no world error.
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
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;
use csrs_msg::svc::Svc;
use csrs_probe::{Command, Probe};
use csrs_signon::client::{Resend, State};

const MAPCYCLE: &str = "de_inferno \"\\minplayers\\0\\maxplayers\\8\\mp_friendlyfire\\1\"\nde_dust2\n";

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The game data with files laid over it, found first.
struct Overlay {
    base: DirResources,
    files: Vec<(&'static str, Vec<u8>)>,
}

impl Resources for Overlay {
    fn load(&self, path: &str) -> Option<Vec<u8>> {
        match self.files.iter().find(|(p, _)| p.eq_ignore_ascii_case(path)) {
            Some((_, b)) => Some(b.clone()),
            None => self.base.load(path),
        }
    }
    fn size(&self, path: &str) -> Option<u64> {
        match self.files.iter().find(|(p, _)| p.eq_ignore_ascii_case(path)) {
            Some((_, b)) => Some(b.len() as u64),
            None => self.base.size(path),
        }
    }
    fn describe(&self) -> String {
        format!("{} with {} overlaid", self.base.describe(), self.files.len())
    }
    fn load_all(&self, path: &str) -> Vec<Vec<u8>> {
        let mut v: Vec<Vec<u8>> = self.files.iter().filter(|(p, _)| p.eq_ignore_ascii_case(path)).map(|(_, b)| b.clone()).collect();
        v.extend(self.base.load_all(path));
        v
    }
}

#[test]
fn the_game_ends_the_map_by_time_and_the_clients_follow_it_to_the_next() {
    // The slot table for the coverage document (S4 task 8), written at the end even if the test fails.
    let _coverage = csrs_gamedll::report::CoverageOnDrop("map_change");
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
    e.set_resources(Box::new(Overlay { base: res, files: vec![("mapcycle.txt", MAPCYCLE.as_bytes().to_vec())] }));
    e.set_delta(tables.clone(), Box::new(ReGame::new(-1)));
    e.init(&mut game);
    for (k, v) in [("mp_freezetime", "0"), ("mp_timelimit", "0.1"), ("mp_chattime", "1"), ("mp_logdetail", "3")] {
        e.set_cvar(k, v);
    }
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");

    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peers = [Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 }, Peer { id: 10, addr: [10, 0, 0, 10], port: 27005 }];
    let mut probes: Vec<Probe> = ["first", "second"]
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let mut p = Probe::new(&format!("\\name\\{n}\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1"), tables.clone(), 91 + k as i32);
            let files = DirResources::open(&data).expect("game data");
            p.set_files(Box::new(move |path| files.load(path)));
            p
        })
        .collect();
    for (p, peer) in probes.iter_mut().zip(peers) {
        for d in p.start() {
            tr.inbox.push_back((peer, d));
        }
    }
    let mut clock = ManualClock(50.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut log: Vec<(u32, String)> = Vec::new();
    // Each client joins a team once per map: a client that reconnects joins again.
    let mut joined = [false; 2];
    let mut was_active = [false; 2];
    let mut activations: [Vec<u32>; 2] = Default::default();
    let mut timeleft: Vec<(u32, String)> = Vec::new();
    let mut end = None;
    let mut last_resend = [clock.now(); 2];
    for frame in 0..8_000u32 {
        for (k, p) in probes.iter_mut().enumerate() {
            let active = p.active();
            if active && !was_active[k] {
                activations[k].push(frame);
                joined[k] = false;
            }
            was_active[k] = active;
            if active && !joined[k] {
                p.queue_command(if k == 0 { "jointeam 1" } else { "jointeam 2" });
                p.queue_command("joinclass 1");
                joined[k] = true;
            }
            if active {
                p.set_command(Command { msec: 10, ..Command::default() });
            }
        }
        for (k, (p, peer)) in probes.iter_mut().zip(peers).enumerate() {
            if let Some(d) = p.tick() {
                tr.inbox.push_back((peer, d));
            }
            // `CL_CheckForResend`, every client frame: after the reconnect's `disconnect` (sent by the tick above),
            // the handshake starts again from `getchallenge`.
            let due = match p.resend_delay() {
                Resend::Now => true,
                Resend::After(s) => clock.now() - last_resend[k] >= f64::from(s),
                Resend::Never => false,
            };
            if due && matches!(p.state(), State::Connecting(_)) {
                last_resend[k] = clock.now();
                for d in p.resend() {
                    tr.inbox.push_back((peer, d));
                }
            }
        }
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut game, &mut tr, f);
        }
        for m in e.take_messages() {
            log.push((frame, m));
        }
        let tl = e.cvars().string("mp_timeleft");
        if timeleft.last().is_none_or(|(_, v)| *v != tl) {
            timeleft.push((frame, tl));
        }
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = peers.iter().position(|p| p.id == to.id).expect("a known peer");
            for reply in probes[k].receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
        // Both back and active on the next map for two seconds: done.
        if end.is_none() && activations.iter().all(|a| a.len() >= 2) {
            end = Some(frame + 200);
        }
        if end == Some(frame) {
            break;
        }
    }
    let r = report::snapshot();
    let named = |a: &[u64]| -> Vec<(&str, u64)> {
        a.iter().enumerate().filter(|(_, &n)| n > 0).map(|(i, n)| (csrs_abi::names::ENGINE_FUNCS[i], *n)).collect()
    };
    let (unsupported, refused, partial) = (named(&r.unsupported), named(&r.refused), named(&r.partial));
    let interesting: Vec<&(u32, String)> = log
        .iter()
        .filter(|(_, m)| ["CHANGE LEVEL", "changelevel", "RULES", "Error", "Started map", "Loading map", "intermission", "Game_Commencing"].iter().any(|s| m.contains(s)))
        .collect();
    let maps: Vec<Vec<String>> = probes
        .iter()
        .map(|p| p.log.iter().filter_map(|m| match &m.msg { Svc::ServerData(s) => Some(s.map.lossy()), _ => None }).collect())
        .collect();
    let reconnects: Vec<usize> = probes
        .iter()
        .map(|p| p.log.iter().filter(|m| matches!(&m.msg, Svc::StuffText(t) if t.bytes == b"reconnect\n")).count())
        .collect();
    eprintln!("map_change: log {interesting:#?}");
    // Everything the engine said in the three seconds after the first level change.
    if let Some(&(at, _)) = log.iter().find(|(_, m)| m.contains("CHANGE LEVEL")) {
        let around: Vec<&(u32, String)> = log.iter().filter(|(f, _)| (at..at + 300).contains(f)).collect();
        eprintln!("map_change: after the change {around:#?}");
    }
    for (k, p) in probes.iter().enumerate() {
        eprintln!("map_change: client {k} state {:?}", p.state());
    }
    eprintln!("map_change: mp_timeleft {timeleft:?}");
    eprintln!("map_change: activations {activations:?}, maps {maps:?}, reconnects read {reconnects:?}");
    eprintln!("map_change: calls ChangeLevel {}, IsMapValid {}, Info_RemoveKey {}, Cvar_DirectSet {}", r.calls[6], r.calls[110], r.calls[118], r.calls[137]);
    eprintln!("map_change: unsupported {unsupported:?}, refused {refused:?}, partial {partial:?}, world errors {:?}", e.world_errors());
    eprintln!("map_change: notes {:?}", r.notes.iter().filter(|n| n.contains("Cvar_DirectSet") || n.contains("ChangeLevel")).collect::<Vec<_>>());
    assert!(r.panics.is_empty(), "panics {:?}", r.panics);
    assert!(unsupported.is_empty(), "unsupported slots {unsupported:?}");
    assert_eq!(r.refused_total + r.refused_poisoned, 0, "refused calls {:?}", r.notes);
    assert_eq!(r.bad_args.iter().sum::<u64>(), 0, "bad arguments {:?}", r.notes);
    assert!(e.world_errors().is_empty(), "world errors {:?}", e.world_errors());
    assert!(r.calls[137] > 0, "mp_timeleft never set through Cvar_DirectSet");
    assert!(r.calls[110] >= 2, "the map cycle's lines were not checked");
    assert!(r.calls[118] >= 2, "the rules' minplayers and maxplayers were not removed");
    assert!(r.calls[6] >= 1, "the game never asked for a level change");
    assert!(log.iter().all(|(_, m)| !m.contains("Error")), "errors in the engine log");
    for k in 0..2 {
        assert_eq!(maps[k], ["de_dust2", "de_inferno"], "client {k}'s maps");
        assert!(reconnects[k] >= 1, "client {k} read no reconnect");
        assert_eq!(activations[k].len(), 2, "client {k}'s activations {:?}", activations[k]);
        assert!(probes[k].active(), "client {k} is not active on the next map");
        assert!(probes[k].read_errors.is_empty(), "{:?}", probes[k].read_errors);
    }
}
