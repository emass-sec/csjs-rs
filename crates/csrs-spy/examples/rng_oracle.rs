// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5b: `csrs_game::XashRng` against the random numbers in a ReGameDLL call log.
//!
//! The C engine seeds its generator from the clock on the first draw (`COM_SetRandomSeed(0)`: `idum = -time(NULL)`,
//! `common.c:109-117`), then draws for itself as well as for the game: 16 `challenge_salt` values at server spawn
//! (`sv_init.c:953-954`), one seed per bot command (`pfnRunPlayerMove`, `sv_game.c:3822`, which the log shows as
//! `CmdStart`'s `seed`), and others the log does not show (sound lists, net channels, `sv_world.c:196`). The log has
//! every game draw (`eng.RandomLong`, `eng.RandomFloat`, with arguments and result) and every bot seed that reached
//! `CmdStart`.
//!
//! The oracle searches the seed (Unix times around `--around`) and the number of engine draws before the first
//! logged one, then walks the log: each logged draw must equal the generator's next value. Bot commands that did not
//! reach `CmdStart` may or may not have drawn their seed (`pfnRunPlayerMove` draws after its first early return and
//! before `SV_RunCmd`'s, `sv_game.c:3799-3822`, `sv_pmove.c:884-907`): where a logged draw does not match, the oracle
//! takes the fewest hidden draws, up to those "maybe" points plus 8 unexplained ones, that make the next values match
//! again, and reports both kinds. Usage: `rng_oracle --log <calllog.jsonl> --around <unix seconds> [--window <s>]`.
//! Prints counts only.

use csrs_game::XashRng;
use serde_json::Value;

#[derive(Clone, Copy, Debug)]
enum Draw {
    Long { lo: i32, hi: i32, r: i32 },
    Float { lo: f32, hi: f32, r: f32 },
}

impl Draw {
    fn matches(&self, g: &mut XashRng) -> bool {
        match *self {
            Draw::Long { lo, hi, r } => g.random_long(lo, hi) == r,
            // The log prints an f32 in shortest decimal form; parsing it gives the same f32.
            Draw::Float { lo, hi, r } => g.random_float(lo, hi) == r,
        }
    }
}

/// A logged draw and the number of "maybe" points (bot commands without `CmdStart`) since the previous one.
#[derive(Clone, Copy, Debug)]
struct Logged {
    draw: Draw,
    maybe: usize,
}

fn read(path: &str) -> Vec<Logged> {
    let text = std::fs::read_to_string(path).expect("call log");
    let mut out = Vec::new();
    let mut maybe = 0;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let a = &v["a"];
        let draw = match v["fn"].as_str().unwrap_or("") {
            "spy.RunPlayerMove" if v["k"].as_str() == Some("call") => {
                maybe += 1;
                None
            }
            "eng.RandomLong" => Some(Draw::Long { lo: a["lo"].as_i64().unwrap_or(0) as i32, hi: a["hi"].as_i64().unwrap_or(0) as i32, r: v["r"]["r"].as_i64().unwrap_or(0) as i32 }),
            "eng.RandomFloat" => Some(Draw::Float { lo: a["lo"].as_f64().unwrap_or(0.0) as f32, hi: a["hi"].as_f64().unwrap_or(0.0) as f32, r: v["r"]["r"].as_f64().unwrap_or(0.0) as f32 }),
            "dll.CmdStart" => a["seed"].as_i64().map(|s| Draw::Long { lo: 0, hi: 0x7fff_ffff, r: s as i32 }),
            _ => None,
        };
        if let Some(draw) = draw {
            out.push(Logged { draw, maybe });
            maybe = 0;
        }
    }
    out
}

/// Whether the logged draws from `from` on (up to `n`) all match a copy of `g`.
fn run_matches(g: &XashRng, draws: &[Logged], from: usize, n: usize) -> bool {
    let mut g = g.clone();
    draws[from..(from + n).min(draws.len())].iter().all(|d| d.draw.matches(&mut g))
}

fn skip(g: &XashRng, k: usize) -> XashRng {
    let mut h = g.clone();
    for _ in 0..k {
        h.next_raw();
    }
    h
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let draws = read(&arg("--log").expect("--log"));
    let around: i64 = arg("--around").expect("--around").parse().expect("unix seconds");
    let window: i64 = arg("--window").map_or(900, |w| w.parse().expect("seconds"));
    let maybe_total: usize = draws.iter().map(|d| d.maybe).sum();
    println!("logged draws: {}; bot commands without CmdStart: {maybe_total}", draws.len());
    const PROBE: usize = 24;
    let mut found = None;
    'search: for dt in 0..=window {
        for t in [around - dt, around + dt] {
            let base = XashRng::from_time(t);
            for k in 0..64 {
                let g = skip(&base, k);
                if run_matches(&g, &draws, 0, PROBE) {
                    found = Some((t, k, g));
                    break 'search;
                }
            }
        }
    }
    let Some((t, first, mut g)) = found else {
        println!("no seed in the window reproduces the first {PROBE} draws");
        std::process::exit(1);
    };
    println!("seed: time {t} ({:+} s from --around), {first} engine draws before the first logged one", t - around);
    let (mut matched, mut from_maybe, mut unexplained, mut places) = (0usize, 0usize, 0usize, 0usize);
    let mut i = 0;
    while i < draws.len() {
        let mut probe = g.clone();
        if draws[i].draw.matches(&mut probe) {
            g = probe;
            matched += 1;
            i += 1;
            continue;
        }
        // Up to the maybe points plus 64: a server spawn alone draws 16 salts unseen.
        let limit = draws[i].maybe + 64;
        match (1..=limit).find(|&k| run_matches(&skip(&g, k), &draws, i, 4)) {
            Some(k) => {
                println!("hidden draws before logged draw {i}: {k} ({} bot commands without CmdStart before it)", draws[i].maybe);
                g = skip(&g, k);
                places += 1;
                from_maybe += k.min(draws[i].maybe);
                unexplained += k.saturating_sub(draws[i].maybe);
            }
            None => {
                println!("lost at draw {i} of {} ({} maybe points before it)", draws.len(), draws[i].maybe);
                break;
            }
        }
    }
    println!(
        "reproduced: {matched} of {} logged draws, bit for bit; hidden engine draws at {places} places: {from_maybe} at bot commands without CmdStart, {unexplained} unexplained",
        draws.len()
    );
    if matched != draws.len() {
        std::process::exit(1);
    }
}
