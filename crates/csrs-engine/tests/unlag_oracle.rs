// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R3: the lag-compensation rewind against the engine's own (`experiments/unlag-oracle`: the unmodified
//! `sv_pmove.c` `SV_SetupMoveInterpolant` and `SV_RestoreMoveInterpolant`, x87 and SSE2 builds). Generated scenes: a
//! target running at 250 units/s, latency 0 to 2 s, every interpolation and cvar boundary, dead and `EF_NOINTERP`
//! players, teleports, players missing from frames, frames too old or too new, and the game moving a rewound player
//! during the command. Every rewind state field and every origin after the setup are compared bit for bit; after the
//! restore, the only allowed difference is D6 (C leaves a player rewound by at most `ON_EPSILON`; this engine puts it
//! back exactly). Skipped when the oracle is not built.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use csrs_engine::unlag::{put_back, rewind, Interp, Scene};
use csrs_engine::wire::StateFields;

type V = [f32; 3];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn required() -> bool {
    std::env::var_os("CSRS_REQUIRE_INPUTS").is_some()
}

/// See `csrs-delta/tests/oracle.rs` `skipped` (S4-R A4).
fn skipped(why: &str) {
    eprintln!("{why}; skipped");
    if let Some(path) = std::env::var_os("CSRS_SKIP_LOG") {
        let f = std::fs::OpenOptions::new().create(true).append(true).open(path);
        let line = format!("csrs-engine unlag_oracle\t{why}\n");
        assert!(f.and_then(|mut f| f.write_all(line.as_bytes())).is_ok(), "CSRS_SKIP_LOG could not be written");
    }
}

struct Oracle {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Oracle {
    fn start(flavour: &str) -> Option<Oracle> {
        let path = root().join("target/unlag-oracle").join(format!("oracle-{flavour}"));
        if !path.is_file() {
            assert!(!required(), "the unlag oracle {} is required (experiments/unlag-oracle/build.sh; CSRS_REQUIRE_INPUTS is set)", path.display());
            skipped(&format!("unlag oracle {} not built (experiments/unlag-oracle/build.sh)", path.display()));
            return None;
        }
        let mut child = Command::new(&path).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the oracle starts");
        let stdin = child.stdin.take().expect("piped");
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        Some(Oracle { _child: child, stdin, stdout })
    }
    /// The scene's answer: the lines up to the closing `.`.
    fn run(&mut self, input: &str) -> Vec<Vec<String>> {
        self.stdin.write_all(input.as_bytes()).unwrap();
        self.stdin.flush().unwrap();
        let mut out = Vec::new();
        loop {
            let mut line = String::new();
            assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the oracle stopped");
            if line.trim() == "." {
                return out;
            }
            out.push(line.split_whitespace().map(str::to_string).collect());
        }
    }
}

/// xorshift64*: deterministic, no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len() as u64) as usize]
    }
}

/// A random element; the list is built before the generator is borrowed.
macro_rules! pick {
    ($rng:expr, [$($x:expr),* $(,)?]) => {{
        let xs = [$($x),*];
        $rng.pick(&xs)
    }};
}

/// One generated scene: the input of [`rewind`] plus what the oracle needs besides.
struct Case {
    scene: Scene,
    unlag: f32,
    lc: bool,
    nframes: usize,
    /// The game moving a player during the command: (client, new origin).
    moves: Vec<(usize, V)>,
}

fn gen(rng: &mut Rng) -> Case {
    let maxclients = pick!(rng, [2usize, 2, 4, 8, 32]);
    let me = rng.below(maxclients as u64) as usize;
    let dt = pick!(rng, [0.01, 1.0 / 60.0, 0.05, 0.1, rng.unit() * 0.2]);
    let realtime = pick!(rng, [10.0, 1.5, 1000.25, 1.0 + rng.unit() * 20000.0]);
    let speed = pick!(rng, [250.0f32, 250.0, 0.0, 1.0, 2000.0]);
    let mut players = Vec::new();
    let mut vel = Vec::new();
    for _ in 0..maxclients {
        let o = [(rng.unit() * 4000.0 - 2000.0) as f32, (rng.unit() * 4000.0 - 2000.0) as f32, (rng.unit() * 500.0) as f32];
        let a = rng.unit() * std::f64::consts::TAU;
        let s = if rng.chance(20) { 0.0 } else { speed };
        vel.push([s * a.cos() as f32, s * a.sin() as f32, 0.0]);
        players.push(rng.chance(85).then_some([o, [o[0] - 16.0, o[1] - 16.0, o[2] - 36.0], [o[0] + 16.0, o[1] + 16.0, o[2] + 36.0]]));
    }
    let nframes = if rng.chance(85) { 64 } else { rng.below(65) as usize };
    // The newest frame sent a little before now; older ones `dt` apart, with jitter and repeats.
    let lead = pick!(rng, [0.0, dt, rng.unit() * 0.1]);
    let mut frames = Vec::new();
    let mut t = realtime - lead;
    for i in 0..64 {
        if i >= nframes {
            frames.push((0.0, Vec::new()));
            continue;
        }
        let mut states = Vec::new();
        if rng.chance(10) {
            states.push(StateFields { number: pick!(rng, [0, maxclients as i32 + 1, 600]), origin: [1.0, 2.0, 3.0], health: 100, effects: 0 });
        }
        let age = (realtime - t) as f32;
        for (k, p) in players.iter().enumerate() {
            if rng.chance(5) {
                continue;
            }
            let o = p.map(|p| p[0]).unwrap_or([5.0, 6.0, 7.0]);
            let mut origin = [o[0] - vel[k][0] * age, o[1] - vel[k][1] * age, o[2] - vel[k][2] * age];
            if rng.chance(2) {
                origin[rng.below(3) as usize] += pick!(rng, [64.0, 64.5, -65.0, 300.0]);
            }
            let health = if rng.chance(3) { pick!(rng, [0, -5]) } else { 100 };
            let effects = if rng.chance(3) { 32 } else { pick!(rng, [0, 0, 8]) };
            states.push(StateFields { number: k as i32 + 1, origin, health, effects });
        }
        frames.push((t, states));
        t -= if rng.chance(5) { 0.0 } else if rng.chance(3) { 1.5 } else { dt * (0.5 + rng.unit()) };
    }
    let scene = Scene {
        me,
        players,
        latency: pick!(rng, [0.0f32, 0.1, 0.1, 0.5, 1.5, 2.0, rng.unit() as f32 * 2.0]),
        lerp_msec: pick!(rng, [0i16, 0, 100, 101, 50, -20, rng.below(300) as i16]),
        next_messageinterval: pick!(rng, [0.05, 1.0 / 60.0, 0.01, rng.unit() * 0.2]),
        realtime,
        maxunlag: pick!(rng, [0.5f32, 0.5, 0.0, -1.0, 0.05, rng.unit() as f32]),
        unlagpush: pick!(rng, [0.0f32, 0.0, 0.05, -0.05, 2.0]),
        frames,
    };
    let unlag = if rng.chance(10) { 0.0 } else { 1.0 };
    let lc = !rng.chance(10);
    let mut moves = Vec::new();
    for (k, p) in scene.players.iter().enumerate() {
        if rng.chance(10) {
            let o = p.map(|p| p[0]).unwrap_or_default();
            moves.push((k, [o[0] + 1.0, o[1], o[2]]));
        }
    }
    Case { scene, unlag, lc, nframes, moves }
}

fn f(x: f32) -> String {
    format!("{:x}", x.to_bits())
}
fn d(x: f64) -> String {
    format!("{:x}", x.to_bits())
}
fn v(x: V) -> String {
    format!("{} {} {}", f(x[0]), f(x[1]), f(x[2]))
}

fn input(c: &Case) -> String {
    let s = &c.scene;
    let mut out = format!(
        "S {} {} {} {} {} {} {} {} {} {} {}\n",
        s.players.len(),
        s.me,
        f(s.latency),
        s.lerp_msec,
        d(s.next_messageinterval),
        d(s.realtime),
        f(s.maxunlag),
        f(s.unlagpush),
        f(c.unlag),
        c.lc as i32,
        c.nframes
    );
    for p in &s.players {
        let [o, lo, hi] = p.unwrap_or([[5.0, 6.0, 7.0]; 3]);
        out += &format!("P {} {} {} {}\n", p.is_some() as i32, v(o), v(lo), v(hi));
    }
    for (t, states) in &s.frames[..c.nframes] {
        out += &format!("F {} {}", d(*t), states.len());
        for st in states {
            out += &format!(" {} {} {} {}", st.number, v(st.origin), st.health, st.effects);
        }
        out += "\n";
    }
    for (k, o) in &c.moves {
        out += &format!("M {k} {}\n", v(*o));
    }
    out + "E\n"
}

fn hv(w: &[String]) -> V {
    let g = |s: &String| f32::from_bits(u32::from_str_radix(s, 16).unwrap());
    [g(&w[0]), g(&w[1]), g(&w[2])]
}

fn bits(x: V) -> [u32; 3] {
    x.map(f32::to_bits)
}

/// The first difference: its kind (for the x87 tally) and the full report.
type Diff = (&'static str, String);

/// Compares one scene bit for bit; returns (rewound, moved players, D6 differences), or the first difference.
fn check(c: &Case, out: &[Vec<String>], n: usize) -> Result<(bool, usize, usize), Diff> {
    let s = &c.scene;
    let ctx = || format!("scene {n}: {}", input(c));
    // `SV_ShouldUnlagForPlayer`: multiplayer, `sv_unlag`, `cl_lc`, and the moving client spawned.
    let unlags = s.players.len() > 1 && c.unlag != 0.0 && c.lc && s.players[s.me].is_some();
    let interp = if unlags { rewind(s) } else { None };
    let has_update = interp.is_some();
    let interp = interp.unwrap_or_else(|| vec![Interp::default(); s.players.len()]);
    let mut lines = out.iter();
    let u = lines.next().unwrap();
    if u[1] != (has_update as i32).to_string() {
        return Err(("has_update", format!("has_update: C {}; {}", u[1], ctx())));
    }
    for (k, l) in interp.iter().enumerate() {
        let w = lines.next().unwrap();
        assert_eq!(w[0], "I");
        let flags: Vec<bool> = w[2..6].iter().map(|x| x == "1").collect();
        const FLAGS: [&str; 4] = ["active", "moving", "firstframe", "nointerp"];
        for (j, ours) in [l.active, l.moving, l.firstframe, l.nointerp].into_iter().enumerate() {
            if flags[j] != ours {
                return Err((FLAGS[j], format!("client {k} {}: C {}, ours {ours}; {}", FLAGS[j], flags[j], ctx())));
            }
        }
        const FIELDS: [&str; 6] = ["mins", "maxs", "curpos", "oldpos", "newpos", "finalpos"];
        for (j, x) in [l.mins, l.maxs, l.curpos, l.oldpos, l.newpos, l.finalpos].iter().enumerate() {
            let theirs = hv(&w[6 + 3 * j..]);
            if bits(theirs) != bits(*x) {
                return Err((FIELDS[j], format!("client {k} {}: C {theirs:?}, ours {x:?}; {}", FIELDS[j], ctx())));
            }
        }
    }
    let mut now: Vec<V> = s.players.iter().map(|p| p.map(|p| p[0]).unwrap_or([5.0, 6.0, 7.0])).collect();
    let mut moved = 0;
    for (k, l) in interp.iter().enumerate() {
        if l.moving {
            now[k] = l.curpos;
            moved += 1;
        }
    }
    for (k, o) in now.iter().enumerate() {
        let w = lines.next().unwrap();
        assert_eq!(w[0], "A");
        let theirs = hv(&w[2..]);
        if bits(theirs) != bits(*o) {
            return Err(("origin after the setup", format!("client {k} after the setup: C {theirs:?}, ours {o:?}; {}", ctx())));
        }
    }
    for (k, o) in &c.moves {
        now[*k] = *o;
    }
    let mut d6 = 0;
    for (k, o) in now.iter().enumerate() {
        let w = lines.next().unwrap();
        assert_eq!(w[0], "R");
        let ours = if k != s.me && s.players[k].is_some() { put_back(&interp[k], *o).unwrap_or(*o) } else { *o };
        let theirs = hv(&w[2..]);
        if bits(theirs) != bits(ours) {
            // D6: C skips a player the rewind moved by no more than ON_EPSILON on every axis, leaving it rewound.
            let l = &interp[k];
            let within = (0..3).all(|a| (l.oldpos[a] - l.newpos[a]).abs() <= 0.1);
            if !(within && bits(theirs) == bits(*o) && bits(ours) == bits(l.oldpos)) {
                return Err(("origin after the restore", format!("client {k} after the restore: C {theirs:?}, ours {ours:?}; {}", ctx())));
            }
            d6 += 1;
        }
    }
    Ok((has_update, moved, d6))
}

#[test]
fn the_rewind_and_restore_equal_the_engines_own() {
    for flavour in ["sse2", "x87"] {
        let Some(mut o) = Oracle::start(flavour) else { continue };
        let mut rng = Rng(0x5eed_0003_u64 ^ flavour.len() as u64);
        let (mut rewound, mut moved, mut d6) = (0, 0, 0);
        let mut x87: std::collections::BTreeMap<&str, (usize, String)> = Default::default();
        let n = 20_000;
        for i in 0..n {
            let mut c = gen(&mut rng);
            // A slow player rewound by less than ON_EPSILON, now and then: the D6 case.
            if i % 50 == 0 {
                for (_, st) in c.scene.frames.iter_mut() {
                    for x in st.iter_mut() {
                        if let Some(p) = c.scene.players.get(x.number.max(1) as usize - 1).copied().flatten() {
                            x.origin = [p[0][0] + 0.05, p[0][1], p[0][2]];
                        }
                    }
                }
            }
            let out = o.run(&input(&c));
            match check(&c, &out, i) {
                Ok((r, m, x)) => {
                    rewound += r as usize;
                    moved += m;
                    d6 += x;
                }
                // The SSE2 build is the numeric reference (D14): bit for bit.
                Err((_, report)) if flavour == "sse2" => panic!("{report}"),
                Err((kind, report)) => x87.entry(kind).or_insert((0, report)).0 += 1,
            }
        }
        eprintln!("{flavour}: {n} scenes, {rewound} rewound, {moved} players moved, {d6} restored exactly where C leaves them rewound (D6)");
        assert!(rewound > n / 3 && moved > n && d6 > 0, "coverage: rewound {rewound}, moved {moved}, D6 {d6}");
        // The x87 build keeps intermediates in extended precision (D14): the rewound time `finalpush`, compared unrounded
        // with the send times (`sv_pmove.c:729`, `:761`), so the walk can stop a frame apart (`finalpos`, then the rest);
        // the teleport test's difference (`:674`); the interpolation (`:820-821`). Only those, and what follows from
        // them, may differ; the first difference of each kind is printed.
        for (kind, (count, report)) in &x87 {
            eprintln!("x87: {count} scenes differ first in {kind}; e.g. {}", &report[..report.len().min(300)]);
        }
        let explained = ["finalpos", "moving", "nointerp", "curpos", "newpos", "origin after the setup", "origin after the restore"];
        assert!(x87.keys().all(|k| explained.contains(k)), "x87 differences outside the extended-precision expressions: {:?}", x87.keys());
    }
}

/// The comparison catches a wrong rewind: the oracle answers for each scene, our side is checked with one input off.
#[test]
fn a_wrong_rewind_is_caught() {
    let Some(mut o) = Oracle::start("sse2") else { return };
    let mut rng = Rng(0xfa17);
    type Fault = (&'static str, fn(&mut Scene));
    let faults: [Fault; 4] = [
        ("latency + 10 ms", |s| s.latency += 0.01),
        ("lerp_msec + 30", |s| s.lerp_msec += 30),
        ("sv_unlagpush + 20 ms", |s| s.unlagpush += 0.02),
        ("newest frame dropped", |s| {
            s.frames.remove(0);
            s.frames.push((0.0, Vec::new()));
        }),
    ];
    for (name, fault) in faults {
        let mut caught = 0;
        for i in 0..500 {
            let mut c = gen(&mut rng);
            let out = o.run(&input(&c));
            fault(&mut c.scene);
            caught += check(&c, &out, i).is_err() as usize;
        }
        eprintln!("{name}: caught in {caught} of 500 scenes");
        assert!(caught > 0, "{name}: never caught in 500 scenes");
    }
}
