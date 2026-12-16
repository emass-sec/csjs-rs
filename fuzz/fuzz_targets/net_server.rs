// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: the server's network input, once a client is fully in the game. The headless probe (`csrs-probe`,
//! S3's client-side code) first joins honestly over the memory transport: handshake, `new`, `sendres` (with a
//! consistency list, answered), `spawn`, `begin`, and a few acknowledged snapshots, so the server holds a frame
//! history and deltas against it. Then the input interleaves:
//! - raw datagrams from the client's address and from strangers (the out-of-band and netchan front doors);
//! - arbitrary bytes inside the client's own netchan, reliable and unreliable, so they reach the `clc` reader, the
//!   sign-on machine, `clc_move`/`clc_delta` (frame history, baseline selection), `clc_fileconsistency` and
//!   `setinfo`;
//! - honest client frames between them (the snapshot path keeps running) and clock jumps (rate, choke, timeouts).
//!
//! Invariants: no panic, bounded output per frame, the engine's state hash is computable after every frame, and
//! every in-band datagram the server sends is one the probe's netchan accepts or rejects without panicking.
#![no_main]
use csrs_delta::{NoEncoder, Tables};
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::HostTimer;
use csrs_engine::{Engine, MemResources, Settings};
use csrs_game::{ForceType, NativeStore};
use csrs_game_synth::{Synth, PLAYER_MODEL};
use csrs_probe::{Command, Probe};
use libfuzzer_sys::fuzz_target;

const DELTA_LST: &[u8] = include_bytes!("../../crates/csrs-delta/tests/fixtures/synthetic-delta.lst");
const SOUND: &str = "doors/doormove1.wav";

fn chunk<'a>(it: &mut &'a [u8]) -> &'a [u8] {
    let Some((&n, rest)) = it.split_first() else { return &[] };
    let n = (n as usize).min(rest.len());
    let (a, b) = rest.split_at(n);
    *it = b;
    a
}

fn byte(it: &mut &[u8]) -> u8 {
    let Some((&b, rest)) = it.split_first() else { return 0 };
    *it = rest;
    b
}

fn map() -> Vec<u8> {
    let mut b = csrs_bsp::testkit::Builder::minimal();
    b.entities = br#"{ "classname" "worldspawn" }
{ "classname" "info_player_start" "origin" "0 0 40" }
{ "classname" "func_door" "model" "*1" "speed" "100" "wait" "1" }"#
        .to_vec();
    b.entities.push(0);
    b.bytes()
}

struct Rig {
    e: Engine<NativeStore>,
    g: Synth,
    net: NetServer,
    tr: MemoryTransport,
    timer: HostTimer,
    now: f64,
    probe: Probe,
    peer: Peer,
}

impl Rig {
    fn frame(&mut self) {
        self.now += 0.0100001;
        if let Some(f) = self.timer.poll(self.now) {
            self.net.frame(&mut self.e, &mut self.g, &mut self.tr, f);
            let _ = self.e.state_hash();
        }
        let out = std::mem::take(&mut self.tr.outbox);
        assert!(out.len() <= 64, "unbounded output: {}", out.len());
        for (to, d) in out {
            if to == self.peer {
                for r in self.probe.receive(&d) {
                    self.tr.inbox.push_back((self.peer, r));
                }
            }
        }
    }
    fn client_frame(&mut self) {
        if let Some(d) = self.probe.tick() {
            self.tr.inbox.push_back((self.peer, d));
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let mut it = data;
    static TABLES: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    let tables = TABLES.get_or_init(|| Tables::from_delta_lst(DELTA_LST).expect("fixture")).clone();
    let mut e = Engine::new(NativeStore::new(256), Settings { max_clients: 2, max_edicts: 256, ..Settings::default() }, i32::from(byte(&mut it)));
    let mut files = MemResources::default();
    files.files.insert(format!("sound/{SOUND}"), b"server copy".to_vec());
    e.set_resources(Box::new(files));
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let mut g = Synth::default();
    g.forced = vec![
        (ForceType::ExactFile, None, None, SOUND.into()),
        (ForceType::ModelSpecifyBounds, Some([-32.0; 3]), Some([32.0; 3]), PLAYER_MODEL.into()),
    ];
    e.load_map(&mut g, "fuzz", &map()).expect("testkit map");
    let now = 10.0;
    let peer = Peer { id: 1, addr: [10, 0, 0, 1], port: 27005 };
    let mut probe = Probe::new("\\name\\f\\rate\\100000\\cl_updaterate\\100", tables.clone(), 3);
    probe.set_files(Box::new(|p| (p == format!("sound/{SOUND}")).then(|| b"server copy".to_vec())));
    let mut rig = Rig { e, g, net: NetServer::new(tables, 2), tr: MemoryTransport::default(), timer: HostTimer::new(now, 100.0), now, probe, peer };
    for d in rig.probe.start() {
        rig.tr.inbox.push_back((peer, d));
    }
    // The honest join, then a few acknowledged frames so deltas are in use.
    let mut after = 0;
    for _ in 0..80 {
        rig.client_frame();
        rig.frame();
        after += usize::from(rig.probe.active());
        if after > 4 {
            break;
        }
    }
    assert!(rig.probe.active(), "the harness must reach the game: {:?}", rig.probe.sent_commands);
    let mut ops = 0;
    while !it.is_empty() && ops < 300 {
        ops += 1;
        match byte(&mut it) % 8 {
            0 => rig.tr.inbox.push_back((peer, chunk(&mut it).to_vec())),
            1 => {
                let a = [10, 0, 0, byte(&mut it) % 4];
                rig.tr.inbox.push_back((Peer { id: u64::from(a[3]) + 2, addr: a, port: 27005 }, chunk(&mut it).to_vec()));
            }
            2 => {
                let p = chunk(&mut it).to_vec();
                if let Some(d) = rig.probe.transmit_raw(&[], &p) {
                    rig.tr.inbox.push_back((peer, d));
                }
            }
            3 => {
                let p = chunk(&mut it).to_vec();
                if let Some(d) = rig.probe.transmit_raw(&p, &[]) {
                    rig.tr.inbox.push_back((peer, d));
                }
            }
            4 => rig.now += f64::from(byte(&mut it)) * 0.25,
            5 => {
                let b = chunk(&mut it);
                let at = |i: usize| f32::from(*b.get(i).unwrap_or(&0) as i8);
                rig.probe.set_command(Command {
                    msec: *b.first().unwrap_or(&10),
                    viewangles: [at(1) * 1.4, at(2) * 1.4, 0.0],
                    forwardmove: at(3) * 4.0,
                    sidemove: at(4) * 4.0,
                    upmove: at(5) * 4.0,
                    buttons: u16::from(*b.get(6).unwrap_or(&0)) | (u16::from(*b.get(7).unwrap_or(&0)) << 8),
                    ..Command::default()
                });
                rig.client_frame();
            }
            6 => rig.client_frame(),
            _ => {}
        }
        rig.frame();
    }
});
