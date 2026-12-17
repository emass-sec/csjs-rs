// SPDX-License-Identifier: GPL-3.0-or-later
//! `csrs-server`: the Rust engine with a game, serving a map over WebSocket.
//!
//! Usage: `csrs-server --root <game-data root> [--game-dir <folder>] [--map de_dust2] [--listen 127.0.0.1:27016] [--maxplayers 4]
//! [--game synth | --game library --library <cs_server.so> [--fs-stdio <libcsrs_fs_stdio.so>]] [--seed N] [--seconds N] [--max-edicts N]
//! [--cvar name=value]... [--frame-dump <path>] [--nudge t:dz[,t:dz]...] [--duel a,b]
//! [--record <file>] [--replay <file>] [--metrics <file>] [--console <file>] [--movelog <file>] [--allow-unpinned-nav]`
//! `--listen` defaults to loopback only (S4-R A1); a container passes `--listen 0.0.0.0:27016` and publishes the port on
//! 127.0.0.1. Do not expose the server to untrusted clients: `docs/network-exposure.md`.
//!
//! **Play-session tooling (S4 PT phase 2).**
//! - `--record <file>` keeps the session's recording ([`csrs_host::record`]): each frame's host times, the datagrams
//!   it read, the peers that closed, a digest of what each step sent, and the console's marks. Not with `--duel` or
//!   `--nudge`, which change the game outside its inputs.
//! - `--replay <file>` replays a recording offline, with no listener: the server starts as the arguments say (they must
//!   be the recorded ones but for the tooling options; a recording made with others, or cut short, is refused: S4-R
//!   R10), runs the recorded frames and compares
//!   what it sends with the recorded digests. One JSON line; exit 0 when every step sent the same bytes, 1 otherwise.
//! - `--metrics <file>` appends one JSON line per second: frames, frame cost percentiles (the server's own work per
//!   frame) and the longest gap between frames, packets and bytes in and out in that second, entities in use, the
//!   clients, the engine messages printed, and the marks of that second.
//! - `--trace all|<part>[,<part>...]` starts with the game adapter's call trace on (to stderr), all calls or only those
//!   whose name contains a part; with `--replay` it shows a recorded session's calls in order, offline.
//! - `--console <file>` reads commands appended to that file (one per line, checked four times a second): `mark
//!   <note>` (a timestamped marker in the status output, the metrics and the recording), `trace on|off` (the game
//!   adapter's call trace to stderr), `trace filter <part>[,<part>...]|off` (only calls whose name contains a part),
//!   `status` (a status line now). Any other line goes to the engine's console between frames (S4 task 9): the
//!   engine's `exec`, `kick`, `echo`, `wait`, a cvar read or write, or one of the game's commands (`bot_add_t`,
//!   `bot_kick`, `bot_quota 2`); it changes the simulation, so it is kept in the recording (`--record`) and a replay
//!   runs it at the same point. Each command is echoed as `console: ...`.
//! - `--movelog <file>` (PT phase 2 diagnostics) writes one JSON line per client move packet as the server ran it:
//!   the commands' `msec` and angles, the netchan's sequence and drops, backups replayed, clock-gate refusals,
//!   origin and velocity, and the lag-compensation rewind's counters (`Engine::set_move_log`). It only observes, so
//!   it can run live or with `--replay`, where it recovers a recorded session's movement exactly.
//!
//! `--nudge` (diagnostics, pairs in time order) moves player 1 up by `dz` units `t` seconds after start ([`csrs_engine::Engine::nudge_entity`]):
//! the positive control of a prediction measurement, as S1's `ent_fire 1 moveup` was on the C server.
//!
//! `--duel a,b` (diagnostics, S4 M3) arranges a duel between players `a` and `b` (entity numbers) for automated
//! browser sessions, as an operator's `setpos` and a turn of the head would: each time both are alive again (once a
//! round, and again after a restart respawns both), one of them is placed at the spawn point nearest the other (96 to
//! 400 units away), and the other's view is turned to its body, its origin ([`csrs_engine::Engine::place_entity`],
//! [`csrs_engine::Engine::face_entity`]); `a` shoots first, and the roles swap after a death. `--duel a,b,head` aims
//! 24 units higher, at the head, which a standing player's pose can leave just outside the line (the head hitbox is
//! 8 x 9 x 5 units, seen in run s6d-duel5). The game is not told: what follows is the game's own combat.
//!
//! `--frame-dump` (diagnostics) writes every client frame's entity states as the engine stored them, before the
//! wire's quantization ([`csrs_engine::FrameRecord`]), for `verify_capture --server-frames`. Layout (little-endian):
//! the magic `CSRSFRM\0`, a `u32` version (1), then per frame `u8 client, u32 sequence, f64 time, i32 delta_sequence,
//! u16 count`, and per entity `u16 length` and the `entity_state_t` image.
//!
//! `--game library` (i686 Linux builds only; S4 task 6c, M2) hosts the game library through `csrs-gamedll` on its
//! C-layout store, with the native port of ReGameDLL's delta encoders. `--fs-stdio` names the `csrs-fs-stdio`
//! library the game opens as `filesystem_stdio.so` (default: `libcsrs_fs_stdio.so` beside this program; S4 6e).
//!
//! The root is the folder holding `cstrike/` and `valve/`; it is checked before anything loads. `--game-dir` names a
//! folder searched before the root's, as the C server searches its own writable `cstrike/` before `-rodir` (the CSJS
//! image keeps `server.cfg` and `mapcycle.txt` there; the server runs its `server.cfg` after the `--cvar` values, as C runs it after the command line, then the
//! map's `maps/<map>_load.cfg`). The engine's
//! messages go to stderr; one status line per second to stdout.

use std::net::SocketAddr;
use std::path::PathBuf;

use csrs_engine::time::Clock;
use csrs_game_synth::Synth;
use csrs_host::clock::MonotonicClock;
use csrs_host::files::DirResources;
use csrs_host::server::{no_encoder, Config, Server};
use csrs_host::ws::WsTransport;

fn main() {
    let mut args = std::env::args().skip(1);
    let mut root: Option<PathBuf> = None;
    let mut game_dir: Option<PathBuf> = None;
    let mut fs_stdio: Option<PathBuf> = None;
    // Local only unless asked (S4-R A1): the server has no password check, authentication or `Origin` check yet.
    let mut listen: SocketAddr = "127.0.0.1:27016".parse().unwrap();
    let mut cfg = Config::default();
    let mut game = "synth".to_owned();
    let mut seconds: Option<f64> = None;
    let mut library: Option<PathBuf> = None;
    let mut dump: Option<PathBuf> = None;
    let mut nudges: Vec<(f64, f32)> = Vec::new();
    let mut duel: Option<(usize, usize, f32)> = None;
    let (mut record, mut replay, mut metrics, mut console): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) = (None, None, None, None);
    let mut movelog: Option<PathBuf> = None;
    let mut trace: Option<String> = None;
    // The arguments that define the session, for a recording's header (the tooling options left out).
    let mut header: Vec<String> = Vec::new();
    while let Some(a) = args.next() {
        let tooling = matches!(a.as_str(), "--record" | "--replay" | "--metrics" | "--console" | "--listen" | "--seconds" | "--trace" | "--movelog");
        let mut val = || {
            let v = args.next().unwrap_or_else(|| die(&format!("{a} needs a value")));
            if !tooling {
                header.push(format!("{a} {v}"));
            }
            v
        };
        match a.as_str() {
            "--record" => record = Some(PathBuf::from(val())),
            "--replay" => replay = Some(PathBuf::from(val())),
            "--metrics" => metrics = Some(PathBuf::from(val())),
            "--console" => console = Some(PathBuf::from(val())),
            "--movelog" => movelog = Some(PathBuf::from(val())),
            "--trace" => trace = Some(val()),
            "--root" => root = Some(PathBuf::from(val())),
            "--game-dir" => game_dir = Some(PathBuf::from(val())),
            "--map" => cfg.map = val(),
            "--listen" => listen = val().parse().unwrap_or_else(|_| die("bad --listen")),
            "--maxplayers" => cfg.max_clients = val().parse().unwrap_or_else(|_| die("bad --maxplayers")),
            "--game" => game = val(),
            "--library" => library = Some(PathBuf::from(val())),
            "--fs-stdio" => fs_stdio = Some(PathBuf::from(val())),
            "--cvar" => {
                let v = val();
                let (k, x) = v.split_once('=').unwrap_or_else(|| die("--cvar needs name=value"));
                cfg.cvars.push((k.to_owned(), x.to_owned()));
            }
            // A flag: the bundled zBot loader is unsafe on a malformed mesh, so only pinned meshes load unless asked.
            "--allow-unpinned-nav" => {
                cfg.allow_unpinned_nav = true;
                header.push(a.clone());
            }
            "--seed" => cfg.seed = val().parse().unwrap_or_else(|_| die("bad --seed")),
            "--max-edicts" => cfg.max_edicts = Some(val().parse().unwrap_or_else(|_| die("bad --max-edicts"))),
            "--seconds" => seconds = Some(val().parse().unwrap_or_else(|_| die("bad --seconds"))),
            "--frame-dump" => dump = Some(PathBuf::from(val())),
            "--nudge" => {
                for p in val().split(',') {
                    let (t, dz) = p.split_once(':').unwrap_or_else(|| die("--nudge needs t:dz"));
                    nudges.push((t.parse().unwrap_or_else(|_| die("bad --nudge time")), dz.parse().unwrap_or_else(|_| die("bad --nudge dz"))));
                }
            }
            "--duel" => {
                let v = val();
                let f: Vec<&str> = v.split(',').collect();
                let n = |s: &str| s.parse().unwrap_or_else(|_| die("bad --duel"));
                duel = match f[..] {
                    [a, b] => Some((n(a), n(b), 0.0)),
                    [a, b, "head"] => Some((n(a), n(b), 24.0)),
                    _ => die("--duel needs a,b or a,b,head"),
                };
            }
            _ => die(&format!("unknown argument {a}")),
        }
    }
    let root = root.unwrap_or_else(|| die("--root is required"));
    let mut files = DirResources::open(&root).unwrap_or_else(|e| die(&e.to_string()));
    if let Some(g) = &game_dir {
        files = files.with_game_dir(g);
    }
    if (record.is_some() || replay.is_some()) && (duel.is_some() || !nudges.is_empty()) {
        die("--record and --replay cannot be used with --duel or --nudge (they change the game outside its inputs)");
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86")))]
    if let Some(t) = &trace {
        die(&format!("--trace {t}: no game adapter in this build"));
    }
    let run = Run { trace, listen, seconds, dump, nudges, duel, record, replay, metrics, console, movelog, header: header.join("\n") };
    let mut clock = MonotonicClock::default();
    match game.as_str() {
        "synth" => go(Server::load(files, &cfg, Synth::default(), no_encoder(), clock.now()), &mut clock, run),
        #[cfg(all(target_os = "linux", target_arch = "x86"))]
        "library" => {
            let lib = library.unwrap_or_else(|| die("--game library needs --library <cs_server.so>"));
            let now = clock.now();
            // The game's file system (`csrs-fs-stdio`): given, or beside this program.
            let fs = fs_stdio.take().or_else(|| {
                let p = std::env::current_exe().ok()?.parent()?.join("libcsrs_fs_stdio.so");
                p.is_file().then_some(p)
            });
            if fs.is_none() {
                eprintln!("csrs-server: no libcsrs_fs_stdio.so (--fs-stdio): the game gets no file system; hostage_ai_enable 1 and bots' chatter would stop the server");
            }
            go(library_server(&lib, fs, files, &cfg, now), &mut clock, run)
        }
        _ => die(if cfg!(all(target_os = "linux", target_arch = "x86")) { "--game: synth or library" } else { "--game: synth (library needs an i686 Linux build)" }),
    }
    let _ = library;
    let _ = fs_stdio;
}

/// The game library on the adapter's C-layout store: the library opened on the store, the engine made with it and
/// the library's legacy hooks, then started as any server.
#[cfg(all(target_os = "linux", target_arch = "x86"))]
fn library_server(lib: &std::path::Path, fs: Option<PathBuf>, files: DirResources, cfg: &Config, now: f64) -> Result<Server<csrs_gamedll::CGame, csrs_gamedll::CEdictStore>, String> {
    use csrs_engine::{Engine, Settings};
    let max_edicts = Server::<csrs_gamedll::CGame, csrs_gamedll::CEdictStore>::max_edicts(&files, cfg);
    // The string arena grows as the library allocates (6b-R); this is its first block.
    let mut store = csrs_gamedll::CEdictStore::new(max_edicts, 1 << 16).map_err(|e| format!("store: {e:?}"))?;
    let game = csrs_gamedll::CGame::open(lib, &mut store, csrs_gamedll::Config { filesystem: fs, allow_unpinned_nav: cfg.allow_unpinned_nav, ..csrs_gamedll::Config::default() })
        .map_err(|e| format!("{}: {e:?}", lib.display()))?;
    // A failed world query stops the server, as an unimplemented engine function does (M3): a hitbox trace the engine
    // cannot answer must not read as a miss.
    let mut engine = Engine::new(store, Settings { max_clients: cfg.max_clients, max_edicts, stop_on_world_error: true, ..Settings::default() }, cfg.seed);
    engine.set_legacy_hooks(game.legacy_hooks());
    // Hitbox traces use the game's bone setup, as C's do (`Mod_InitStudioAPI`); without one they stop the server.
    if let Some(b) = game.bones() {
        engine.set_bones(b);
    }
    Server::start(engine, files, cfg, game, Box::new(csrs_delta::encoders::ReGame::new(-1)), now)
}

/// The options of one run besides the server's own configuration.
struct Run {
    /// `--trace`: applied once the game library is loaded (loading sets the adapter's trace from its configuration).
    /// Read only where the adapter exists (elsewhere `--trace` is refused when parsed).
    #[cfg_attr(not(all(target_os = "linux", target_arch = "x86")), allow(dead_code))]
    trace: Option<String>,
    listen: SocketAddr,
    seconds: Option<f64>,
    dump: Option<PathBuf>,
    nudges: Vec<(f64, f32)>,
    duel: Option<(usize, usize, f32)>,
    record: Option<PathBuf>,
    replay: Option<PathBuf>,
    metrics: Option<PathBuf>,
    console: Option<PathBuf>,
    movelog: Option<PathBuf>,
    /// The session-defining arguments, one per line (a recording's header).
    header: String,
}

/// Replays (`--replay`) or serves.
fn go<G, S>(server: Result<Server<G, S>, String>, clock: &mut MonotonicClock, run: Run)
where
    S: csrs_game::EntityStore,
    G: for<'a> csrs_game::Game<csrs_engine::Cx<'a, S>>,
{
    let mut s = server.unwrap_or_else(|e| die(&e));
    #[cfg(all(target_os = "linux", target_arch = "x86"))]
    if let Some(t) = &run.trace {
        csrs_gamedll::report::set_trace_filter((t != "all").then(|| t.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect()));
        csrs_gamedll::report::set_trace(true);
    }
    if let Some(path) = &run.movelog {
        let f = std::fs::File::create(path).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
        s.set_move_log(std::io::BufWriter::new(f));
    }
    if let Some(path) = &run.replay {
        let file = std::fs::File::open(path).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
        let (session, truncated) = csrs_host::record::read(std::io::BufReader::new(file)).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
        csrs_host::record::replayable(&session, truncated, &run.header).unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
        let began = std::time::Instant::now();
        let o = s.replay(&session.events);
        for m in s.engine.take_messages() {
            eprintln!("engine: {m}");
        }
        let first = o.first_difference.map_or("null".to_owned(), |(f, want, got)| format!("{{\"after_frames\":{f},\"recorded\":[{},\"{:016x}\"],\"replayed\":[{},\"{:016x}\"]}}", want.count, want.hash, got.count, got.hash));
        println!(
            "{{\"replay\":\"{}\",\"truncated\":{truncated},\"same_arguments\":{},\"frames\":{},\"datagrams_in\":{},\"datagrams_out\":{},\"marks\":{},\"differing_steps\":{},\"first_difference\":{first},\"seconds\":{:.1}}}",
            path.display(),
            session.header == run.header,
            o.frames,
            o.datagrams_in,
            o.datagrams_out,
            o.marks.len(),
            o.differing_steps,
            began.elapsed().as_secs_f64()
        );
        // `exit` runs no destructors: the move log's buffer is written out first.
        if let Some(w) = s.movelog.as_mut() {
            std::io::Write::flush(w).unwrap_or_else(|e| die(&format!("move log: {e}")));
        }
        std::process::exit(if o.differing_steps == 0 && o.frames > 0 { 0 } else { 1 });
    }
    if let Some(path) = &run.record {
        s.recorder = Some(csrs_host::record::Recorder::create(path, &run.header).unwrap_or_else(|e| die(&format!("{}: {e}", path.display()))));
        println!("csrs-server: recording to {}", path.display());
    }
    let mut t = WsTransport::bind(run.listen).unwrap_or_else(|e| die(&format!("listen {}: {e}", run.listen)));
    if std::env::var_os("CSRS_EXPERIMENT_DEFER_SEND").is_some() {
        t.defer_send = true;
        println!("csrs-server: experimental: writes deferred to the next frame (CSRS_EXPERIMENT_DEFER_SEND)");
    }
    serve(s, &mut t, clock, run);
}

/// The console file's commands appended since the last read (`--console`).
struct Console {
    path: PathBuf,
    offset: u64,
    partial: String,
}

impl Console {
    fn lines(&mut self) -> Vec<String> {
        use std::io::{Read, Seek};
        let Ok(mut f) = std::fs::File::open(&self.path) else { return Vec::new() };
        let len = f.metadata().map_or(0, |m| m.len());
        if len < self.offset {
            self.offset = 0; // truncated: read from the start
        }
        let mut b = String::new();
        if f.seek(std::io::SeekFrom::Start(self.offset)).is_err() || f.read_to_string(&mut b).is_err() {
            return Vec::new();
        }
        self.offset += b.len() as u64;
        self.partial.push_str(&b);
        let mut out = Vec::new();
        while let Some(i) = self.partial.find('\n') {
            let line: String = self.partial.drain(..=i).collect();
            let line = line.trim().to_owned();
            if !line.is_empty() {
                out.push(line);
            }
        }
        out
    }
}

/// This process's CPU time (user plus system, in clock ticks of 1/100 s) and resident memory in bytes, from
/// `/proc/self` (Linux; `None` elsewhere or when unreadable).
fn process_usage() -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // The fields after the command name, which is in parentheses and may hold spaces.
    let f: Vec<&str> = stat.get(stat.rfind(')')? + 2..)?.split(' ').collect();
    let ticks = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = statm.split(' ').nth(1)?.parse().ok()?;
    Some((ticks, pages * 4096))
}

/// The value at fraction `q` of sorted `v` (nearest rank), in milliseconds.
fn pct(v: &[f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let i = ((q * v.len() as f64).ceil() as usize).clamp(1, v.len()) - 1;
    v[i] * 1000.0
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn serve<G, S>(mut s: Server<G, S>, t: &mut WsTransport, clock: &mut MonotonicClock, run: Run)
where
    S: csrs_game::EntityStore,
    G: for<'a> csrs_game::Game<csrs_engine::Cx<'a, S>>,
{
    use std::io::Write;
    let Run { seconds, dump, mut nudges, duel, metrics, console, .. } = run;
    let mut metrics = metrics.map(|p| {
        std::io::BufWriter::new(std::fs::OpenOptions::new().create(true).append(true).open(&p).unwrap_or_else(|e| die(&format!("{}: {e}", p.display()))))
    });
    let mut console = console.map(|path| {
        // Commands appended from now on (a file left from an earlier run is not replayed).
        let offset = std::fs::metadata(&path).map_or(0, |m| m.len());
        Console { path, offset, partial: String::new() }
    });
    let mut next_console = 0.0f64;
    let mut marks: Vec<(f64, String)> = Vec::new();
    let mut force_status = false;
    let mut last_meter = s.meter;
    let mut messages_this_second = (0u64, 0u64);
    // No interval before the first metrics line: its CPU share is null.
    let mut last_usage = (process_usage(), f64::NAN);
    let mut dump = dump.map(|p| {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&p).unwrap_or_else(|e| die(&format!("{}: {e}", p.display()))));
        f.write_all(b"CSRSFRM\0").and_then(|_| f.write_all(&1u32.to_le_bytes())).unwrap_or_else(|e| die(&format!("frame dump: {e}")));
        s.engine.record_frames(true);
        f
    });
    println!("csrs-server: {} players, {} entity slots in use, listening on {}/ws", s.engine.settings().max_clients, s.engine.slots().iter().filter(|x| !x.free).count(), t.local_addr().map(|a| a.to_string()).unwrap_or_default());
    let start = clock.now();
    let mut next_status = start + 1.0;
    let mut clock2 = *clock;
    // Frame timing for the status line (S4 6c part 5): frames since the last line, and the longest gap between two.
    let (mut frames, mut last_frame, mut max_gap) = (0u32, start, 0.0f64);
    // `--duel`: whether the pair was arranged since both were last alive, and how many arrangements so far.
    let (mut arranged, mut duels) = (false, 0u32);
    // The roles swap after a death (a round fought), not after a restart.
    let (mut b_shoots, mut died) = (false, false);
    // Their origins after the last frame: a jump of more than 64 units is a respawn (a restart respawns both while they
    // stay alive), which arranges the pair again.
    let mut last_at: [Option<[f32; 3]>; 2] = [None, None];
    let spawns = spawn_points(&s.engine);
    s.run(t, clock, |s| {
        let at = clock2.now();
        frames += 1;
        max_gap = max_gap.max(at - last_frame);
        last_frame = at;
        for m in s.engine.take_messages() {
            messages_this_second.0 += 1;
            messages_this_second.1 += u64::from(m.contains("rror") || m.contains("refus"));
            eprintln!("engine: {m}");
        }
        s.engine.take_sound_events();
        let since = clock2.now() - start;
        if let Some(c) = console.as_mut().filter(|_| since >= next_console) {
            next_console = since + 0.25;
            for line in c.lines() {
                println!("console: {line}");
                let (cmd, rest) = line.split_once(' ').map_or((line.as_str(), ""), |(a, b)| (a, b.trim()));
                match (cmd, rest) {
                    ("mark", note) => {
                        println!("MARK t {since:.3} sv.time {:.2} {note}", s.engine.time());
                        if let Some(r) = s.recorder.as_mut() {
                            if let Err(e) = r.mark(since, note) {
                                s.record_error.get_or_insert(e);
                            }
                        }
                        marks.push((since, note.to_owned()));
                    }
                    ("status", _) => force_status = true,
                    ("trace", "on" | "off") => {
                        #[cfg(all(target_os = "linux", target_arch = "x86"))]
                        csrs_gamedll::report::set_trace(rest == "on");
                        #[cfg(not(all(target_os = "linux", target_arch = "x86")))]
                        println!("console: no game adapter in this build: the trace has no effect");
                    }
                    ("trace", f) if f.starts_with("filter ") => {
                        let parts = f["filter ".len()..].trim();
                        let filter = (parts != "off").then(|| parts.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect::<Vec<_>>());
                        #[cfg(all(target_os = "linux", target_arch = "x86"))]
                        csrs_gamedll::report::set_trace_filter(filter);
                        #[cfg(not(all(target_os = "linux", target_arch = "x86")))]
                        let _ = filter;
                    }
                    // Anything else is a line for the engine's console (S4 task 9): its commands (`kick`, `exec`),
                    // cvars, and the game's (`bot_add_t`, `bot_kick`), run now, between frames, and recorded.
                    _ => s.console_command(&line),
                }
            }
        }
        while nudges.first().is_some_and(|n| since >= n.0) {
            let (t, dz) = nudges.remove(0);
            let done = s.engine.nudge_entity(1, dz);
            println!("nudge at {t:.1} s: player 1 up {dz} units ({})", if done { "moved" } else { "slot not in use" });
        }
        if let Some((a, b, aim_dz)) = duel {
            let both = alive(&s.engine, a) && alive(&s.engine, b);
            let at = [a, b].map(|i| csrs_game::EntityStore::get(s.engine.store(), i).map(csrs_game::Record::origin));
            let respawned = at.iter().zip(&last_at).any(|(n, l)| matches!((n, l), (Some(n), Some(l)) if (0..3).map(|k| (n[k] - l[k]).powi(2)).sum::<f32>() > 64.0 * 64.0));
            if both && (!arranged || respawned) {
                if died {
                    b_shoots = !b_shoots;
                    died = false;
                }
                let (shooter, target) = if b_shoots { (b, a) } else { (a, b) };
                if let Some(line) = arrange_duel(&mut s.engine, &spawns, shooter, target, aim_dz) {
                    println!("duel {duels} at {since:.1} s: {line}");
                    duels += 1;
                }
            }
            if arranged && !both {
                died = true;
            }
            arranged = both;
            // After an arrangement the placed player has jumped too; read the origins again.
            last_at = [a, b].map(|i| csrs_game::EntityStore::get(s.engine.store(), i).map(csrs_game::Record::origin));
        }
        if let Some(f) = dump.as_mut() {
            // Flushed every frame: the server is usually stopped by a signal.
            let records = s.engine.take_frame_records();
            let r = records.iter().try_for_each(|r| {
                f.write_all(&[r.client])?;
                f.write_all(&r.sequence.to_le_bytes())?;
                f.write_all(&r.time.to_le_bytes())?;
                f.write_all(&r.delta_sequence.to_le_bytes())?;
                f.write_all(&(r.entities.len() as u16).to_le_bytes())?;
                r.entities.iter().try_for_each(|e| {
                    f.write_all(&(e.len() as u16).to_le_bytes())?;
                    f.write_all(e)
                })
            });
            if let Err(e) = r.and_then(|_| f.flush()) {
                die(&format!("frame dump: {e}"));
            }
        }
        let now = clock2.now();
        if now >= next_status || std::mem::take(&mut force_status) {
            next_status = now + 1.0;
            if let Some(r) = s.recorder.as_mut() {
                if let Err(e) = r.flush() {
                    s.record_error.get_or_insert(e);
                }
            }
            // Once a second, so a stopped server loses at most a second of it.
            if s.movelog.as_mut().is_some_and(|w| w.flush().is_err()) {
                eprintln!("csrs-server: the move log could not be written; it is off");
                s.movelog = None;
                s.engine.set_move_log(false);
            }
            if let Some(e) = s.record_error.take() {
                eprintln!("csrs-server: the recording stopped being complete: {e}");
                s.recorder = None;
            }
            if let Some(m) = metrics.as_mut() {
                let mut costs = s.take_frame_costs();
                costs.sort_by(f64::total_cmp);
                let (a, b) = (last_meter, s.meter);
                last_meter = b;
                let clients: Vec<String> = s
                    .engine
                    .clients()
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.net.state != csrs_engine::msg::NetState::Free)
                    .map(|(i, c)| format!("{{\"slot\":{i},\"name\":{},\"state\":\"{:?}\",\"active\":{}}}", json_str(&c.name), c.net.state, c.active))
                    .collect();
                let marks_json: Vec<String> = marks.drain(..).map(|(t, n)| format!("{{\"t\":{t:.3},\"note\":{}}}", json_str(&n))).collect();
                let line = format!(
                    "{{\"t\":{:.3},\"sv_time\":{:.3},\"frames\":{},\"frame_ms\":{{\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}},\"max_gap_ms\":{:.1},\"in\":{{\"packets\":{},\"bytes\":{}}},\"out\":{{\"packets\":{},\"bytes\":{}}},\"entities\":{},\"clients\":[{}],\"engine_messages\":{},\"engine_errors\":{},\"marks\":[{}]}}",
                    now - start,
                    s.engine.time(),
                    costs.len(),
                    pct(&costs, 0.5),
                    pct(&costs, 0.95),
                    pct(&costs, 0.99),
                    costs.last().map_or(0.0, |c| c * 1000.0),
                    max_gap * 1000.0,
                    b.packets_in - a.packets_in,
                    b.bytes_in - a.bytes_in,
                    b.packets_out - a.packets_out,
                    b.bytes_out - a.bytes_out,
                    s.engine.slots().iter().filter(|x| !x.free).count(),
                    clients.join(","),
                    messages_this_second.0,
                    messages_this_second.1,
                    marks_json.join(",")
                );
                messages_this_second = (0, 0);
                let usage = process_usage();
                let (cpu, rss) = match (usage, last_usage.0) {
                    // Clock ticks are 1/100 s on Linux (USER_HZ); the share of one core over the interval.
                    (Some((t, r)), Some((t0, _))) if now > last_usage.1 => (format!("{:.1}", (t - t0) as f64 / (now - last_usage.1)), format!("{:.1}", r as f64 / 1048576.0)),
                    (Some((_, r)), _) => ("null".to_owned(), format!("{:.1}", r as f64 / 1048576.0)),
                    _ => ("null".to_owned(), "null".to_owned()),
                };
                last_usage = (usage, now);
                let line = format!("{},\"cpu_percent\":{cpu},\"rss_mb\":{rss}}}", &line[..line.len() - 1]);
                if let Err(e) = writeln!(m, "{line}").and_then(|_| m.flush()) {
                    die(&format!("metrics: {e}"));
                }
            } else {
                s.frame_costs.clear();
                marks.clear();
            }
            // Each client in use and, once it is in the game, its player's authoritative origin and velocity (the
            // engine's record, not the quantized copy the client gets) and its last command's moves.
            let names: Vec<String> = s
                .engine
                .clients()
                .iter()
                .enumerate()
                .filter(|(_, c)| c.net.state != csrs_engine::msg::NetState::Free)
                .map(|(i, c)| {
                    let at = csrs_game::EntityStore::get(s.engine.store(), i + 1)
                        .filter(|_| c.active)
                        .map(|r| {
                            use csrs_game::Record as R;
                            let (o, v, m) = (R::origin(r), R::velocity(r), &c.lastcmd);
                            format!(
                                " origin {:.1} {:.1} {:.1} vel {:.0} {:.0} {:.0} lastcmd fwd {} side {}",
                                o[0], o[1], o[2], v[0], v[1], v[2], m.forwardmove, m.sidemove
                            )
                        })
                        .unwrap_or_default();
                    format!("{i}:{}:{:?}{at}", c.name, c.net.state)
                })
                .collect();
            println!("t {:.1} sv.time {:.2} frames {frames} max_gap_ms {:.1} clients [{}]", now - start, s.engine.time(), max_gap * 1000.0, names.join(" "));
            (frames, max_gap) = (0, 0.0);
        }
        seconds.is_some_and(|d| now - start >= d)
    });
}

/// A player in the game and alive (walking, not dead).
fn alive<S: csrs_game::EntityStore>(e: &csrs_engine::Engine<S>, i: usize) -> bool {
    use csrs_game::Record as R;
    csrs_game::EntityStore::get(e.store(), i).is_some_and(|r| R::movetype(r).0 == 3 && R::deadflag(r) == 0 && R::health(r) > 0.0)
}

/// The origins of the map's spawn points (`info_player_start`, `info_player_deathmatch`) as the game spawned them.
fn spawn_points<S: csrs_game::EntityStore>(e: &csrs_engine::Engine<S>) -> Vec<[f32; 3]> {
    use csrs_game::Record as R;
    (1..e.slots().len())
        .filter_map(|i| csrs_game::EntityStore::get(e.store(), i).map(|r| (e.string(R::classname(r)).into_owned(), R::origin(r))))
        .filter(|(c, _)| c == "info_player_start" || c == "info_player_deathmatch")
        .map(|(_, o)| o)
        .collect()
}

/// `--duel`: `target` at the spawn point nearest `shooter` (96 to 400 units), `shooter` turned to `aim_dz` units above
/// its origin. `None` when no spawn point is in range.
fn arrange_duel<S: csrs_game::EntityStore>(e: &mut csrs_engine::Engine<S>, spawns: &[[f32; 3]], shooter: usize, target: usize, aim_dz: f32) -> Option<String> {
    use csrs_game::Record as R;
    let r = csrs_game::EntityStore::get(e.store(), shooter)?;
    let (at, eye) = (R::origin(r), R::view_ofs(r));
    let d = |s: &[f32; 3]| ((s[0] - at[0]).powi(2) + (s[1] - at[1]).powi(2)).sqrt();
    let spot = spawns.iter().filter(|s| (96.0..=400.0).contains(&d(s))).min_by(|x, y| d(x).total_cmp(&d(y)))?;
    let place = [spot[0], spot[1], spot[2] + 1.0];
    e.place_entity(target, place);
    let (dx, dy, dz) = (place[0] - at[0], place[1] - at[1], place[2] + aim_dz - (at[2] + eye[2]));
    let view = [-dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees(), dy.atan2(dx).to_degrees(), 0.0];
    e.face_entity(shooter, view);
    Some(format!("player {target} placed at {:.0} {:.0} {:.0}, player {shooter} at {:.0} {:.0} {:.0} turned to pitch {:.1} yaw {:.1}", place[0], place[1], place[2], at[0], at[1], at[2], view[0], view[1]))
}

fn die(msg: &str) -> ! {
    eprintln!("csrs-server: {msg}");
    std::process::exit(2)
}
