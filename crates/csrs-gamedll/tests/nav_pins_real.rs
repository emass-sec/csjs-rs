// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R6 with the real library: the pinned `de_dust2` mesh of the zBot profile with **one byte changed** is
//! refused before ReGameDLL's loader sees it. The game's `CCSBotManager::ServerActivate` loads the mesh at map load
//! (`dlls/bot/cs_bot_manager.cpp:232-239`, through `LOAD_FILE_FOR_ME`), and reports it missing; the adapter's note
//! names the refusal. The unchanged pinned mesh loads in `tests/bots.rs` ("no navigation analysis: the mesh
//! loaded"). One library per process, so this is its own test binary.
//!
//! Inputs as `tests/bots.rs`: `CSRS_GAMEDLL`, `GAME_DATA`, `CSRS_BOT_DATA` (never committed). i686 Linux only.
#![cfg(all(target_os = "linux", target_arch = "x86"))]

use std::path::PathBuf;

use csrs_engine::Resources;
use csrs_engine::{Engine, Settings};
use csrs_gamedll::{report, CEdictStore, CGame, Config};
use csrs_host::files::DirResources;

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

/// The profile's files, with one byte of every `.nav` flipped.
struct OneByteChanged(DirResources);

impl Resources for OneByteChanged {
    fn load(&self, path: &str) -> Option<Vec<u8>> {
        let mut b = self.0.load(path)?;
        if path.to_ascii_lowercase().ends_with(".nav") {
            let i = b.len() / 2;
            b[i] ^= 0x01;
        }
        Some(b)
    }
    fn size(&self, path: &str) -> Option<u64> {
        self.0.size(path)
    }
    fn load_config(&self, path: &str) -> Option<Vec<u8>> {
        self.0.load_config(path)
    }
    fn describe(&self) -> String {
        self.0.describe()
    }
    fn load_all(&self, path: &str) -> Vec<Vec<u8>> {
        self.0.load_all(path)
    }
}

#[test]
fn a_pinned_mesh_with_one_changed_byte_is_refused_before_the_real_library_reads_it() {
    let required = std::env::var_os("CSRS_REQUIRE_INPUTS").is_some();
    let (Some(lib), Some(data), Some(bot_data)) = (env_path("CSRS_GAMEDLL"), env_path("GAME_DATA"), env_path("CSRS_BOT_DATA")) else {
        assert!(!required, "CSRS_GAMEDLL, GAME_DATA and CSRS_BOT_DATA are required (CSRS_REQUIRE_INPUTS is set)");
        csrs_gamedll::report::skipped(module_path!(), "CSRS_GAMEDLL, GAME_DATA or CSRS_BOT_DATA not set");
        return;
    };
    let res = DirResources::open(&data).expect("game data").with_game_dir(&bot_data);
    assert!(res.load("maps/de_dust2.nav").is_some(), "the profile holds the pinned mesh");
    let max_edicts = res.game_info().max_edicts;
    let mut store = CEdictStore::new(max_edicts, 1 << 16).unwrap();
    let mut game = CGame::open(&lib, &mut store, Config { filesystem: env_path("CSRS_FS_STDIO"), ..Config::default() }).expect("load the library");
    let mut e = Engine::new(store, Settings { max_clients: 8, max_edicts, ..Settings::default() }, 11);
    e.set_legacy_hooks(game.legacy_hooks());
    e.set_resources(Box::new(OneByteChanged(res)));
    e.init(&mut game);
    assert_eq!(e.cvars().string("bot_enable"), "1", "the zBot profile allows bots");
    let bsp = std::fs::read(data.join("cstrike/maps/de_dust2.bsp")).expect("de_dust2");
    e.load_map(&mut game, "de_dust2", &bsp).expect("load de_dust2");
    for _ in 0..10 {
        e.frame(&mut game);
    }
    let msgs = e.take_messages();
    let notes = report::snapshot().notes;
    eprintln!("nav_pins_real: notes {notes:?}; game messages {:?}", msgs.iter().filter(|m| m.contains("nav")).collect::<Vec<_>>());
    assert!(notes.iter().any(|n| n.contains("refused navigation mesh maps") && n.contains("de_dust2.nav")), "{notes:?}");
    assert!(msgs.iter().any(|m| m.contains("Navigation file not found")), "the game read the mesh as missing: {msgs:?}");
}
