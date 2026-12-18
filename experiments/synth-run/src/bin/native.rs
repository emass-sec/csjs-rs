// SPDX-License-Identifier: GPL-3.0-or-later
//! native <map.bsp> <materials.txt> <ticks> <seed>: prints the per-tick hashes and the summary.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bsp = std::fs::read(&a[1]).expect("map");
    let mat = std::fs::read(&a[2]).ok();
    let ticks: u32 = a[3].parse().expect("ticks");
    let seed: i32 = a[4].parse().expect("seed");
    let name = std::path::Path::new(&a[1]).file_stem().and_then(|s| s.to_str()).unwrap_or("map").to_owned();
    match synth_run::run(&name, &bsp, mat.as_deref(), ticks, seed) {
        Ok(r) => print!("{}", synth_run::lines(&r)),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
