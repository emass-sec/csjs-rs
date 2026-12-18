// SPDX-License-Identifier: GPL-3.0-or-later
//! analyze digests <tsv>...   Groups (environment, implementation) by identical digests over every
//!                            chunk, per function, and sums each one's comparison with its
//!                            environment's Arm build. Markdown to stdout.
//! analyze log <log.bin>...   (i686, in the server image) The inputs the movement code passed to
//!                            libm during a replay (shim log): every implementation evaluated on
//!                            them and compared with glibc.
use math_parity::digest::{ulp, Cmp};
use std::collections::BTreeMap;

fn digests(files: &[String]) {
    // func -> (env impl) -> chunk -> digest ; and summed comparison
    let mut d: BTreeMap<String, BTreeMap<String, BTreeMap<u32, String>>> = BTreeMap::new();
    let mut cmp: BTreeMap<(String, String), Cmp> = BTreeMap::new();
    for f in files {
        for l in std::fs::read_to_string(f).unwrap().lines() {
            let c: Vec<&str> = l.split('\t').collect();
            if c.len() < 6 {
                continue;
            }
            let key = format!("{} {}", c[0], c[2]);
            d.entry(c[1].into()).or_default().entry(key.clone()).or_default().insert(c[3].parse().unwrap(), c[4].into());
            if c[6] != "-" {
                let e = cmp.entry((c[1].into(), key)).or_default();
                let v: Vec<u64> = c[5..14].iter().map(|x| x.parse().unwrap()).collect();
                e.n += v[0];
                e.differ += v[1];
                for i in 0..5 {
                    e.b[i] += v[2 + i];
                }
                e.nan += v[7];
                e.max = e.max.max(v[8]);
            }
        }
    }
    for (func, m) in &d {
        println!("\n### `{func}`\n");
        let mut classes: Vec<(Vec<String>, &BTreeMap<u32, String>)> = vec![];
        for (k, ch) in m {
            match classes.iter_mut().find(|(_, c)| *c == ch) {
                Some(x) => x.0.push(k.clone()),
                None => classes.push((vec![k.clone()], ch)),
            }
        }
        println!("| class | chunks | members (environment implementation) |\n|---|---:|---|");
        for (i, (mem, ch)) in classes.iter().enumerate() {
            println!("| {} | {} | {} |", (b'A' + i as u8) as char, ch.len(), mem.join(", "));
        }
        // chunk-level agreement between classes, for partial matches
        if classes.len() > 1 {
            for i in 1..classes.len() {
                let same = classes[0].1.iter().filter(|(k, v)| classes[i].1.get(k) == Some(v)).count();
                println!("\nclass {} vs A: {same} of {} chunks identical", (b'A' + i as u8) as char, classes[0].1.len());
            }
        }
        println!("\n| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        for ((f, k), c) in &cmp {
            if f == func {
                println!("| {k} | {} | {} | {} | {} | {} | {} | {} | {} | {} |", c.n, c.differ, c.b[0], c.b[1], c.b[2], c.b[3], c.b[4], c.nan, c.max);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn log(files: &[String]) {
    use math_parity::native::eval1;
    let mut inputs = std::collections::BTreeSet::new();
    let mut calls = [0u64; 7];
    for f in files {
        let b = std::fs::read(f).unwrap();
        for r in b.chunks_exact(20) {
            let w: Vec<u32> = r.chunks_exact(4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).collect();
            calls[w[0] as usize] += 1;
            if w[0] == 3 {
                inputs.insert(w[1]);
                // the log holds glibc's answers as the library saw them: check eval agrees
                let x = f32::from_bits(w[1]);
                assert_eq!(eval1(2, 1, x).unwrap().to_bits(), w[3], "glibc sin differs from the logged value");
                assert_eq!(eval1(3, 1, x).unwrap().to_bits(), w[4], "glibc cos differs from the logged value");
            }
        }
    }
    println!("calls: sinf {} cosf {} sincosf {} acosf {} atan2f {} powf {}; distinct sincosf inputs {}", calls[1], calls[2], calls[3], calls[4], calls[5], calls[6], inputs.len());
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for &x in &inputs {
        let v = f32::from_bits(x);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    println!("input range [{lo}, {hi}] radians");
    println!("| implementation | sin differs from glibc | cos differs | inputs with either | max ULP |\n|---|---:|---:|---:|---:|");
    for (i, name) in [(0usize, "aor"), (2, "rlibm"), (3, "port"), (4, "dbl")] {
        let (mut s, mut c, mut e, mut m) = (0, 0, 0, 0);
        for &xb in &inputs {
            let x = f32::from_bits(xb);
            let gs = eval1(2, 1, x).unwrap().to_bits();
            let gc = eval1(3, 1, x).unwrap().to_bits();
            let is = eval1(2, i, x).unwrap().to_bits();
            let ic = eval1(3, i, x).unwrap().to_bits();
            s += (gs != is) as u64;
            c += (gc != ic) as u64;
            e += (gs != is || gc != ic) as u64;
            m = m.max(ulp(gs, is)).max(ulp(gc, ic));
        }
        println!("| {name} | {s} | {c} | {e} | {m} |");
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("digests") => digests(&a[2..]),
        #[cfg(not(target_arch = "wasm32"))]
        Some("log") => log(&a[2..]),
        _ => eprintln!("usage: analyze digests <tsv>... | analyze log <log.bin>..."),
    }
}
