// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R3: lag compensation. Two headless probes play the synthetic game; the second player runs back and forth at
//! 250 units/s, so where it was differs from where it is. While the first client's command runs (`cl_lc 1`), the
//! game must see the second player where the first client last saw it, and after the command exactly where it is.

mod common;

use common::{engine, map};
use csrs_delta::{NoEncoder, Tables};
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_game::ClientId;
use csrs_game_synth::Synth;
use csrs_probe::{Command, Probe};

/// [`Synth::origins_seen`].
type Seen = Vec<(bool, ClientId, Vec<Option<[f32; 3]>>)>;

const IN_FORWARD: u16 = 1 << 3;
const IN_BACK: u16 = 1 << 4;
const DELTA_LST: &[u8] = include_bytes!("../../csrs-delta/tests/fixtures/synthetic-delta.lst");

/// Runs two probes for 3 s with `sv_unlag` set as given and the shooter's datagrams to the server held `delay` ticks
/// of 10 ms; returns what the game saw (see [`Synth::origins_seen`]) and the engine's messages. `fault`: the engine
/// puts rewound players back off by 1/8 unit (the restoration checks' negative control).
fn session(unlag: &str, delay: usize, fault: bool) -> (Seen, Vec<String>, Vec<String>) {
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture tables");
    let mut e = engine(4);
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let mut g = Synth::default();
    let lump = r#"{ "classname" "worldspawn" }
{ "classname" "info_player_start" "origin" "0 0 40" "angles" "0 0 0" }
{ "classname" "info_player_start" "origin" "200 0 40" "angles" "0 0 0" }"#;
    e.load_map(&mut g, "synth", &map(lump)).unwrap();
    e.set_cvar("sv_unlag", unlag);
    e.set_move_log(true);
    if fault {
        e.inject_unlag_restore_fault();
    }
    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peers = [Peer { id: 9, addr: [10, 0, 0, 9], port: 27005 }, Peer { id: 10, addr: [10, 0, 0, 10], port: 27005 }];
    let mut probes = [
        Probe::new("\\name\\shooter\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1", tables.clone(), 77),
        Probe::new("\\name\\target\\rate\\100000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\0", tables, 78),
    ];
    for (p, peer) in probes.iter_mut().zip(peers) {
        for d in p.start() {
            tr.inbox.push_back((peer, d));
        }
    }
    let mut held: std::collections::VecDeque<(usize, Peer, Vec<u8>)> = Default::default();
    let mut clock = ManualClock(50.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    for frame in 0..300 {
        if frame == 150 {
            g.record_origins = true;
        }
        for (k, (p, peer)) in probes.iter_mut().zip(peers).enumerate() {
            if p.active() {
                let run = if k == 1 { if frame % 100 < 50 { 250.0 } else { -250.0 } } else { 0.0 };
                p.set_command(Command { msec: 10, forwardmove: run, buttons: if run > 0.0 { IN_FORWARD } else if run < 0.0 { IN_BACK } else { 0 }, ..Command::default() });
            }
            if let Some(d) = p.tick() {
                if k == 0 {
                    held.push_back((frame + delay, peer, d));
                } else {
                    tr.inbox.push_back((peer, d));
                }
            }
        }
        while held.front().is_some_and(|h| h.0 <= frame) {
            let (_, peer, d) = held.pop_front().unwrap();
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.010);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut g, &mut tr, f);
        }
        for (to, d) in std::mem::take(&mut tr.outbox) {
            let k = peers.iter().position(|p| p.id == to.id).unwrap();
            for reply in probes[k].receive(&d) {
                tr.inbox.push_back((to, reply));
            }
        }
    }
    assert!(probes.iter().all(|p| p.active()));
    let log = e.take_move_log();
    (g.origins_seen, e.take_messages(), log)
}

/// The move log's rewind counters over a session (players moved, put back, left where the game put them, put back
/// but not bit-exact); each line must list its commands' msec and no clock-gate refusal.
fn rewind_counts(log: &[String]) -> [u64; 4] {
    let mut sum = [0u64; 4];
    for l in log {
        let lc = l.split("\"lc\":[").nth(1).and_then(|x| x.split(']').next()).expect("lc field");
        for (k, v) in lc.split(',').enumerate() {
            sum[k] += v.parse::<u64>().expect("a count");
        }
        assert!(l.contains("\"ms\":[") && l.contains("\"refused\":0"), "{l}");
    }
    sum
}

/// The target's origin as each of its own commands left it, and the shooter's views of it in between.
fn views(seen: &Seen, delay: f32) -> (usize, usize, usize) {
    let (shooter, target) = (ClientId(0), ClientId(1));
    let mut last_own: Option<[f32; 3]> = None;
    let (mut rewound, mut current, mut own) = (0, 0, 0);
    for (post, c, origins) in seen {
        let Some(t) = origins[1] else { continue };
        if *c == target {
            if !*post {
                // Nothing but its own commands moves the target: it starts each where the last one left it, so a
                // rewind was put back exactly.
                if let Some(o) = last_own {
                    assert_eq!(t, o, "the target was not put back where its last command left it");
                    own += 1;
                }
            } else {
                last_own = Some(t);
            }
        } else if *c == shooter && !*post {
            let Some(o) = last_own else { continue };
            if t == o {
                current += 1;
            } else {
                // Rewound along its run (x), by no more than the shooter's latency and interpolation time allow.
                assert!(t[1] == o[1] && t[2] == o[2] && (t[0] - o[0]).abs() <= 250.0 * (delay + 0.06), "rewound to {t:?} from {o:?}");
                rewound += 1;
            }
        }
    }
    (rewound, current, own)
}

#[test]
fn a_lag_compensated_command_sees_the_other_player_where_its_client_saw_it_and_it_is_put_back_exactly() {
    for delay in [0, 10] {
        let (seen, messages, log) = session("1", delay, false);
        let (rewound, current, own) = views(&seen, delay as f32 * 0.01);
        eprintln!("delay {delay}: rewound {rewound}, current {current}, own {own}");
        assert!(rewound > 100 && own > 100, "delay {delay}: rewound {rewound}, current {current}, own {own}");
        assert!(!messages.iter().any(|m| m.contains("lag compensation")), "{messages:?}");
        // The move log (PT phase 2 diagnostics) counts the same: every rewound player put back, none left.
        let [moved, back, left, inexact] = rewind_counts(&log);
        assert!(moved > 100 && back == moved && left == 0 && inexact == 0, "delay {delay}: moved {moved}, put back {back}, left {left}, inexact {inexact}");
    }
}

#[test]
fn with_sv_unlag_0_nothing_is_rewound() {
    let (seen, _, log) = session("0", 10, false);
    let (rewound, current, own) = views(&seen, 0.1);
    assert!(rewound == 0 && current > 100 && own > 100, "rewound {rewound}, current {current}, own {own}");
    assert!(!log.is_empty() && rewind_counts(&log) == [0, 0, 0, 0]);
}

/// The negative control for both restoration checks: a restore that is off by 1/8 unit is seen by the move log's
/// bit-exact comparison on every put-back, and by the game-side check that the target starts each command where its
/// last one left it.
#[test]
fn a_restore_that_is_not_exact_is_detected() {
    let (seen, _, log) = session("1", 10, true);
    let [moved, back, left, inexact] = rewind_counts(&log);
    assert!(moved > 100 && back == moved && left == 0 && inexact == back, "moved {moved}, put back {back}, left {left}, inexact {inexact}");
    assert!(std::panic::catch_unwind(|| views(&seen, 0.1)).is_err(), "the game-side check missed the inexact restore");
}
