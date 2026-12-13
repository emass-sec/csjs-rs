// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 6a: the C engine's random generator, observed directly, and the Rust generator checked against it call
//! by call.
//!
//! **The trace** (`rng-trace.tsv`) comes from an SSE2 reference engine built with
//! `refs/patches/engine-rngtrace.patch`: one line per call into the generator, with the caller (a source site for
//! the engine's own calls, or the shared object and offset for calls through a function pointer), the arguments
//! and result (floats as bits), the generator steps the call took, whether the shuffle table was refilled, the state
//! `(idum, iy)` before and after, and a hash of the shuffle table after. [`replay`] runs the same calls on
//! [`XashRng`] and compares every result and every state: call order and state progression, not values after
//! realigning the generator.
//!
//! **The call log walk** ([`walk`]) checks a call log alone (without a trace) against the generator. Task 5c-4
//! searched for hidden draws only where a logged value stopped matching, and so mistook 22 seeds of refused bot
//! commands for unexplained draws: a logged `RandomLong(0, 0)` matches at any generator position (its result is
//! always 0, but it still takes a step), and a `RandomLong(0, 3)` matches a wrong position one time in four. The
//! trace showed that every bot command the spy's director sends (`pfnRunPlayerMove`) draws its seed before the
//! engine's clock gate can refuse it, so [`walk`] counts each director command as one draw of unknown value at its
//! place in the log, and needs no search.

use csrs_game::XashRng;

/// Who called the generator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The engine's own call, routed by the patch's macros: source file (as the compiler saw it), line, function.
    Site { file: String, line: u32, func: String },
    /// A call through a function pointer: the shared object holding the return address, the offset into it, and
    /// the nearest exported symbol if any.
    Ptr { object: String, offset: u64, symbol: Option<String> },
    Unknown,
}

impl Caller {
    /// A short name: `file:line:function` without leading `../`, or `object+offset`.
    pub fn label(&self) -> String {
        match self {
            Caller::Site { file, line, func } => format!("{}:{line}:{func}", file.trim_start_matches("../")),
            Caller::Ptr { object, offset, .. } => format!("{object}+{offset:#x}"),
            Caller::Unknown => "?".into(),
        }
    }
}

/// What a traced call was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Call {
    Seed { seed: i32 },
    Long { lo: i32, hi: i32, r: i32 },
    Float { lo: f32, hi: f32, r: f32 },
}

/// One line of the trace.
#[derive(Clone, Debug, PartialEq)]
pub struct TraceLine {
    pub seq: u64,
    pub call: Call,
    /// Generator steps (`lran1` calls) the call took: the rejection loop of `COM_RandomLong` may take more than one.
    pub steps: u32,
    /// Shuffle-table refills (the first call after seeding refills it).
    pub refills: u32,
    pub before: (i32, i32),
    pub after: (i32, i32),
    /// FNV-1a over the shuffle table's 32 `int`s, little-endian, after the call.
    pub table: u32,
    pub realtime: f64,
    pub frame: u32,
    pub caller: Caller,
}

const HEADER: &str = "#csrs-rngtrace-v1";

/// Parses a trace. Errors name the line.
pub fn parse(text: &str) -> Result<Vec<TraceLine>, String> {
    let mut lines = text.lines();
    match lines.next() {
        Some(h) if h.starts_with(HEADER) => {}
        _ => return Err(format!("not a generator trace (no {HEADER} header)")),
    }
    let mut out = Vec::new();
    for (n, line) in lines.enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        let bad = |what: &str| format!("line {}: {what}: {line:?}", n + 2);
        if f.len() != 15 {
            return Err(bad("15 fields expected"));
        }
        let int = |s: &str| s.parse::<i64>().map_err(|_| bad("integer expected"));
        let bits = |s: &str| u32::from_str_radix(s, 16).map(f32::from_bits).map_err(|_| bad("float bits expected"));
        let call = match f[1] {
            "seed" => Call::Seed { seed: int(f[2])? as i32 },
            "long" => Call::Long { lo: int(f[2])? as i32, hi: int(f[3])? as i32, r: int(f[4])? as i32 },
            "float" => Call::Float { lo: bits(f[2])?, hi: bits(f[3])?, r: bits(f[4])? },
            _ => return Err(bad("unknown call")),
        };
        out.push(TraceLine {
            seq: int(f[0])? as u64,
            call,
            steps: int(f[5])? as u32,
            refills: int(f[6])? as u32,
            before: (int(f[7])? as i32, int(f[8])? as i32),
            after: (int(f[9])? as i32, int(f[10])? as i32),
            table: u32::from_str_radix(f[11], 16).map_err(|_| bad("table hash expected"))?,
            realtime: f[12].parse().map_err(|_| bad("time expected"))?,
            frame: int(f[13])? as u32,
            caller: parse_caller(f[14]),
        });
    }
    Ok(out)
}

fn parse_caller(s: &str) -> Caller {
    if let Some(rest) = s.strip_prefix("site:") {
        // file:line:function; the file may itself hold no colon on Linux paths.
        let mut it = rest.rsplitn(3, ':');
        let func = it.next().unwrap_or("");
        let line = it.next().and_then(|l| l.parse().ok());
        let file = it.next();
        if let (Some(file), Some(line)) = (file, line) {
            return Caller::Site { file: file.into(), line, func: func.into() };
        }
    } else if let Some(rest) = s.strip_prefix("ptr:") {
        let (place, symbol) = match rest.rsplit_once(':') {
            Some((p, "?")) => (p, None),
            Some((p, sym)) => (p, Some(sym.to_owned())),
            None => (rest, None),
        };
        if let Some((object, off)) = place.rsplit_once("+0x") {
            if let Ok(offset) = u64::from_str_radix(off, 16) {
                return Caller::Ptr { object: object.into(), offset, symbol };
            }
        }
    }
    Caller::Unknown
}

/// The shuffle-table hash the trace writes: FNV-1a over the 32 table entries as little-endian bytes (i386).
pub fn table_hash(iv: &[i32; 32]) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for b in iv.iter().flat_map(|v| v.to_le_bytes()) {
        h = (h ^ u32::from(b)).wrapping_mul(16_777_619);
    }
    h
}

/// The state the trace records after a call: `(idum, iy)` and the table hash.
pub fn state_of(g: &XashRng) -> ((i32, i32), u32) {
    let (idum, iy, iv) = g.state();
    ((idum, iy), table_hash(iv))
}

/// Finds the clock second the C engine seeded from: the first traced call must be the one that seeded (state 0
/// before it), and the second whose generator gives that call's result and state is returned.
pub fn seed_time(first: &TraceLine, around: i64, window: i64) -> Option<i64> {
    if first.before != (0, 0) {
        return None;
    }
    (0..=window).flat_map(|d| [around - d, around + d]).find(|&t| {
        let mut g = XashRng::from_time(t);
        apply(&mut g, &first.call).is_some_and(|ok| ok) && state_of(&g) == (first.after, first.table)
    })
}

/// Runs one traced call on `g`. `Some(true)` when the result equals the traced one, `Some(false)` when it differs,
/// `None` for a seed (no result).
fn apply(g: &mut XashRng, call: &Call) -> Option<bool> {
    match *call {
        Call::Seed { seed } => {
            g.set_seed(seed);
            None
        }
        Call::Long { lo, hi, r } => Some(g.random_long(lo, hi) == r),
        // Equal bits: the trace writes floats as bits.
        Call::Float { lo, hi, r } => Some(g.random_float(lo, hi).to_bits() == r.to_bits()),
    }
}

/// The outcome of [`replay`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Replay {
    pub calls: usize,
    /// Calls whose result equals the trace's (seeds have none and count here).
    pub equal_results: usize,
    /// Calls whose state before and after (`idum`, `iy`, table hash) equals the trace's.
    pub equal_states: usize,
    /// The first call that differed, by trace sequence number.
    pub first_difference: Option<u64>,
}

/// Replays a whole trace on `g`, which must be in the state before the first line (for a trace that starts
/// unseeded: `XashRng::from_time(seed_time(..))` stands for the C engine's clock seeding inside the first call).
pub fn replay(trace: &[TraceLine], g: &mut XashRng) -> Replay {
    let mut r = Replay { calls: trace.len(), ..Replay::default() };
    for (i, t) in trace.iter().enumerate() {
        // The first line of an unseeded trace has state 0 before; the caller seeded `g` already.
        let before_ok = (i == 0 && t.before == (0, 0)) || state_of(g).0 == t.before;
        let result_ok = apply(g, &t.call).unwrap_or(true);
        let state_ok = before_ok && state_of(g) == (t.after, t.table);
        r.equal_results += usize::from(result_ok);
        r.equal_states += usize::from(state_ok);
        if (!result_ok || !state_ok) && r.first_difference.is_none() {
            r.first_difference = Some(t.seq);
        }
    }
    r
}

/// A generator event a call log shows, in log order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Logged {
    /// A draw whose arguments and result the log holds (the game's `RandomLong`/`RandomFloat`, a `CmdStart` seed).
    Known(Call),
    /// A draw whose value the log does not hold: the seed of a director command that the engine refused before
    /// `CmdStart` (`pfnRunPlayerMove` draws it first, `sv_game.c:3822`).
    Unknown { lo: i32, hi: i32 },
}

/// The outcome of [`walk`].
#[derive(Clone, Debug, PartialEq)]
pub enum Walk {
    /// Every event reproduced: known draws equal, unknown draws taken as one step each.
    Complete { known: usize, unknown: usize },
    /// The event at this index did not match.
    Diverged { at: usize, known: usize, unknown: usize },
}

/// Walks logged events on `g`, with no search: a known draw must match, an unknown one is drawn and not compared.
pub fn walk(events: &[Logged], g: &mut XashRng) -> Walk {
    let (mut known, mut unknown) = (0, 0);
    for (i, e) in events.iter().enumerate() {
        match *e {
            Logged::Known(c) => {
                if apply(g, &c) == Some(false) {
                    return Walk::Diverged { at: i, known, unknown };
                }
                known += 1;
            }
            Logged::Unknown { lo, hi } => {
                g.random_long(lo, hi);
                unknown += 1;
            }
        }
    }
    Walk::Complete { known, unknown }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trace line written the way the patch writes it, from a real generator: the oracle's input format.
    fn line(seq: u64, g: &mut XashRng, call: Call, caller: &str) -> String {
        let (before, _) = state_of(g);
        let fresh = before == (0, 0);
        let mut call = call;
        match &mut call {
            Call::Seed { seed } => g.set_seed(*seed),
            Call::Long { lo, hi, r } => *r = g.random_long(*lo, *hi),
            Call::Float { lo, hi, r } => *r = g.random_float(*lo, *hi),
        }
        let ((idum, iy), table) = state_of(g);
        let (kind, a1, a2, r) = match call {
            Call::Seed { seed } => ("seed", seed.to_string(), "-".into(), "-".into()),
            Call::Long { lo, hi, r } => ("long", lo.to_string(), hi.to_string(), r.to_string()),
            Call::Float { lo, hi, r } => ("float", format!("{:08x}", lo.to_bits()), format!("{:08x}", hi.to_bits()), format!("{:08x}", r.to_bits())),
        };
        format!("{seq}\t{kind}\t{a1}\t{a2}\t{r}\t1\t{}\t{}\t{}\t{idum}\t{iy}\t{table:08x}\t0.100000\t3\t{caller}", u32::from(fresh), before.0, before.1)
    }

    fn header() -> String {
        format!("{HEADER}\tseq\tfn\targ1\targ2\tresult\tsteps\trefills\tidum0\tiy0\tidum1\tiy1\ttable\trealtime\tframe\tcaller")
    }

    #[test]
    fn callers_parse_in_both_forms() {
        assert_eq!(
            parse_caller("site:../engine/server/sv_game.c:3822:pfnRunPlayerMove"),
            Caller::Site { file: "../engine/server/sv_game.c".into(), line: 3822, func: "pfnRunPlayerMove".into() }
        );
        assert_eq!(parse_caller("ptr:libcsrs_spy.so+0x5cc9f:?"), Caller::Ptr { object: "libcsrs_spy.so".into(), offset: 0x5cc9f, symbol: None });
        assert_eq!(parse_caller("ptr:?"), Caller::Unknown);
        assert_eq!(parse_caller("site:../engine/common/net_chan.c:174:Netchan_Init").label(), "engine/common/net_chan.c:174:Netchan_Init");
    }

    #[test]
    fn a_trace_replays_with_its_clock_seed_and_a_wrong_call_is_found() {
        // The C engine seeds from the clock inside the first call; the trace records state 0 before it.
        let t0 = 1_797_135_715;
        let mut c = XashRng::from_time(t0);
        let mut text = header();
        let calls = [
            Call::Long { lo: 1, hi: 65_535, r: 0 },
            Call::Long { lo: 0, hi: 0x7fff_fffe, r: 0 },
            Call::Float { lo: -1.0, hi: 1.0, r: 0.0 },
            Call::Long { lo: 0, hi: 0, r: 0 },
            Call::Seed { seed: 12_345 },
            Call::Long { lo: 0, hi: 3, r: 0 },
        ];
        for (i, call) in calls.iter().enumerate() {
            let mut l = line(i as u64, &mut c, *call, "site:../engine/server/sv_init.c:955:SV_SpawnServer");
            if i == 0 {
                // The first call's "before" is the unseeded state.
                let mut f: Vec<String> = l.split('\t').map(str::to_owned).collect();
                (f[7], f[8]) = ("0".into(), "0".into());
                l = f.join("\t");
            }
            text = format!("{text}\n{l}");
        }
        let trace = parse(&text).unwrap();
        assert_eq!(seed_time(&trace[0], t0 + 40, 60), Some(t0));
        let r = replay(&trace, &mut XashRng::from_time(t0));
        assert_eq!(r, Replay { calls: 6, equal_results: 6, equal_states: 6, first_difference: None });
        // One call the engine never made (an extra step) breaks the state from there on.
        let mut g = XashRng::from_time(t0);
        g.next_raw();
        assert_eq!(replay(&trace, &mut g).first_difference, Some(0));
    }

    #[test]
    fn a_draw_of_an_empty_range_matches_anywhere_so_values_cannot_place_hidden_draws() {
        // `RandomLong(0, 0)` always gives 0 yet takes a generator step: comparing logged values cannot tell where
        // a hidden draw happened around it. Task 5c-4 fell into this.
        for k in 0..50 {
            let mut g = XashRng::new(777);
            for _ in 0..k {
                g.next_raw();
            }
            assert_eq!(g.random_long(0, 0), 0);
        }
    }

    #[test]
    fn director_seeds_counted_as_draws_reproduce_a_log_that_value_search_misreads() {
        // The shape of the 5c-4 stretch: refused bot commands (seeds drawn, values not logged) next to game draws
        // of small ranges. The walk counts each refused command as one draw and reproduces every logged value.
        let mut c = XashRng::new(4_242);
        let mut events = Vec::new();
        for frame in 0..60 {
            for _player in 0..2 {
                // Commands refused during frames 20-44 (the clock gate): seed drawn, not logged.
                let seed = c.random_long(0, 0x7fff_ffff);
                if (20..45).contains(&frame) {
                    events.push(Logged::Unknown { lo: 0, hi: 0x7fff_ffff });
                } else {
                    events.push(Logged::Known(Call::Long { lo: 0, hi: 0x7fff_ffff, r: seed }));
                }
            }
            let r = c.random_long(0, 0);
            events.push(Logged::Known(Call::Long { lo: 0, hi: 0, r }));
            if frame % 7 == 0 {
                let r = c.random_long(0, 3);
                events.push(Logged::Known(Call::Long { lo: 0, hi: 3, r }));
            }
        }
        assert_eq!(walk(&events, &mut XashRng::new(4_242)), Walk::Complete { known: 120 - 50 + 60 + 9, unknown: 50 });
        // Dropping the unknown draws (treating them as "maybe") makes the walk diverge: they are real draws.
        let without: Vec<Logged> = events.iter().filter(|e| matches!(e, Logged::Known(_))).copied().collect();
        assert!(matches!(walk(&without, &mut XashRng::new(4_242)), Walk::Diverged { .. }));
    }
}
