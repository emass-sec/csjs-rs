// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6a: `csrs_world::studio::studio_bounds` against the C client's own `Mod_GetStudioBounds`.
//!
//!   studio_bounds <resources.tsv> <game-data root>
//!
//! For a model the game forces with a box, the unmodified client computes its copy's studio bounds with the C
//! function and sends them in `clc_fileconsistency` (`cl_parse.c:1663`). `verify_capture --resources` writes those
//! answers next to the resource list; this recomputes each box from the same file and compares bit for bit.
//! The files are looked up as the engine does: `cstrike/` first, then `valve/`, names compared without case.
//! Prints names, counts and boxes only (no file contents); exit 1 on any difference.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use csrs_world::studio::studio_bounds;

fn find(root: &Path, name: &str) -> Option<PathBuf> {
    for dir in ["cstrike", "valve"] {
        let mut at = root.join(dir);
        for part in name.split('/') {
            let entry = std::fs::read_dir(&at).ok()?.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part));
            match entry {
                Some(e) => at = e.path(),
                None => {
                    at = PathBuf::new();
                    break;
                }
            }
        }
        if at.is_file() {
            return Some(at);
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [tsv, root] = args.as_slice() else { panic!("usage: studio_bounds <resources.tsv> <game-data root>") };
    let text = std::fs::read_to_string(tsv).expect("resources.tsv");
    // Answers name resources by their position in the list (`sv_custom.c:95-130`), not by the per-type index the
    // resource lines carry.
    let mut names: HashMap<(String, String), String> = HashMap::new();
    let mut position: HashMap<String, usize> = HashMap::new();
    let (mut equal, mut differ, mut missing) = (0, 0, 0);
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.first() {
            Some(&"resource") if f.len() >= 7 => {
                let p = position.entry(f[1].to_string()).or_insert(0);
                names.insert((f[1].to_string(), p.to_string()), f[6].to_string());
                *p += 1;
            }
            Some(&"consistency") if f.len() == 10 && f[3] == "bounds" => {
                let Some(name) = names.get(&(f[1].to_string(), f[2].to_string())) else {
                    println!("list {} index {}: no such resource", f[1], f[2]);
                    missing += 1;
                    continue;
                };
                let client: Vec<f32> = f[4..10].iter().map(|x| x.parse().expect("float")).collect();
                let Some(bytes) = find(Path::new(root), name).and_then(|p| std::fs::read(p).ok()) else {
                    println!("{name}: not in the game data");
                    missing += 1;
                    continue;
                };
                let Some((mins, maxs)) = studio_bounds(&bytes) else {
                    println!("{name}: not computed");
                    differ += 1;
                    continue;
                };
                let ours: Vec<f32> = mins.iter().chain(&maxs).copied().collect();
                let same = ours.iter().zip(&client).all(|(a, b)| a.to_bits() == b.to_bits() || (*a == 0.0 && *b == 0.0));
                println!("{name}: client {client:?}, ours {ours:?}: {}", if same { "equal" } else { "DIFFERENT" });
                if same {
                    equal += 1;
                } else {
                    differ += 1;
                }
            }
            _ => {}
        }
    }
    println!("{equal} equal, {differ} different, {missing} missing");
    if differ + missing > 0 || equal == 0 {
        std::process::exit(1);
    }
}
