// SPDX-License-Identifier: GPL-3.0-or-later
//! A server: the engine, a game, the network layer, a map from the game files, and the host loop. The game is a
//! native one on the native store ([`Server::load`]) or any game on any store the caller prepared the engine with
//! ([`Server::start`]; the game library hosted by `csrs-gamedll` on its C-layout store, S4 task 6c).

use csrs_delta::{Encoder, NoEncoder, Tables};
use csrs_engine::net::{MemoryTransport, NetServer, Transport};
use csrs_engine::time::{Clock, HostTimer};
use csrs_engine::{Cx, Engine, Resources, Settings};
use csrs_game::{EntityStore, Game, NativeStore};

use crate::files::DirResources;
use crate::record::{Digest, Event, Meter, Recorder, Recording};
use crate::ws::WsTransport;

#[derive(Clone, Debug)]
pub struct Config {
    pub map: String,
    pub max_clients: u8,
    /// The engine generator's seed (a real server seeds from the clock; a fixed seed makes runs repeatable).
    pub seed: i32,
    /// `sys_ticrate`.
    pub ticrate: f32,
    /// The edict limit, overriding the game folder's `gameinfo.txt`/`liblist.gam` ([`DirResources::game_info`]).
    /// The deployed C server ships its own `gameinfo.txt` with 2048.
    pub max_edicts: Option<usize>,
    /// Cvars set after the game's `init` and before the map loads (as `+name value` on the C server's command line).
    pub cvars: Vec<(String, String)>,
    /// Lend navigation meshes that are not pinned (`csrs-server --allow-unpinned-nav`, S4-R R6).
    pub allow_unpinned_nav: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { map: "de_dust2".into(), max_clients: 4, seed: 1234, ticrate: 100.0, max_edicts: None, cvars: Vec::new(), allow_unpinned_nav: false }
    }
}

pub struct Server<G, S: EntityStore = NativeStore> {
    pub engine: Engine<S>,
    pub game: G,
    pub net: NetServer,
    pub timer: HostTimer,
    /// The session recording, when one is kept (`csrs-server --record`, [`crate::record`]).
    pub recorder: Option<Recorder>,
    /// Packets and bytes through the transport since start.
    pub meter: Meter,
    /// How long each frame since the last [`Server::take_frame_costs`] took to run, in seconds (the server's own work:
    /// `NetServer::frame`, not the wait between frames).
    pub frame_costs: Vec<f64>,
    /// The recording's first write error (the session goes on; the recording stops being complete).
    pub record_error: Option<std::io::Error>,
    /// The move log's file (`csrs-server --movelog`): the engine's lines, written after each frame, live or replayed.
    pub movelog: Option<std::io::BufWriter<std::fs::File>>,
}

/// What a replay found ([`Server::replay`]).
#[derive(Debug, Default)]
pub struct ReplayOutcome {
    pub frames: u64,
    pub datagrams_in: u64,
    pub datagrams_out: u64,
    pub marks: Vec<(f64, String)>,
    /// The first step whose output differed: the frame count before it, the recorded and the replayed digest.
    pub first_difference: Option<(u64, Digest, Digest)>,
    /// Steps whose output differed.
    pub differing_steps: u64,
}

impl<G> Server<G>
where
    G: for<'a> Game<Cx<'a, NativeStore>>,
{
    /// Loads `delta.lst` and the map from `files`, with `encoder` as the game's delta encoders, and activates the
    /// map. `now` is the host clock's first reading.
    pub fn load(files: DirResources, cfg: &Config, game: G, encoder: Box<dyn Encoder>, now: f64) -> Result<Self, String> {
        let max_edicts = cfg.max_edicts.unwrap_or(files.game_info().max_edicts);
        let settings = Settings { max_clients: cfg.max_clients, max_edicts, ..Settings::default() };
        let engine = Engine::new(NativeStore::new(settings.max_edicts), settings, cfg.seed);
        Server::start(engine, files, cfg, game, encoder, now)
    }
}

impl<G, S> Server<G, S>
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    /// The edict limit `cfg` and the game folder give, for a caller that builds the engine itself.
    pub fn max_edicts(files: &DirResources, cfg: &Config) -> usize {
        cfg.max_edicts.unwrap_or(files.game_info().max_edicts)
    }

    /// Starts a server on an engine the caller made (with its store, settings and seed, and any legacy hooks):
    /// loads `delta.lst` and the map from `files`, with `encoder` as the game's delta encoders, runs the game's
    /// `init`, and activates the map. `now` is the host clock's first reading.
    pub fn start(mut engine: Engine<S>, files: DirResources, cfg: &Config, mut game: G, encoder: Box<dyn Encoder>, now: f64) -> Result<Self, String> {
        let delta = files.load("delta.lst").ok_or("delta.lst missing")?;
        let tables = Tables::from_delta_lst(&delta).map_err(|e| format!("delta.lst: {e:?}"))?;
        let bsp = files.load(&format!("maps/{}.bsp", cfg.map)).ok_or_else(|| format!("maps/{}.bsp missing", cfg.map))?;
        engine.set_resources(Box::new(files));
        engine.set_delta(tables.clone(), encoder);
        engine.init(&mut game);
        for (k, v) in &cfg.cvars {
            engine.set_cvar(k, v);
        }
        // `host.c:1450-1453`: the server configuration after the command line (so the command line could rename it),
        // read from the game folder (`--game-dir`, where the CSJS image keeps the reference `server.cfg`). C's `map`
        // only sets the next state (`host_state.c:69-87`), so the map spawns after this file has run.
        let server_cfg = engine.cvars().string("servercfgfile");
        engine.console_command(&mut game, &format!("exec {server_cfg}"));
        engine.load_map(&mut game, &cfg.map, &bsp).map_err(|e| format!("map {}: {e:?}", cfg.map))?;
        let net = NetServer::new(tables, cfg.max_clients);
        Ok(Server { engine, game, net, timer: HostTimer::new(now, cfg.ticrate), recorder: None, meter: Meter::default(), frame_costs: Vec::new(), record_error: None, movelog: None })
    }

    /// One pass of the host loop at wall-clock `now`: the listener polled, closed peers dropped, and a server frame
    /// if one is due. Returns whether a frame ran.
    pub fn step(&mut self, t: &mut WsTransport, now: f64) -> bool {
        t.poll(now);
        for p in t.take_closed() {
            if let Some(r) = self.recorder.as_mut() {
                if let Err(e) = r.closed(p) {
                    self.record_error.get_or_insert(e);
                }
            }
            let mut rt = Recording { inner: &mut *t, rec: self.recorder.as_mut(), meter: &mut self.meter, error: &mut self.record_error };
            self.net.peer_closed(&mut self.engine, &mut self.game, &mut rt, p);
        }
        let ran = match self.timer.poll(now) {
            Some(f) => {
                if let Some(r) = self.recorder.as_mut() {
                    if let Err(e) = r.frame(f) {
                        self.record_error.get_or_insert(e);
                    }
                }
                // Experimental (R8): what the last frame queued leaves now, before this frame reads.
                t.release_deferred();
                let began = std::time::Instant::now();
                let mut rt = Recording { inner: &mut *t, rec: self.recorder.as_mut(), meter: &mut self.meter, error: &mut self.record_error };
                self.net.frame(&mut self.engine, &mut self.game, &mut rt, f);
                self.frame_costs.push(began.elapsed().as_secs_f64());
                self.write_move_log();
                t.poll(now);
                true
            }
            None => false,
        };
        if let Some(r) = self.recorder.as_mut() {
            if let Err(e) = r.end_step() {
                self.record_error.get_or_insert(e);
            }
        }
        ran
    }

    /// A console line for the engine, between frames (`Host_GetCommands`; S4 task 9): run at once, and kept in the
    /// recording so a replay runs it at the same point.
    pub fn console_command(&mut self, line: &str) {
        if let Some(r) = self.recorder.as_mut() {
            if let Err(e) = r.command(line) {
                self.record_error.get_or_insert(e);
            }
        }
        self.engine.console_command(&mut self.game, line);
    }

    /// The frame costs since the last call.
    pub fn take_frame_costs(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.frame_costs)
    }

    /// Replays a recording ([`crate::record`]) on this server, which must have been started as the recorded one was
    /// (game, map, settings, seed, cvars): each `Closed` and `Frame` is run with the recorded inputs through a memory
    /// transport, and what the server sends at each step is compared with the recorded digest.
    pub fn replay(&mut self, events: &[Event]) -> ReplayOutcome {
        let mut out = ReplayOutcome::default();
        let mut mem = MemoryTransport::default();
        let mut k = 0;
        while k < events.len() {
            match &events[k] {
                Event::Closed(p) => self.net.peer_closed(&mut self.engine, &mut self.game, &mut mem, *p),
                Event::Frame(f) => {
                    while let Some(Event::Recv(p, d)) = events.get(k + 1) {
                        mem.inbox.push_back((*p, d.clone()));
                        out.datagrams_in += 1;
                        k += 1;
                    }
                    self.net.frame(&mut self.engine, &mut self.game, &mut mem, *f);
                    out.frames += 1;
                    self.write_move_log();
                }
                // The step's end: what this server sent during it, against the recorded digest.
                Event::Sent { count, digest } => {
                    let mut d = Digest::default();
                    for (to, data) in mem.outbox.drain(..) {
                        d.add(to, &data);
                    }
                    out.datagrams_out += u64::from(d.count);
                    if (*count, *digest) != (d.count, d.hash) {
                        out.differing_steps += 1;
                        if out.first_difference.is_none() {
                            out.first_difference = Some((out.frames, Digest { count: *count, hash: *digest }, d));
                        }
                    }
                }
                Event::Mark { time, note } => out.marks.push((*time, note.clone())),
                Event::Command(line) => self.engine.console_command(&mut self.game, line),
                // A datagram outside a frame: a recording cut inside one.
                Event::Recv(..) => {}
            }
            k += 1;
        }
        out
    }

    /// Turns the move log on, written to `w` after each frame (PT phase 2 diagnostics; `Engine::set_move_log`).
    pub fn set_move_log(&mut self, w: std::io::BufWriter<std::fs::File>) {
        self.engine.set_move_log(true);
        self.movelog = Some(w);
    }

    /// The engine's move-log lines of the frame, to the file. A failed write turns the log off (the session goes on).
    fn write_move_log(&mut self) {
        use std::io::Write;
        let Some(w) = self.movelog.as_mut() else { return };
        let lines = self.engine.take_move_log();
        if lines.iter().try_for_each(|l| writeln!(w, "{l}")).is_err() {
            self.engine.set_move_log(false);
            self.movelog = None;
        }
    }

    /// Runs until `stop` says so (checked once per frame), sleeping between frames.
    pub fn run(&mut self, t: &mut WsTransport, clock: &mut impl Clock, mut stop: impl FnMut(&mut Self) -> bool) {
        loop {
            let now = clock.now();
            if self.step(t, now) && stop(self) {
                return;
            }
            let wait = self.timer.until_next(clock.now()).min(0.002);
            if wait > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(wait));
            }
        }
    }
}

/// The game library's encoders when it has none of its own.
pub fn no_encoder() -> Box<dyn Encoder> {
    Box::new(NoEncoder)
}

/// Unused-transport guard for generic helpers.
pub fn _assert_transport<T: Transport>() {}
