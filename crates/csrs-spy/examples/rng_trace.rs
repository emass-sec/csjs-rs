// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6a: a generator trace of the C engine (`rng-trace.tsv`, `refs/patches/engine-rngtrace.patch`) replayed
//! on the Rust generator, and joined to the same session's call log.
//!
//!   rng_trace --trace <rng-trace.tsv> --around <unix seconds> [--window <s>] [--calllog <calllog.jsonl>]
//!             [--pm <pmove-v2.bin>]
//!
//! 1. **Replay**: the clock second the engine seeded from is found from the first call, then every traced call runs
//!    on `XashRng`; each result and each state (`idum`, `iy`, the shuffle table's hash) must equal the trace's.
//! 2. **Callers**: calls per caller (engine source sites; shared object and offset for calls through a pointer).
//! 3. **Join** (`--calllog`): every logged game draw (`eng.RandomLong`/`eng.RandomFloat`) is found in the trace in
//!    order; every director command (`spy.RunPlayerMove`) matches one `pfnRunPlayerMove` seed, and when the command
//!    reached `CmdStart`, the seed `CmdStart` saw equals the drawn one; the order of game draws and director seeds is
//!    the same in both. What is left is listed by caller. With `--pm`, the movement code's draws recorded in the
//!    movement stream are compared with the leftover pointer calls, in order.
//!
//! Prints counts and caller names only.

use std::collections::BTreeMap;

use csrs_game::XashRng;
use csrs_spy::rngtrace::{self, Call, Caller, TraceLine};
use serde_json::Value;

/// One generator event the call log shows, in log order.
#[derive(Clone, Debug, PartialEq)]
enum Ev {
    Game(Call),
    /// A director command; `Some(seed)` when it reached `CmdStart`.
    Director(Option<i32>),
}

fn log_events(path: &str) -> Vec<Ev> {
    let text = std::fs::read_to_string(path).expect("call log");
    let mut out = Vec::new();
    let mut open_director: Option<usize> = None;
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let (k, f, a) = (v["k"].as_str().unwrap_or(""), v["fn"].as_str().unwrap_or(""), &v["a"]);
        match (k, f) {
            ("call", "eng.RandomLong") => out.push(Ev::Game(Call::Long {
                lo: a["lo"].as_i64().unwrap_or(0) as i32,
                hi: a["hi"].as_i64().unwrap_or(0) as i32,
                r: v["r"]["r"].as_i64().unwrap_or(0) as i32,
            })),
            ("call", "eng.RandomFloat") => out.push(Ev::Game(Call::Float {
                lo: a["lo"].as_f64().unwrap_or(0.0) as f32,
                hi: a["hi"].as_f64().unwrap_or(0.0) as f32,
                r: v["r"]["r"].as_f64().unwrap_or(0.0) as f32,
            })),
            ("call", "spy.RunPlayerMove") => out.push(Ev::Director(None)),
            ("enter", "spy.RunPlayerMove") => {
                open_director = Some(out.len());
                out.push(Ev::Director(None));
            }
            ("exit", "spy.RunPlayerMove") => open_director = None,
            (_, "dll.CmdStart") => {
                if let (Some(i), Some(s)) = (open_director, a["seed"].as_i64()) {
                    out[i] = Ev::Director(Some(s as i32));
                }
            }
            _ => {}
        }
    }
    out
}

fn same_call(a: &Call, b: &Call) -> bool {
    match (a, b) {
        (Call::Long { lo, hi, r }, Call::Long { lo: l2, hi: h2, r: r2 }) => (lo, hi, r) == (l2, h2, r2),
        // The log writes floats in shortest decimal form, which parses back to the same bits.
        (Call::Float { lo, hi, r }, Call::Float { lo: l2, hi: h2, r: r2 }) => {
            (lo.to_bits(), hi.to_bits(), r.to_bits()) == (l2.to_bits(), h2.to_bits(), r2.to_bits())
        }
        _ => false,
    }
}

fn is_director_seed(t: &TraceLine) -> bool {
    matches!(&t.caller, Caller::Site { func, .. } if func == "pfnRunPlayerMove")
}

/// The movement code's draws from a movement stream, in order (server `PM_Move` calls only).
fn pm_draws(path: &str) -> Vec<Call> {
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
        for q in &qs {
            if q.args.len() < 8 || q.result.len() < 4 {
                continue;
            }
            if q.fn_id == csrs_spy::pmq::Fn::RandomLong as u16 {
                out.push(Call::Long { lo: i32_at(&q.args, 0), hi: i32_at(&q.args, 4), r: i32_at(&q.result, 0) });
            } else if q.fn_id == csrs_spy::pmq::Fn::RandomFloat as u16 {
                out.push(Call::Float { lo: f32_at(&q.args, 0), hi: f32_at(&q.args, 4), r: f32_at(&q.result, 0) });
            }
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let text = std::fs::read_to_string(arg("--trace").expect("--trace")).expect("trace");
    let trace = rngtrace::parse(&text).unwrap_or_else(|e| panic!("{e}"));
    let around: i64 = arg("--around").expect("--around").parse().expect("unix seconds");
    let window: i64 = arg("--window").map_or(3600, |w| w.parse().expect("seconds"));
    let steps: u64 = trace.iter().map(|t| u64::from(t.steps)).sum();
    println!("trace: {} calls, {steps} generator steps, {} table refills", trace.len(), trace.iter().map(|t| t.refills).sum::<u32>());

    // 1. Replay.
    let Some(t0) = trace.first().and_then(|f| rngtrace::seed_time(f, around, window)) else {
        println!("replay: no clock second in the window reproduces the first call");
        std::process::exit(1);
    };
    let r = rngtrace::replay(&trace, &mut XashRng::from_time(t0));
    println!(
        "replay: seeded from clock second {t0} ({:+} s); {} of {} results equal, {} of {} states equal (idum, iy, table){}",
        t0 - around,
        r.equal_results,
        r.calls,
        r.equal_states,
        r.calls,
        r.first_difference.map_or(String::new(), |s| format!("; first difference at call {s}"))
    );

    // 2. Callers.
    let mut by_caller: BTreeMap<String, usize> = BTreeMap::new();
    for t in &trace {
        let kind = match t.call {
            Call::Seed { .. } => "seed",
            Call::Long { .. } => "long",
            Call::Float { .. } => "float",
        };
        *by_caller.entry(format!("{kind} {}", t.caller.label())).or_default() += 1;
    }
    for (c, n) in &by_caller {
        println!("  {n:>7}  {c}");
    }
    let mut ok = r.first_difference.is_none();

    // 3. Join with the call log.
    if let Some(log) = arg("--calllog") {
        let events = log_events(&log);
        let (n_game, n_dir) = (events.iter().filter(|e| matches!(e, Ev::Game(_))).count(), events.iter().filter(|e| matches!(e, Ev::Director(_))).count());
        let n_cmdstart = events.iter().filter(|e| matches!(e, Ev::Director(Some(_)))).count();
        println!("call log: {n_game} game draws, {n_dir} director commands ({n_cmdstart} reached CmdStart)");
        // Walk the trace; a logged event must come next in log order.
        let mut next = 0usize;
        let (mut game, mut director, mut seeds_equal) = (0usize, 0usize, 0usize);
        let mut left: Vec<&TraceLine> = Vec::new();
        let mut order_broken = None;
        for t in &trace {
            let want = events.get(next);
            if is_director_seed(t) {
                match want {
                    Some(Ev::Director(s)) => {
                        let Call::Long { r, .. } = t.call else { unreachable!() };
                        if s.map_or(true, |s| s == r) {
                            seeds_equal += usize::from(s.is_some());
                        } else if order_broken.is_none() {
                            order_broken = Some(format!("call {}: CmdStart saw another seed than the one drawn", t.seq));
                        }
                        director += 1;
                        next += 1;
                    }
                    _ => {
                        order_broken.get_or_insert_with(|| format!("call {}: a director seed where the log has {want:?}", t.seq));
                        left.push(t);
                    }
                }
                continue;
            }
            if let (Caller::Ptr { .. }, Some(Ev::Game(c))) = (&t.caller, want) {
                if same_call(&t.call, c) {
                    game += 1;
                    next += 1;
                    continue;
                }
            }
            left.push(t);
        }
        if next < events.len() && order_broken.is_none() {
            order_broken = Some(format!("{} logged events not found in the trace (the first: {:?})", events.len() - next, events[next]));
        }
        println!(
            "join: {game} of {n_game} game draws and {director} of {n_dir} director seeds found in log order; {seeds_equal} of {n_cmdstart} CmdStart seeds equal the drawn seed; order {}",
            order_broken.as_deref().unwrap_or("identical")
        );
        ok &= order_broken.is_none() && game == n_game && director == n_dir && seeds_equal == n_cmdstart;
        let mut rest: BTreeMap<String, usize> = BTreeMap::new();
        for t in &left {
            *rest.entry(t.caller.label()).or_default() += 1;
        }
        println!("not in the call log: {} calls", left.len());
        for (c, n) in &rest {
            println!("  {n:>7}  {c}");
        }
        if let Some(pm) = arg("--pm") {
            let pm = pm_draws(&pm);
            let ptr_left: Vec<&&TraceLine> = left.iter().filter(|t| matches!(t.caller, Caller::Ptr { .. })).collect();
            let equal = ptr_left.len() == pm.len() && ptr_left.iter().zip(&pm).all(|(t, c)| same_call(&t.call, c));
            println!("movement stream: {} movement-code draws; the {} pointer calls left are {}", pm.len(), ptr_left.len(), if equal { "exactly these, in order" } else { "NOT these" });
            ok &= equal;
        }
    }
    std::process::exit(if ok { 0 } else { 1 });
}
