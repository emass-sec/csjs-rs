// SPDX-License-Identifier: GPL-3.0-or-later
//! Exhaustive comparison over all 2^32 f32 inputs of the one-argument functions, natively.
//! Usage: exhaust <out-dir> <env-label> [chunk-lo chunk-hi] (chunks of 2^24 inputs, default 0 256)
//! Writes <out-dir>/chunks.tsv (one line per env, function, implementation and chunk: digest and
//! the comparison with the Arm build, `aor`) and <out-dir>/diff/<func>.<impl>.bin (input, aor
//! output, implementation output as little-endian u32 triples; at most DIFF_CAP per chunk).
use math_parity::digest::{Cmp, Digest, CHUNK_BITS};
use math_parity::native::{eval1, FUNCS1, IMPLS1};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

const DIFF_CAP: usize = 4096;

struct Res {
    chunk: u32,
    func: usize,
    imp: usize,
    dig: Digest,
    cmp: Cmp,
    diffs: Vec<[u32; 3]>,
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(&a[1]);
    let env = a[2].clone();
    let lo: u32 = a.get(3).map_or(0, |s| s.parse().unwrap());
    let hi: u32 = a.get(4).map_or(1 << (32 - CHUNK_BITS), |s| s.parse().unwrap());
    std::fs::create_dir_all(out.join("diff")).unwrap();
    let next = AtomicU32::new(lo);
    let results = Mutex::new(Vec::<Res>::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let t0 = std::time::Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let c = next.fetch_add(1, Ordering::Relaxed);
                if c >= hi {
                    break;
                }
                let mut local = vec![];
                for f in 0..FUNCS1.len() {
                    let imps: Vec<usize> = (0..IMPLS1.len()).filter(|&i| eval1(f, i, 0.5).is_some()).collect();
                    let mut st: Vec<(Digest, Cmp, Vec<[u32; 3]>)> = imps.iter().map(|_| Default::default()).collect();
                    let base = (c as u64) << CHUNK_BITS;
                    for k in 0..(1u64 << CHUNK_BITS) {
                        let xb = (base + k) as u32;
                        let x = f32::from_bits(xb);
                        let anchor = eval1(f, 0, x).unwrap().to_bits();
                        for (j, &i) in imps.iter().enumerate() {
                            let o = if i == 0 { anchor } else { eval1(f, i, x).unwrap().to_bits() };
                            let e = &mut st[j];
                            e.0.push(o);
                            if e.1.push(anchor, o) && e.2.len() < DIFF_CAP {
                                e.2.push([xb, anchor, o]);
                            }
                        }
                    }
                    for (j, (dig, cmp, diffs)) in st.into_iter().enumerate() {
                        local.push(Res { chunk: c, func: f, imp: imps[j], dig, cmp, diffs });
                    }
                }
                results.lock().unwrap().extend(local);
            });
        }
    });
    let mut r = results.into_inner().unwrap();
    r.sort_by_key(|x| (x.func, x.imp, x.chunk));
    let mut tsv = std::fs::File::create(out.join("chunks.tsv")).unwrap();
    let mut files: std::collections::BTreeMap<(usize, usize), std::fs::File> = Default::default();
    for x in &r {
        writeln!(tsv, "{env}\t{}\t{}\t{}\t{}\t{}", FUNCS1[x.func], IMPLS1[x.imp], x.chunk, x.dig.hex(), x.cmp.tsv()).unwrap();
        if !x.diffs.is_empty() {
            let f = files.entry((x.func, x.imp)).or_insert_with(|| {
                std::fs::File::create(out.join("diff").join(format!("{}.{}.bin", FUNCS1[x.func], IMPLS1[x.imp]))).unwrap()
            });
            for d in &x.diffs {
                for v in d {
                    f.write_all(&v.to_le_bytes()).unwrap();
                }
            }
        }
    }
    eprintln!("{env}: chunks {lo}..{hi}, {threads} threads, {:.1} s", t0.elapsed().as_secs_f64());
}
