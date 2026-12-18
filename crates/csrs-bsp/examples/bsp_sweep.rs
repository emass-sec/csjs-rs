// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 3d: every map in a folder read by `csrs-bsp`, without a panic. Prints one line per map (name, result,
//! counts) and a summary; nothing from the maps is written.
//!
//!   bsp_sweep <maps dir>...
//!
//! Exit 1 on a panic or a broken id promise (`Bsp::check_ids`). A refusal is not a failure: the engine refuses some files too, and the line says why.
use std::panic;
use std::path::{Path, PathBuf};
use std::time::Instant;

use csrs_bsp::{model_flags, LoadOptions, PlayerHulls};

/// The engine's default player hulls (`pm_trace.c:29-45`); the game's `GetHullBounds` may change them, which only
/// moves clip-hull sizes.
const DEFAULT_HULLS: PlayerHulls = PlayerHulls {
    mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
    maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 18.0], [0.0; 3], [32.0, 32.0, 32.0]],
};

/// Whether a BSPX block follows the last lump (4-byte aligned), as `Mod_LoadBSPX` looks for it.
fn has_bspx(file: &[u8]) -> bool {
    let mut end = csrs_bsp::raw::HEADER_SIZE;
    for i in 0..15 {
        let at = 4 + i * 8;
        let (ofs, len) = (csrs_bsp::raw::i32_at(file, at), csrs_bsp::raw::i32_at(file, at + 4));
        if ofs > 0 && len > 0 {
            end = end.max(ofs as usize + len as usize);
        }
    }
    let end = (end + 3) & !3;
    file.get(end..end + 4) == Some(b"BSPX")
}

fn main() {
    let dirs: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if dirs.is_empty() {
        eprintln!("usage: bsp_sweep <maps dir>...");
        std::process::exit(2);
    }
    let mut files: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).unwrap_or_else(|e| panic!("{}: {e}", d.display())))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("bsp")))
        .collect();
    files.sort();
    panic::set_hook(Box::new(|_| {}));
    let (mut ok, mut refused, mut panics, mut blue, mut bspx, mut mono, mut warned) = (0, 0, 0, 0, 0, 0, 0);
    let mut slowest = (0.0f64, String::new());
    println!("| map | result | models | leafs | surfaces | clip nodes | light | warnings | ms |\n|---|---|---:|---:|---:|---:|---|---:|---:|");
    for f in &files {
        let game = f.parent().and_then(Path::parent).and_then(Path::file_name).map(|g| g.to_string_lossy().into_owned()).unwrap_or_default();
        let name = format!("{game}/{}", f.file_name().unwrap().to_string_lossy());
        let bytes = std::fs::read(f).expect("read map");
        let x = has_bspx(&bytes);
        bspx += usize::from(x);
        let t = Instant::now();
        let r = panic::catch_unwind(|| csrs_bsp::load(&bytes, &LoadOptions { world: true, hulls: DEFAULT_HULLS, entities: None }));
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if ms > slowest.0 {
            slowest = (ms, name.clone());
        }
        match r {
            Err(_) => {
                panics += 1;
                println!("| {name} | **PANIC** | | | | | | | {ms:.1} |");
            }
            Ok(Err(e)) => {
                refused += 1;
                println!("| {name} | refused: {e} | | | | | | | {ms:.1} |");
            }
            Ok(Ok(b)) => {
                if let Err(e) = b.check_ids() {
                    panics += 1;
                    println!("| {name} | **broken id promise: {e}** | | | | | | | {ms:.1} |");
                    continue;
                }
                ok += 1;
                blue += usize::from(b.blue_shift);
                let colored = b.models[0].flags & model_flags::COLORED_LIGHTING != 0;
                let lit = b.surfaces.iter().any(|s| s.light_offset.is_some());
                mono += usize::from(lit && !colored);
                warned += usize::from(!b.warnings.is_empty());
                let light = match (lit, colored) {
                    (false, _) => "none",
                    (true, true) => "rgb",
                    (true, false) => "mono",
                };
                let flags = format!("{}{}", if b.blue_shift { " (Blue Shift)" } else { "" }, if x { " (BSPX)" } else { "" });
                println!(
                    "| {name} | ok{flags} | {} | {} | {} | {} | {light} | {} | {ms:.1} |",
                    b.models.len(),
                    b.leafs.len(),
                    b.surfaces.len(),
                    b.clipnodes.len(),
                    b.warnings.len()
                );
                for w in b.warnings.iter().take(3) {
                    println!("|  | warning: {w} | | | | | | | |");
                }
            }
        }
    }
    println!(
        "\n**{} maps: {ok} read (ids checked), {refused} refused, {panics} panics or broken promises.** Blue Shift layout: {blue}; BSPX block: {bspx}; one byte per light sample: {mono}; with warnings: {warned}; slowest: {:.1} ms ({}).",
        files.len(),
        slowest.0,
        slowest.1
    );
    if panics > 0 {
        std::process::exit(1);
    }
}
