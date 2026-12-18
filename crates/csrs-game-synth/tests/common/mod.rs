// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared helpers: the testkit map with a chosen entity lump, engine set-up, a second store representation, and a
//! game that runs a closure inside an event.
#![allow(dead_code)]

use csrs_engine::{Cx, Engine, Settings};
use csrs_game::{ClientId, EntityId, EntityStore, Game, NativeRecord, Query, NativeStore, PlayerMoveState, Record, Spawned, UserCmd};

/// `csrs_bsp::testkit::Builder::minimal` (a 128-unit floor at z = 0 and one inline model `*1`) with `lump` as its
/// entity text.
pub fn map(lump: &str) -> Vec<u8> {
    let mut b = csrs_bsp::testkit::Builder::minimal();
    b.entities = lump.as_bytes().to_vec();
    // The loader wants at least 32 bytes of entity text (`csrs-bsp`'s lump minimum).
    while b.entities.len() < 40 {
        b.entities.push(b'\n');
    }
    b.entities.push(0);
    b.bytes()
}

pub fn settings(max_clients: u8) -> Settings {
    Settings { max_clients, ..Settings::default() }
}

pub fn engine(max_clients: u8) -> Engine<NativeStore> {
    Engine::new(NativeStore::new(1365), settings(max_clients), 1234)
}

/// A second store representation: fixed capacity allocated up front in chunks that never move (the property a
/// C-backed store needs, since C keeps pointers into it), against the native store's growable `Vec`. The engine
/// must behave identically on both (S5 coexistence: the engine is generic over the store, decision G1).
#[derive(Debug)]
pub struct ChunkedStore {
    chunks: Vec<Box<[NativeRecord]>>,
    len: usize,
    strings: csrs_game::StringPool,
}

const CHUNK: usize = 64;

impl ChunkedStore {
    pub fn new(capacity: usize) -> Self {
        let n = capacity.div_ceil(CHUNK);
        let chunks = (0..n)
            .map(|_| {
                (0..CHUNK)
                    .map(|_| {
                        let mut r = NativeRecord::default();
                        r.reset();
                        r
                    })
                    .collect::<Vec<_>>()
                    .into_boxed_slice()
            })
            .collect();
        ChunkedStore { chunks, len: 0, strings: csrs_game::StringPool::default() }
    }
}

impl EntityStore for ChunkedStore {
    type Rec = NativeRecord;
    fn len(&self) -> usize {
        self.len
    }
    fn capacity(&self) -> usize {
        self.chunks.len() * CHUNK
    }
    fn grow_to(&mut self, n: usize) {
        for i in self.len..n.min(self.capacity()) {
            self.chunks[i / CHUNK][i % CHUNK].reset();
        }
        self.len = self.len.max(n.min(self.capacity()));
    }
    fn get(&self, i: usize) -> Option<&NativeRecord> {
        (i < self.len).then(|| &self.chunks[i / CHUNK][i % CHUNK])
    }
    fn get_mut(&mut self, i: usize) -> Option<&mut NativeRecord> {
        (i < self.len).then(|| &mut self.chunks[i / CHUNK][i % CHUNK])
    }
}

impl csrs_game::StringStore for ChunkedStore {
    fn alloc_bytes(&mut self, s: &[u8]) -> csrs_game::StrId {
        self.strings.alloc(s)
    }
    fn string_bytes(&self, s: csrs_game::StrId) -> std::borrow::Cow<'_, [u8]> {
        std::borrow::Cow::Borrowed(self.strings.get(s))
    }
    fn clear_strings(&mut self) {
        self.strings.clear();
    }
}

pub type Hook = Box<dyn for<'a> FnMut(&mut Cx<'a, NativeStore>, &mut Vec<String>)>;
pub type ThinkHook = Box<dyn for<'a> FnMut(&mut Cx<'a, NativeStore>, EntityId, &mut Vec<String>)>;

/// A game for engine-level tests: every lump class is known and kept; `on_frame` runs at `StartFrame`; every event
/// is written to `log`.
pub struct FnGame {
    pub log: Vec<String>,
    pub on_frame: Option<Hook>,
    pub on_think: Option<ThinkHook>,
    /// Log `Blocked` events.
    pub on_blocked: bool,
}

impl FnGame {
    pub fn new() -> Self {
        FnGame { log: Vec::new(), on_frame: None, on_think: None, on_blocked: false }
    }
}

impl<'a> Game<Cx<'a, NativeStore>> for FnGame {
    fn create(&mut self, _cx: &mut Cx<'a, NativeStore>, e: EntityId, classname: &str) -> bool {
        self.log.push(format!("create {e} {classname}"));
        true
    }
    fn spawn(&mut self, _cx: &mut Cx<'a, NativeStore>, e: EntityId) -> Spawned {
        self.log.push(format!("spawn {e}"));
        Spawned::Keep
    }
    fn cmd_start(&mut self, cx: &mut Cx<'a, NativeStore>, c: ClientId, cmd: &UserCmd, seed: u32) {
        self.log.push(format!("cmd {} msec {} fwd {} seed {} t {}", c.0, cmd.msec, cmd.forwardmove, seed as i32, cx.time()));
    }
    fn client_disconnect(&mut self, _cx: &mut Cx<'a, NativeStore>, c: ClientId) {
        self.log.push(format!("disconnect {}", c.0));
    }
    fn client_kill(&mut self, _cx: &mut Cx<'a, NativeStore>, c: ClientId) {
        self.log.push(format!("kill {}", c.0));
    }
    fn start_frame(&mut self, cx: &mut Cx<'a, NativeStore>) {
        self.log.push("start_frame".into());
        if let Some(f) = self.on_frame.as_mut() {
            f(cx, &mut self.log);
        }
    }
    fn think(&mut self, cx: &mut Cx<'a, NativeStore>, e: EntityId) {
        self.log.push(format!("think {e}"));
        if let Some(f) = self.on_think.as_mut() {
            f(cx, e, &mut self.log);
        }
    }
    fn touch(&mut self, _cx: &mut Cx<'a, NativeStore>, e: EntityId, other: EntityId, _t: &csrs_game::TraceResult) {
        self.log.push(format!("touch {e} {other}"));
    }
    fn blocked(&mut self, _cx: &mut Cx<'a, NativeStore>, e: EntityId, other: EntityId) {
        if self.on_blocked {
            self.log.push(format!("blocked {e} {other}"));
        }
    }
    fn entity_freed(&mut self, _cx: &mut Cx<'a, NativeStore>, old: EntityId) {
        self.log.push(format!("freed {old}"));
    }
    fn player_move(&mut self, _cx: &mut Cx<'a, NativeStore>, _c: ClientId, _mv: &mut PlayerMoveState) {}
}

/// The game data folder for the real-map tests, or `None` to skip them. With `CSRS_REQUIRE_INPUTS` set, a missing
/// folder fails instead (S4-R A4).
pub fn game_data() -> Option<std::path::PathBuf> {
    let d = std::env::var_os("GAME_DATA").map(std::path::PathBuf::from).filter(|p| p.join("cstrike/maps").is_dir());
    assert!(d.is_some() || std::env::var_os("CSRS_REQUIRE_INPUTS").is_none(), "GAME_DATA is required (CSRS_REQUIRE_INPUTS is set)");
    d
}

/// A test that ends without running because an input is missing: stderr, and a line in `$CSRS_SKIP_LOG` when set
/// (`scripts/test-all.sh` counts it as skipped, not passed; S4-R A4).
#[allow(dead_code)]
pub fn skipped(test: &str, why: &str) {
    eprintln!("{test}: {why}: skipped");
    if let Some(path) = std::env::var_os("CSRS_SKIP_LOG") {
        use std::io::Write;
        let f = std::fs::OpenOptions::new().create(true).append(true).open(path);
        // One write per line, so tests skipping at once on other threads do not interleave (O_APPEND).
        let line = format!("{test}\t{why}\n");
        assert!(f.and_then(|mut f| f.write_all(line.as_bytes())).is_ok(), "CSRS_SKIP_LOG could not be written");
    }
}
