// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R1 (review H1, H2): what one client sends must not stop the server.
//! - H1: 32 clients (the protocol maximum, `MAX_CLIENTS`; the review asked for 64) with the same name containing `..` join; C numbers duplicates by retrying a name its info
//!   string refuses, for ever. Each must end with a distinct, valid name, with every frame under 10 ms.
//! - H2: a consistency answer for another map's resource list (indices past the current list) must drop the client,
//!   as C does (`sv_custom.c:99-106`), and the server must go on.

mod common;

use common::{engine, map};
use csrs_delta::{NoEncoder, Tables};
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_engine::MemResources;
use csrs_game::{ClientId, ForceType};
use csrs_game_synth::{Synth, PLAYER_MODEL};
use csrs_msg::clc::Reply;
use csrs_probe::Probe;
use std::time::{Duration, Instant};

const DELTA_LST: &[u8] = include_bytes!("../../csrs-delta/tests/fixtures/synthetic-delta.lst");
const LUMP: &str = r#"{ "classname" "worldspawn" }
{ "classname" "info_player_start" "origin" "0 0 40" "angles" "0 0 0" }"#;

#[test]
fn thirty_two_clients_named_alike_with_dots_join_with_distinct_names() {
    // `MAX_CLIENTS` (`xash3d_types.h:21`): a client refuses a server with more slots (proposed departure, matrix R1).
    const N: usize = 32;
    let tables = Tables::from_delta_lst(DELTA_LST).unwrap();
    let mut e = engine(N as u8);
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    e.set_cvar("mp_consistency", "0");
    let mut g = Synth::default();
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    let mut net = NetServer::new(tables.clone(), N as u8);
    let mut tr = MemoryTransport::default();
    let mut clock = ManualClock(5.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let peer = |k: usize| Peer { id: k as u64 + 1, addr: [10, 0, (k / 200) as u8, (k % 200) as u8 + 1], port: 27005 };
    let mut probes: Vec<Probe> = (0..N).map(|k| Probe::new("\\name\\noob..\\rate\\100000\\cl_updaterate\\20", tables.clone(), 100 + k as i32)).collect();
    // One at a time: the duplicate check looks only at spawned players, so each joins after the last has spawned.
    let mut started = 0;
    let mut slowest = Duration::ZERO;
    for _ in 0..(N * 200) {
        if started == 0 || (started < N && probes[started - 1].active()) {
            for d in probes[started].start() {
                tr.inbox.push_back((peer(started), d));
            }
            started += 1;
        }
        for (k, p) in probes.iter_mut().enumerate().take(started) {
            if let Some(d) = p.tick() {
                tr.inbox.push_back((peer(k), d));
            }
        }
        clock.advance(0.01);
        if let Some(f) = timer.poll(clock.now()) {
            let t0 = Instant::now();
            net.frame(&mut e, &mut g, &mut tr, f);
            slowest = slowest.max(t0.elapsed());
        }
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = probes.iter().enumerate().position(|(k, _)| peer(k) == to).expect("a known peer");
            for r in probes[k].receive(&d) {
                tr.inbox.push_back((to, r));
            }
        }
        if started == N && probes.iter().all(Probe::active) {
            break;
        }
    }
    assert!(probes.iter().all(Probe::active), "every client signs on: {} active", probes.iter().filter(|p| p.active()).count());
    let names: Vec<String> = e.clients().iter().map(|c| c.name.clone()).collect();
    let mut sorted: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), N, "distinct names: {names:?}");
    for (ci, n) in names.iter().enumerate() {
        let stored = csrs_engine::info::value_for_key(&e.clients()[ci].net.userinfo, "name").to_owned();
        assert_eq!(&stored, n, "the slot's name is its userinfo name");
        assert!(!n.is_empty() && n.len() < 128 && !n.contains('\\') && !n.contains('"'), "valid name {n:?}");
    }
    assert_eq!(names.iter().filter(|n| *n == "noob..").count(), 1, "the first keeps its name: {names:?}");
    // shortcut: wall-clock bound in a test; a debug build of a 64-client frame is the slow case it guards.
    assert!(slowest < Duration::from_millis(10), "slowest frame {slowest:?}");
}

#[test]
fn a_consistency_answer_for_another_maps_list_drops_the_client_and_the_server_goes_on() {
    let tables = Tables::from_delta_lst(DELTA_LST).unwrap();
    let mut e = engine(4);
    let mut files = MemResources::default();
    files.files.insert("sound/doors/doormove1.wav".into(), b"x".to_vec());
    files.files.insert("sound/materials.txt".into(), b"C concrete\n".to_vec());
    e.set_resources(Box::new(files));
    e.set_delta(tables, Box::new(NoEncoder));
    let mut g = Synth::default();
    g.forced = vec![
        (ForceType::ExactFile, None, None, "doors/doormove1.wav".into()),
        (ForceType::ModelSpecifyBounds, Some([-32.0, -32.0, -40.0]), Some([32.0, 32.0, 40.0]), PLAYER_MODEL.into()),
    ];
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    assert_eq!(e.num_consistency(), 2);
    let len = e.resource_list().len();
    e.connect(&mut g, ClientId(0), "late").unwrap();
    // As many answers as this map checks, at indices of a longer list (the probe of the review: 351 of 55).
    let stale = [Reply::Hash { index: len as u32 + 296, value: 0 }, Reply::Hash { index: len as u32 + 300, value: 0 }];
    assert_eq!(e.consistency_response(&mut g, ClientId(0), &stale), Err("sent bad file data".into()));
    for _ in 0..10 {
        e.frame(&mut g);
    }
}
