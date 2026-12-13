// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6a: the movement code's clock, the C engine against the Rust engine.
//!
//!   pm_time_source <pmove-v2.bin>...
//!
//! The movement code reads one clock, in one place: `PM_CheckStuck` lets a stuck player be pushed out at most once
//! per `PM_CHECKSTUCK_MINTIME` (0.05 s) per player and side, timed by `pmove->Sys_FloatTime`, kept as a `float`.
//! The C engine gives it `Sys_DoubleTime` = `Platform_DoubleTime` (`sv_pmove.c:465`, `common/system.c:69-72`,
//! `platform/posix/sys_posix.c:108-122`): `CLOCK_MONOTONIC`, seconds since the machine booted. The Rust engine
//! gives it simulation time (`csrs-engine/src/cx.rs`, `MoveWorld::real_time`).
//!
//! For every server `PM_Move` that asked for the time, the stream holds the value C returned, the call's
//! `gpGlobals->time` (the client's `timebase`: simulation time) and what C decided (a `StuckTouch` after the time
//! query means the push went ahead). This replays each player's decisions with the rule and both clocks:
//! - with the recorded clock, the decisions must equal the recorded ones (the rule is understood);
//! - with simulation time, the differences are what the Rust choice changes.
//!
//! Prints counts and times only.

use std::collections::BTreeMap;

use csrs_spy::pmq::Fn;
use csrs_spy::stream::{events, Event};

const MINTIME: f64 = 0.05;

#[derive(Default)]
struct Side {
    last: f32,
}

impl Side {
    /// The C rule (`pm_shared.c`'s `PM_CheckStuck`): blocked while the last push is not `MINTIME` old; otherwise
    /// the time is kept and the push goes ahead.
    fn decide(&mut self, now: f32) -> bool {
        if f64::from(self.last) >= f64::from(now) - MINTIME {
            return false;
        }
        self.last = now;
        true
    }
}

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    assert!(!files.is_empty(), "usage: pm_time_source <pmove-v2.bin>...");
    for path in files {
        let bytes = std::fs::read(&path).expect("stream");
        let (mut checks, mut recorded_go, mut rule_equal, mut sim_equal) = (0u64, 0u64, 0u64, 0u64);
        let (mut min_wall, mut max_wall) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut offsets: Vec<f64> = Vec::new();
        let mut wall_side: BTreeMap<i32, Side> = BTreeMap::new();
        let mut sim_side: BTreeMap<i32, Side> = BTreeMap::new();
        let mut first_difference: Option<(u32, f32)> = None;
        // First pass: the run's offset between C's clock and simulation time (the boot-time part).
        let mut offset: Option<f64> = None;
        for e in events(&bytes) {
            let Event::Call(c) = e else { continue };
            if let Some(q) = c.queries.iter().find(|q| q.fn_id == Fn::SysFloatTime as u16 && q.result.len() >= 8) {
                if c.entry == 1 && c.server != 0 {
                    offset = Some(f64::from_le_bytes(q.result[..8].try_into().unwrap()) - f64::from(c.time));
                    break;
                }
            }
        }
        let offset = offset.unwrap_or(0.0);
        let mut shifted_side: BTreeMap<i32, Side> = BTreeMap::new();
        let mut shifted_equal = 0u64;
        for e in events(&bytes) {
            let Event::Call(c) = e else { continue };
            if c.entry != 1 || c.server == 0 {
                continue;
            }
            let mut qs = c.queries.clone();
            qs.sort_by_key(|q| q.ordinal);
            for (k, q) in qs.iter().enumerate() {
                if q.fn_id != Fn::SysFloatTime as u16 || q.result.len() < 8 {
                    continue;
                }
                let wall = f64::from_le_bytes(q.result[..8].try_into().unwrap());
                // C keeps it as a float (`float fTime = pmove->Sys_FloatTime()`).
                let wall32 = wall as f32;
                // The push went ahead if the movement code touched the blocker next.
                let went = qs[k + 1..].iter().take_while(|n| n.fn_id != Fn::SysFloatTime as u16).any(|n| n.fn_id == Fn::StuckTouch as u16);
                checks += 1;
                recorded_go += u64::from(went);
                min_wall = min_wall.min(wall);
                max_wall = max_wall.max(wall);
                offsets.push(wall - f64::from(c.time));
                let by_rule = wall_side.entry(c.player_index).or_default().decide(wall32);
                rule_equal += u64::from(by_rule == went);
                // Simulation time moved by the run's constant offset, then rounded to float as C does.
                let by_shifted = shifted_side.entry(c.player_index).or_default().decide((f64::from(c.time) + offset) as f32);
                shifted_equal += u64::from(by_shifted == went);
                let by_sim = sim_side.entry(c.player_index).or_default().decide(c.time);
                sim_equal += u64::from(by_sim == went);
                if by_sim != went && first_difference.is_none() {
                    first_difference = Some((c.seq, c.time));
                }
            }
        }
        let name = std::path::Path::new(&path).parent().and_then(|p| p.file_name()).map_or(path.clone(), |n| n.to_string_lossy().into_owned());
        if checks == 0 {
            println!("{name}: no stuck checks");
            continue;
        }
        offsets.sort_by(f64::total_cmp);
        // The float step of the recorded clock at its size: how coarse C's 50 ms window was on that machine.
        let ulp = f64::from(f32::from_bits((max_wall as f32).to_bits() + 1) - max_wall as f32);
        println!(
            "{name}: {checks} stuck checks, {recorded_go} pushes; clock {min_wall:.0}-{max_wall:.0} s (float step {ulp:.4} s); clock - sim time {:.1} s, spread {:.1} ms; rule with C's clock {rule_equal}/{checks} equal; with sim time {sim_equal}/{checks} equal; with sim time + offset as float {shifted_equal}/{checks} equal{}",
            offsets[0],
            (offsets[offsets.len() - 1] - offsets[0]) * 1000.0,
            first_difference.map_or(String::new(), |(s, t)| format!(", first difference at call {s} (sim {t:.3} s)"))
        );
    }
}
