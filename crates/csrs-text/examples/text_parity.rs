// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 3b: `csrs-text` against the engine's own `public/crtlib.c` (`experiments/text-parity`).
//!
//!   text_parity gen <corpus.bin> [--seed <n>] [--random <n>] [--maps <dir>]..
//!   text_parity check <corpus.bin> <answers.bin>
//!
//! `gen` writes random texts weighted toward the bytes the rules depend on and, with `--maps`, the entity
//! lump of every `.bsp` in the folder plus each of its quoted values (the corpus then holds game text: keep
//! it private). `check` answers the corpus with `csrs-text` and compares every value with the C answers.
use std::path::Path;

use csrs_text::num::{atof, atoi, atov};
use csrs_text::parse::{parse_file, Flags, Parsed};

/// The tokenizer configurations of `harness.c`, in its order.
const CONFIGS: [(u32, usize); 8] = [(0, 2048), (1, 32768), (0x7f, 64), (0, 4), (0x42, 16), (0x14, 2), (0x08, 1), (0x24, 256)];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn random_text(r: &mut Rng) -> Vec<u8> {
    const SPECIAL: &[u8] = b"0123456789.-  x0'\"\\/#{}(),:\n\t\r;";
    let len = match r.below(10) {
        0 => r.below(400),
        _ => r.below(24),
    };
    let mut s = Vec::with_capacity(len);
    for _ in 0..len {
        s.push(match r.below(20) {
            0..=10 => SPECIAL[r.below(SPECIAL.len())],
            11..=13 => b"0123456789"[r.below(10)],
            14..=16 => b'a' + r.below(26) as u8,
            17 => b'A' + r.below(6) as u8,
            18 => 0x80 + r.below(128) as u8,
            _ => r.below(32) as u8,
        });
    }
    // Numbers in the forms the engine meets: maybe signed, maybe with a fraction, maybe long.
    if r.below(3) == 0 {
        let mut n = Vec::new();
        if r.below(2) == 0 {
            n.push(b'-');
        }
        let digits = 1 + if r.below(8) == 0 { r.below(30) } else { r.below(6) };
        for _ in 0..digits {
            n.push(b'0' + r.below(10) as u8);
        }
        if r.below(2) == 0 {
            n.push(b'.');
            for _ in 0..r.below(12) {
                n.push(b'0' + r.below(10) as u8);
            }
        }
        if r.below(2) == 0 {
            n.extend_from_slice(&s);
        }
        return n;
    }
    s
}

fn entity_lump(bsp: &[u8]) -> Option<&[u8]> {
    let ofs = u32::from_le_bytes(bsp.get(4..8)?.try_into().ok()?) as usize;
    let len = u32::from_le_bytes(bsp.get(8..12)?.try_into().ok()?) as usize;
    bsp.get(ofs..ofs.checked_add(len)?)
}

fn gen(out: &Path, seed: u64, random: usize, maps: &[&Path]) -> Result<(), String> {
    let mut r = Rng(seed | 1);
    let mut recs: Vec<Vec<u8>> = (0..random).map(|_| random_text(&mut r)).collect();
    let mut nmaps = 0;
    for dir in maps {
        let mut files: Vec<_> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bsp")));
        files.sort();
        for p in files {
            let bsp = std::fs::read(&p).map_err(|e| e.to_string())?;
            let Some(ents) = entity_lump(&bsp) else { continue };
            nmaps += 1;
            recs.push(ents.to_vec());
            for t in csrs_text::parse::tokens(ents, 2048, Flags::NONE) {
                if t.quoted {
                    recs.push(t.text);
                }
            }
        }
    }
    let mut bytes = Vec::new();
    for rec in &recs {
        bytes.extend_from_slice(&(rec.len() as u32).to_le_bytes());
        bytes.extend_from_slice(rec);
    }
    std::fs::write(out, bytes).map_err(|e| e.to_string())?;
    println!("{} records ({random} random, {nmaps} maps' entity lumps and their values)", recs.len());
    Ok(())
}

struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        if self.0.len() < n {
            return Err("answers truncated".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
}

fn check(corpus: &Path, answers: &Path) -> Result<bool, String> {
    let c = std::fs::read(corpus).map_err(|e| e.to_string())?;
    let a = std::fs::read(answers).map_err(|e| e.to_string())?;
    let (mut cr, mut ar) = (Rd(&c), Rd(&a));
    let (mut recs, mut values, mut tokens, mut bad) = (0usize, 0usize, 0usize, 0usize);
    let report = |what: String, bad: &mut usize| {
        if *bad < 20 {
            println!("DIFF {what}");
        }
        *bad += 1;
    };
    while !cr.0.is_empty() {
        let n = cr.u32()? as usize;
        let rec = cr.take(n)?.to_vec();
        // The C side sees the record as a C string: up to its first zero byte.
        let text = csrs_text::cstr(&rec);
        let show = String::from_utf8_lossy(&rec[..rec.len().min(40)]).into_owned();
        let ci = ar.u32()? as i32;
        let cf = ar.u32()?;
        let cv = [ar.u32()?, ar.u32()?, ar.u32()?];
        values += 5;
        if atoi(text) != ci {
            report(format!("record {recs} atoi {:?}: c {ci} rust {}", show, atoi(text)), &mut bad);
        }
        if atof(text).to_bits() != cf {
            report(format!("record {recs} atof {:?}: c {} rust {}", show, f32::from_bits(cf), atof(text)), &mut bad);
        }
        let rv = atov::<3>(text).map(f32::to_bits);
        if rv != cv {
            report(format!("record {recs} atov {show:?}: c {cv:x?} rust {rv:x?}"), &mut bad);
        }
        for (k, &(flags, size)) in CONFIGS.iter().enumerate() {
            let mut pos = 0;
            loop {
                let more = ar.u8()?;
                let p = parse_file(text, pos, size, Flags(flags));
                let Parsed { token, next } = &p;
                if more == 0 {
                    if next.is_some() && *next != Some(pos) {
                        report(format!("record {recs} config {k}: c ends, rust has a token at {pos}"), &mut bad);
                    }
                    break;
                }
                let len = ar.u32()? as i32;
                let quoted = ar.u8()? != 0;
                let sl = ar.u32()? as usize;
                let ctext = ar.take(sl)?.to_vec();
                let cnext = ar.u32()? as usize;
                tokens += 1;
                let rlen = if token.overflow { -1 } else { token.text.len() as i32 };
                if next.is_none() || token.text != ctext || token.quoted != quoted || rlen != len || *next != Some(cnext) {
                    report(
                        format!(
                            "record {recs} config {k} at {pos}: c ({:?}, len {len}, quoted {quoted}, next {cnext}) rust ({:?}, len {rlen}, quoted {}, next {next:?})",
                            String::from_utf8_lossy(&ctext),
                            String::from_utf8_lossy(&token.text),
                            token.quoted
                        ),
                        &mut bad,
                    );
                    // Re-synchronise on the C stream.
                }
                if cnext == pos {
                    if ar.u8()? != 0 {
                        return Err("C stream did not end after a stalled call".into());
                    }
                    break;
                }
                pos = cnext;
            }
        }
        recs += 1;
    }
    if !ar.0.is_empty() {
        return Err("answers longer than the corpus".into());
    }
    println!("{recs} records, {values} number results, {tokens} tokens: {bad} differences");
    Ok(bad == 0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let result = match args.first().map(String::as_str) {
        Some("gen") if args.len() >= 2 => gen(
            Path::new(&args[1]),
            opt("--seed").and_then(|s| s.parse().ok()).unwrap_or(1),
            opt("--random").and_then(|s| s.parse().ok()).unwrap_or(200_000),
            &args.windows(2).filter(|w| w[0] == "--maps").map(|w| Path::new(&w[1])).collect::<Vec<_>>(),
        )
        .map(|()| true),
        Some("check") if args.len() >= 3 => check(Path::new(&args[1]), Path::new(&args[2])),
        _ => Err("usage: text_parity gen <corpus> [--seed n] [--random n] [--maps dir] | check <corpus> <answers>".into()),
    };
    match result {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("text_parity: {e}");
            std::process::exit(2);
        }
    }
}
