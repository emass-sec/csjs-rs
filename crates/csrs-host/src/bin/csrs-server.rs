// SPDX-License-Identifier: GPL-3.0-or-later
//! `csrs-server`: the Rust engine with a native game, serving a map over WebSocket.
//!
//! Usage: `csrs-server --root <game-data root> [--map de_dust2] [--listen 0.0.0.0:27016] [--maxplayers 4]
//! [--game synth] [--seed N] [--seconds N] [--max-edicts N]`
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
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| die(&format!("{a} needs a value")));
        match a.as_str() {
            "--root" => root = Some(PathBuf::from(val())),
            "--map" => cfg.map = val(),
            "--listen" => listen = val().parse().unwrap_or_else(|_| die("bad --listen")),
            "--maxplayers" => cfg.max_clients = val().parse().unwrap_or_else(|_| die("bad --maxplayers")),
            "--game" => game = val(),
            "--seed" => cfg.seed = val().parse().unwrap_or_else(|_| die("bad --seed")),
            "--max-edicts" => cfg.max_edicts = Some(val().parse().unwrap_or_else(|_| die("bad --max-edicts"))),
            "--seconds" => seconds = Some(val().parse().unwrap_or_else(|_| die("bad --seconds"))),
            _ => die(&format!("unknown argument {a}")),
        }
    }
    let root = root.unwrap_or_else(|| die("--root is required"));
    let files = DirResources::open(&root).unwrap_or_else(|e| die(&e.to_string()));
    let mut clock = MonotonicClock::default();
    let mut t = WsTransport::bind(listen).unwrap_or_else(|e| die(&format!("listen {listen}: {e}")));
    match game.as_str() {
        "synth" => serve(Server::load(files, &cfg, Synth::default(), no_encoder(), clock.now()), &mut t, &mut clock, seconds),
        _ => die("--game: synth"),
    }
}

fn serve<G>(server: Result<Server<G>, String>, t: &mut WsTransport, clock: &mut MonotonicClock, seconds: Option<f64>)
where
    G: for<'a> csrs_game::Game<csrs_engine::Cx<'a, csrs_game::NativeStore>>,
{
    let mut s = server.unwrap_or_else(|e| die(&e));
    println!("csrs-server: {} players, {} entity slots in use, listening on {}/ws", s.engine.settings().max_clients, s.engine.slots().iter().filter(|x| !x.free).count(), t.local_addr().map(|a| a.to_string()).unwrap_or_default());
    let start = clock.now();
    let mut next_status = start + 1.0;
    let mut clock2 = *clock;
    s.run(t, clock, |s| {
        for m in s.engine.take_messages() {
            eprintln!("engine: {m}");
        }
        s.engine.take_sound_events();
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
            println!("t {:.1} sv.time {:.2} clients [{}]", now - start, s.engine.time(), names.join(" "));
        }
        seconds.is_some_and(|d| now - start >= d)
    });
}

fn die(msg: &str) -> ! {
    eprintln!("csrs-server: {msg}");
    std::process::exit(2)
}
