// SPDX-License-Identifier: GPL-3.0-or-later
//! Two-argument functions (atan2f, powf) on a deterministic sample, natively.
//! Usage: sample2 <out-dir> <env-label> [log2 samples per function, default 28]
//! Samples: `digest::pair` (three classes); chunks of 2^22 samples; same output format as exhaust,
//! with the diff triple extended to (a, b, aor output, implementation output).
use math_parity::digest::{pair, Cmp, Digest, Gen};
use math_parity::native::{eval2, FUNCS2, IMPLS2};
use std::io::Write;

pub const SAMPLE_CHUNK_BITS: u32 = 22;
const DIFF_CAP: usize = 4096;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[1]);
    let env = &a[2];
    let lg: u32 = a.get(3).map_or(28, |s| s.parse().unwrap());
    std::fs::create_dir_all(out.join("diff")).unwrap();
    let nchunks = 1u32 << (lg - SAMPLE_CHUNK_BITS);
    let t0 = std::time::Instant::now();
    let mut lines = vec![];
    for f in 0..FUNCS2.len() {
        let pow = FUNCS2[f] == "powf";
        let per: Vec<_> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..nchunks)
                .map(|c| {
                    s.spawn(move || {
                        // Each chunk has its own generator seed, so chunks are independent and
                        // every language reproduces them: seed = 0x5eed0000 + func * 4096 + chunk.
                        let mut g = Gen(0x5eed_0000 + f as u32 * 4096 + c);
                        let mut st = vec![(Digest::default(), Cmp::default(), Vec::<[u32; 4]>::new()); IMPLS2.len()];
                        for k in 0..(1u64 << SAMPLE_CHUNK_BITS) {
                            let (x, y) = pair(&mut g, k, pow);
                            let anchor = eval2(f, 0, x, y).to_bits();
                            for i in 0..IMPLS2.len() {
                                let o = if i == 0 { anchor } else { eval2(f, i, x, y).to_bits() };
                                let e = &mut st[i];
                                e.0.push(o);
                                if e.1.push(anchor, o) && e.2.len() < DIFF_CAP {
                                    e.2.push([x.to_bits(), y.to_bits(), anchor, o]);
                                }
                            }
                        }
                        (c, st)
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for i in 0..IMPLS2.len() {
            let mut df = std::fs::File::create(out.join("diff").join(format!("{}.{}.bin", FUNCS2[f], IMPLS2[i]))).unwrap();
            for (c, st) in &per {
                let (dig, cmp, diffs) = &st[i];
                lines.push(format!("{env}\t{}\t{}\t{c}\t{}\t{}", FUNCS2[f], IMPLS2[i], dig.hex(), cmp.tsv()));
                for d in diffs {
                    for v in d {
                        df.write_all(&v.to_le_bytes()).unwrap();
                    }
                }
            }
        }
    }
    std::fs::write(out.join("sample2.tsv"), lines.join("\n") + "\n").unwrap();
    eprintln!("{env}: 2^{lg} samples per function, {:.1} s", t0.elapsed().as_secs_f64());
}
