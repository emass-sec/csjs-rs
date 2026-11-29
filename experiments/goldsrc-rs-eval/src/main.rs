// SPDX-License-Identifier: GPL-3.0-or-later
//! Throwaway experiment (task A0.2): does `goldsrc-rs` 2.0.0 read every BSP and
//! WAD in a game-data tree the way `csrs-assets` needs? Compares, per file, the
//! texture names (and which are external) and the entity lump with the crate's
//! own readers. Prints only names, counts and error labels, never file contents.
//!
//! usage: goldsrc-rs-eval <file.bsp|file.wad>...
use std::collections::BTreeSet;

fn lower(name: &[u8]) -> String {
    let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf8_lossy(&name[..n]).to_ascii_lowercase()
}

fn bsp(path: &str, data: &[u8]) {
    let ours = csrs_assets::bsp::Bsp::parse(data).and_then(|b| Ok((b.textures()?, b.lump(0)?.to_vec())));
    let theirs = goldsrc_rs::bsp::level(data);
    match (ours, theirs) {
        (Ok((t, ents)), Ok(level)) => {
            let a: BTreeSet<(String, bool)> = t.iter().map(|t| (t.name.clone(), t.external)).collect();
            let b: BTreeSet<(String, bool)> = level.textures.iter().map(|m| (lower(&m.header.name), m.data.is_none())).collect();
            let ext = a.iter().filter(|x| x.1).count();
            let same = a == b && ents == level.entities;
            println!("{}\tbsp\t{}\ttextures={} external={}", if same { "SAME" } else { "DIFF" }, path, a.len(), ext);
        }
        (Ok((t, _)), Err(e)) => println!("THEIRS-FAIL\tbsp\t{path}\ttextures={}\t{e}", t.len()),
        (Err(e), Ok(_)) => println!("OURS-FAIL\tbsp\t{path}\t{e}"),
        (Err(a), Err(b)) => println!("BOTH-FAIL\tbsp\t{path}\t{a} / {b}"),
    }
}

fn wad(path: &str, data: &[u8]) {
    let ours = csrs_assets::wad::names(data);
    let theirs = goldsrc_rs::wad::wad(data).map(|w| w.entries.iter().map(|e| lower(&e.name)).collect::<BTreeSet<_>>());
    match (ours, theirs) {
        (Some(a), Ok(b)) => println!("{}\twad\t{path}\tnames={}", if a == b { "SAME" } else { "DIFF" }, a.len()),
        (Some(a), Err(e)) => println!("THEIRS-FAIL\twad\t{path}\tnames={}\t{e}", a.len()),
        (None, Ok(_)) => println!("OURS-FAIL\twad\t{path}"),
        (None, Err(e)) => println!("BOTH-FAIL\twad\t{path}\t{e}"),
    }
}

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("read");
        if path.ends_with(".bsp") { bsp(&path, &data) } else { wad(&path, &data) }
    }
}
