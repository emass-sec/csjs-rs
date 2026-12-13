// SPDX-License-Identifier: GPL-3.0-or-later
//! `csrs-server`: the Rust engine with a game, serving a map over WebSocket.
//!
//! Usage: `csrs-server --root <game-data root> [--map de_dust2] [--listen 0.0.0.0:27016] [--maxplayers 4]
//! [--game synth | --game library --library <cs_server.so>] [--seed N] [--seconds N] [--max-edicts N]
//! [--cvar name=value]... [--frame-dump <path>] [--nudge t:dz[,t:dz]...]`
//!
//! `--nudge` (diagnostics, pairs in time order) moves player 1 up by `dz` units `t` seconds after start ([`csrs_engine::Engine::nudge_entity`]):
//! the positive control of a prediction measurement, as S1's `ent_fire 1 moveup` was on the C server.
//!
//! `--frame-dump` (diagnostics) writes every client frame's entity states as the engine stored them, before the
//! wire's quantization ([`csrs_engine::FrameRecord`]), for `verify_capture --server-frames`. Layout (little-endian):
//! the magic `CSRSFRM\0`, a `u32` version (1), then per frame `u8 client, u32 sequence, f64 time, i32 delta_sequence,
//! u16 count`, and per entity `u16 length` and the `entity_state_t` image.
//!
//! `--game library` (i686 Linux builds only; S4 task 6c, M2) hosts the game library through `csrs-gamedll` on its
//! C-layout store, with the native port of ReGameDLL's delta encoders.
//!
//! The root is the folder holding `cstrike/` and `valve/`; it is checked before anything loads. The engine's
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
    let mut listen: SocketAddr = "0.0.0.0:27016".parse().unwrap();
    let mut cfg = Config::default();
    let mut game = "synth".to_owned();
    let mut seconds: Option<f64> = None;
    let mut library: Option<PathBuf> = None;
    let mut dump: Option<PathBuf> = None;
    let mut nudges: Vec<(f64, f32)> = Vec::new();
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| die(&format!("{a} needs a value")));
        match a.as_str() {
            "--root" => root = Some(PathBuf::from(val())),
            "--map" => cfg.map = val(),
            "--listen" => listen = val().parse().unwrap_or_else(|_| die("bad --listen")),
            "--maxplayers" => cfg.max_clients = val().parse().unwrap_or_else(|_| die("bad --maxplayers")),
            "--game" => game = val(),
            "--library" => library = Some(PathBuf::from(val())),
            "--cvar" => {
                let v = val();
                let (k, x) = v.split_once('=').unwrap_or_else(|| die("--cvar needs name=value"));
                cfg.cvars.push((k.to_owned(), x.to_owned()));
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
            _ => die(&format!("unknown argument {a}")),
        }
    }
    let root = root.unwrap_or_else(|| die("--root is required"));
    let files = DirResources::open(&root).unwrap_or_else(|e| die(&e.to_string()));
    let mut clock = MonotonicClock::default();
    let mut t = WsTransport::bind(listen).unwrap_or_else(|e| die(&format!("listen {listen}: {e}")));
    match game.as_str() {
        "synth" => serve(Server::load(files, &cfg, Synth::default(), no_encoder(), clock.now()), &mut t, &mut clock, seconds, dump, nudges),
        #[cfg(all(target_os = "linux", target_arch = "x86"))]
        "library" => {
            let lib = library.unwrap_or_else(|| die("--game library needs --library <cs_server.so>"));
            let now = clock.now();
            serve(library_server(&lib, files, &cfg, now), &mut t, &mut clock, seconds, dump, nudges)
        }
        _ => die(if cfg!(all(target_os = "linux", target_arch = "x86")) { "--game: synth or library" } else { "--game: synth (library needs an i686 Linux build)" }),
    }
    let _ = library;
}

/// The game library on the adapter's C-layout store: the library opened on the store, the engine made with it and
/// the library's legacy hooks, then started as any server.
#[cfg(all(target_os = "linux", target_arch = "x86"))]
fn library_server(lib: &std::path::Path, files: DirResources, cfg: &Config, now: f64) -> Result<Server<csrs_gamedll::CGame, csrs_gamedll::CEdictStore>, String> {
    use csrs_engine::{Engine, Settings};
    let max_edicts = Server::<csrs_gamedll::CGame, csrs_gamedll::CEdictStore>::max_edicts(&files, cfg);
    // The string arena grows as the library allocates (6b-R); this is its first block.
    let mut store = csrs_gamedll::CEdictStore::new(max_edicts, 1 << 16).map_err(|e| format!("store: {e:?}"))?;
    let game = csrs_gamedll::CGame::open(lib, &mut store, csrs_gamedll::Config::default()).map_err(|e| format!("{}: {e:?}", lib.display()))?;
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

fn serve<G, S>(server: Result<Server<G, S>, String>, t: &mut WsTransport, clock: &mut MonotonicClock, seconds: Option<f64>, dump: Option<PathBuf>, mut nudges: Vec<(f64, f32)>)
where
    S: csrs_game::EntityStore,
    G: for<'a> csrs_game::Game<csrs_engine::Cx<'a, S>>,
{
    use std::io::Write;
    let mut s = server.unwrap_or_else(|e| die(&e));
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
    s.run(t, clock, |s| {
        let at = clock2.now();
        frames += 1;
        max_gap = max_gap.max(at - last_frame);
        last_frame = at;
        for m in s.engine.take_messages() {
            eprintln!("engine: {m}");
        }
        s.engine.take_sound_events();
        let since = clock2.now() - start;
        while nudges.first().is_some_and(|n| since >= n.0) {
            let (t, dz) = nudges.remove(0);
            let done = s.engine.nudge_entity(1, dz);
            println!("nudge at {t:.1} s: player 1 up {dz} units ({})", if done { "moved" } else { "slot not in use" });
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
        if now >= next_status {
            next_status = now + 1.0;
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

fn die(msg: &str) -> ! {
    eprintln!("csrs-server: {msg}");
    std::process::exit(2)
}
