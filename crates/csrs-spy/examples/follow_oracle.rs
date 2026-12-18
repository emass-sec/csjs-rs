// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: what `MOVETYPE_FOLLOW` does in the C engine, read from a call log. ReGameDLL attaches every carried
//! weapon to its player with `MOVETYPE_FOLLOW` (`aiment` = the player, `v_angle` zero). The engine relinks a
//! following entity once per frame in `SV_Physics_Follow` (`sv_phys.c:1197-1216`), and each relink calls the game's
//! `SetAbsBox`, which the call log records with the entity's origin. The rule ported in `csrs-engine` is
//! "origin = parent origin + v_angle". This checks it against every logged relink of a `weapon_*` entity: its
//! origin must equal, bit for bit, the origin its player had at the player's latest relink. It also reports
//! whether each weapon kept to one player.
//!
//! Usage: `follow_oracle <calllog.jsonl>...`. Prints counts and slot numbers only.

use std::collections::BTreeMap;

use serde_json::Value;

fn v3(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32])
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: follow_oracle <calllog.jsonl>...");
        std::process::exit(2);
    }
    let mut failed = false;
    for path in paths {
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let mut player: BTreeMap<u32, [f32; 3]> = BTreeMap::new();
        let mut owner: BTreeMap<u32, BTreeMap<u32, u32>> = BTreeMap::new();
        let (mut relinks, mut matched, mut unmatched_far, mut ambiguous) = (0u32, 0u32, 0u32, 0u32);
        let mut examples = Vec::new();
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if v["fn"] != "dll.SetAbsBox" || v["k"] != "call" {
                continue;
            }
            let Some(e) = v["a"]["e"].as_str() else { continue };
            let Some((slot, class)) = e.split_once(':') else { continue };
            let slot: u32 = slot.split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let Some(org) = v3(&v["r"]["org"]) else { continue };
            if class == "player" {
                player.insert(slot, org);
                continue;
            }
            if !class.starts_with("weapon_") {
                continue;
            }
            relinks += 1;
            let hits: Vec<u32> = player.iter().filter(|(_, o)| o.iter().zip(org.iter()).all(|(a, b)| a.to_bits() == b.to_bits())).map(|(s, _)| *s).collect();
            match hits.as_slice() {
                [p] => {
                    matched += 1;
                    *owner.entry(slot).or_default().entry(*p).or_default() += 1;
                }
                [] => {
                    unmatched_far += 1;
                    if examples.len() < 5 {
                        examples.push(format!("slot {slot} ({class})"));
                    }
                }
                _ => ambiguous += 1,
            }
        }
        let switched = owner.values().filter(|m| m.len() > 1).count();
        println!("{path}: weapon relinks {relinks}: at their player's origin {matched}, no player there {unmatched_far}, two players there {ambiguous}; weapons {} (followed more than one player: {switched})", owner.len());
        if !examples.is_empty() {
            println!("  not at a player: {}", examples.join(", "));
        }
        if relinks == 0 || matched == 0 {
            failed = true;
        }
    }
    if failed {
        eprintln!("NOTHING COMPARED");
        std::process::exit(1);
    }
}
