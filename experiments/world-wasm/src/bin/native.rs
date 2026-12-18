// SPDX-License-Identifier: GPL-3.0-or-later
//! The native digests: one line per file, `<digest hex>\t<file>\t<text length>\t<error answers>\t<hitgroup answers>`.
fn main() {
    for path in std::env::args().skip(1) {
        let (d, n, e, g) = world_wasm::digest(&std::fs::read(&path).expect("read map"));
        println!("{d:016x}\t{path}\t{n}\t{e}\t{g}");
    }
}
