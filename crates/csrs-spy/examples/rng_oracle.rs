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
//! logged one, then walks the log: each logged draw must equal the generator's next value. A bot command that did not
//! reach `CmdStart` still drew its seed: `pfnRunPlayerMove` draws after its two early returns (no client, not a fake
//! client) and before `SV_RunCmd`'s clock gate (`sv_game.c:3799-3822`), as S4 task 6a's generator trace showed for
//! every such command in three sessions. So each is one draw of unknown value at its place in the log
//! (`crates/csrs-spy/src/rngtrace.rs` explains why the earlier "maybe" search went wrong). Where a logged draw still
//! does not match, the oracle searches the fewest hidden draws that make the next values match again, and reports
//! them as unexplained. Usage: `rng_oracle --log <calllog.jsonl> --around <unix seconds> [--window <s>] [--where] [--pm <pmove-v2.bin>]`; `--pm` places the movement code's own draws
//! (`pmove->RandomLong`, not in the call log) at their `PM_Move`; `--where` lists, for
//! each place with hidden draws, the functions the log shows since the previous logged draw (names and counts).
//! Prints counts only.

use csrs_game::XashRng;
use serde_json::Value;

#[derive(Clone, Copy, Debug)]
enum Draw {
    Long { lo: i32, hi: i32, r: i32 },
    Float { lo: f32, hi: f32, r: f32 },
    /// A draw the log places but whose value it does not hold: the seed of a director command that stopped before
    /// `CmdStart`. S4 task 6a's generator trace showed every such command draws (`sv_game.c:3822`, before
    /// `SV_RunCmd`'s clock gate), so it is taken, not searched for.
    Unknown { lo: i32, hi: i32 },
}

impl Draw {
    fn matches(&self, g: &mut XashRng) -> bool {
        match *self {
            Draw::Long { lo, hi, r } => g.random_long(lo, hi) == r,
            // The log prints an f32 in shortest decimal form; parsing it gives the same f32.
            Draw::Float { lo, hi, r } => g.random_float(lo, hi) == r,
            Draw::Unknown { lo, hi } => {
                g.random_long(lo, hi);
                true
            }
        }
    }
}

/// A logged draw (or a director seed placed by the log).
#[derive(Clone, Copy, Debug)]
struct Logged {
    draw: Draw,
    /// The call log lines since the previous logged draw: kind and function name, for `--where`.
    between: usize,
}

/// The movement code's own draws (`pmove->RandomLong`/`RandomFloat`, which call `COM_RandomLong` directly and so
/// are not in the call log), one list per server `PM_Move`, in call order, from the same run's movement stream.
fn pm_draws(path: &str) -> Vec<Vec<Draw>> {
    let bytes = std::fs::read(path).expect("movement stream");
    let mut out = Vec::new();
    for e in csrs_spy::stream::events(&bytes) {
        let csrs_spy::stream::Event::Call(c) = e else { continue };
        if c.entry != 1 || c.server == 0 {
            continue;
        }
        let mut qs = c.queries.clone();
        qs.sort_by_key(|q| q.ordinal);
        let i32_at = |b: &[u8], o: usize| i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let f32_at = |b: &[u8], o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let draws = qs
            .iter()
            .filter_map(|q| match q.fn_id {
                x if x == csrs_spy::pmq::Fn::RandomLong as u16 && q.args.len() >= 8 && q.result.len() >= 4 => Some(Draw::Long { lo: i32_at(&q.args, 0), hi: i32_at(&q.args, 4), r: i32_at(&q.result, 0) }),
                x if x == csrs_spy::pmq::Fn::RandomFloat as u16 && q.args.len() >= 8 && q.result.len() >= 4 => Some(Draw::Float { lo: f32_at(&q.args, 0), hi: f32_at(&q.args, 4), r: f32_at(&q.result, 0) }),
                _ => None,
            })
            .collect();
        out.push(draws);
    }
    out
}

fn read(path: &str, names: &mut Vec<Vec<String>>, mut pm: Option<std::collections::VecDeque<Vec<Draw>>>, pm_inserted: &mut usize) -> Vec<Logged> {
    let text = std::fs::read_to_string(path).expect("call log");
    let mut out = Vec::new();
    let mut since: Vec<String> = Vec::new();
    // The game's own bot command (zBot, S4 task 9): `eng.RunPlayerMove` is an untyped leaf, drawn on entry; the
    // `CmdStart` that follows it, when the command ran, shows the value. Index of that draw while it is open.
    let mut game_bot: Option<usize> = None;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if let (Some(k), Some(f)) = (v["k"].as_str(), v["fn"].as_str()) {
            if k == "enter" || k == "call" {
                since.push(f.to_owned());
            }
        }
        let a = &v["a"];
        // The movement code runs inside `PM_Move`: its draws go here, in their own order.
        if v["fn"].as_str() == Some("dll.PM_Move") && matches!(v["k"].as_str(), Some("enter") | Some("call")) {
            if let Some(q) = pm.as_mut() {
                for draw in q.pop_front().unwrap_or_default() {
                    since.pop();
                    names.push(std::mem::take(&mut since));
                    out.push(Logged { draw, between: names.len() - 1 });
                    *pm_inserted += 1;
                    since.push("dll.PM_Move".into());
                }
            }
        }
        match v["fn"].as_str().unwrap_or("") {
            "eng.RunPlayerMove" => {
                since.pop();
                names.push(std::mem::take(&mut since));
                out.push(Logged { draw: Draw::Unknown { lo: 0, hi: 0x7fff_ffff }, between: names.len() - 1 });
                game_bot = Some(out.len() - 1);
                continue;
            }
            "dll.CmdStart" if game_bot.is_some() => {
                if let (Some(i), Some(s)) = (game_bot.take(), a["seed"].as_i64()) {
                    out[i].draw = Draw::Long { lo: 0, hi: 0x7fff_ffff, r: s as i32 };
                }
                since.pop();
                continue;
            }
            "eng.RandomLong" | "eng.RandomFloat" | "dll.PM_Move" => {}
            f if v["k"].as_str() == Some("call") && f.starts_with("dll.") => game_bot = None,
            _ => {}
        }
        let draw = match v["fn"].as_str().unwrap_or("") {
            "spy.RunPlayerMove" if v["k"].as_str() == Some("call") => Some(Draw::Unknown { lo: 0, hi: 0x7fff_ffff }),
            "eng.RandomLong" => Some(Draw::Long { lo: a["lo"].as_i64().unwrap_or(0) as i32, hi: a["hi"].as_i64().unwrap_or(0) as i32, r: v["r"]["r"].as_i64().unwrap_or(0) as i32 }),
            "eng.RandomFloat" => Some(Draw::Float { lo: a["lo"].as_f64().unwrap_or(0.0) as f32, hi: a["hi"].as_f64().unwrap_or(0.0) as f32, r: v["r"]["r"].as_f64().unwrap_or(0.0) as f32 }),
            "dll.CmdStart" => a["seed"].as_i64().map(|s| Draw::Long { lo: 0, hi: 0x7fff_ffff, r: s as i32 }),
            _ => None,
        };
        if let Some(draw) = draw {
            since.pop();
            names.push(std::mem::take(&mut since));
            out.push(Logged { draw, between: names.len() - 1 });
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
    let mut names = Vec::new();
    let pm = arg("--pm").map(|p| pm_draws(&p).into_iter().collect::<std::collections::VecDeque<_>>());
    let pm_calls = pm.as_ref().map(|q| q.len());
    let mut pm_inserted = 0usize;
    let draws = read(&arg("--log").expect("--log"), &mut names, pm, &mut pm_inserted);
    if let Some(n) = pm_calls {
        println!("movement stream: {n} server PM_Move calls; {pm_inserted} movement-code draws placed at their PM_Move");
    }
    let show_where = args.iter().any(|a| a == "--where");
    let around: i64 = arg("--around").expect("--around").parse().expect("unix seconds");
    let window: i64 = arg("--window").map_or(900, |w| w.parse().expect("seconds"));
    let director = draws.iter().filter(|d| matches!(d.draw, Draw::Unknown { .. })).count();
    println!("logged draws: {} (of them {director} seeds of bot commands without CmdStart, taken as draws)", draws.len());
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
    let (mut matched, mut unexplained, mut places) = (0usize, 0usize, 0usize);
    let mut i = 0;
    while i < draws.len() {
        let mut probe = g.clone();
        if draws[i].draw.matches(&mut probe) {
            g = probe;
            matched += 1;
            i += 1;
            continue;
        }
        // Up to 64: a server spawn alone draws 16 salts unseen.
        let limit = 64;
        match (1..=limit).find(|&k| run_matches(&skip(&g, k), &draws, i, 4)) {
            Some(k) => {
                println!("hidden draws before logged draw {i}: {k}");
                if show_where {
                    // The calls logged since the previous logged draw, by function, in first-seen order.
                    let mut counts: Vec<(String, usize)> = Vec::new();
                    for f in &names[draws[i].between] {
                        match counts.iter_mut().find(|(n, _)| n == f) {
                            Some(c) => c.1 += 1,
                            None => counts.push((f.clone(), 1)),
                        }
                    }
                    let list: Vec<String> = counts.iter().map(|(n, c)| format!("{n} x{c}")).collect();
                    println!("  logged since the previous draw: {}", list.join(", "));
                }
                g = skip(&g, k);
                places += 1;
                unexplained += k;
            }
            None => {
                println!("lost at draw {i} of {}", draws.len());
                break;
            }
        }
    }
    println!(
        "reproduced: {matched} of {} logged draws, bit for bit; hidden engine draws at {places} places: {unexplained} unexplained",
        draws.len()
    );
    if matched != draws.len() {
        std::process::exit(1);
    }
}
