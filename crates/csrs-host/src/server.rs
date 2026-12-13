// SPDX-License-Identifier: GPL-3.0-or-later
//! A server: the engine, a game, the network layer, a map from the game files, and the host loop. The game is a
//! native one on the native store ([`Server::load`]) or any game on any store the caller prepared the engine with
//! ([`Server::start`]; the game library hosted by `csrs-gamedll` on its C-layout store, S4 task 6c).

use csrs_delta::{Encoder, NoEncoder, Tables};
use csrs_engine::net::{NetServer, Transport};
use csrs_engine::time::{Clock, HostTimer};
use csrs_engine::{Cx, Engine, Resources, Settings};
use csrs_game::{EntityStore, Game, NativeStore};

use crate::files::DirResources;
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
}

impl Default for Config {
    fn default() -> Self {
        Config { map: "de_dust2".into(), max_clients: 4, seed: 1234, ticrate: 100.0, max_edicts: None, cvars: Vec::new() }
    }
}

pub struct Server<G, S: EntityStore = NativeStore> {
    pub engine: Engine<S>,
    pub game: G,
    pub net: NetServer,
    pub timer: HostTimer,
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
        engine.load_map(&mut game, &cfg.map, &bsp).map_err(|e| format!("map {}: {e:?}", cfg.map))?;
        let net = NetServer::new(tables, cfg.max_clients);
        Ok(Server { engine, game, net, timer: HostTimer::new(now, cfg.ticrate) })
    }

    /// One pass of the host loop at wall-clock `now`: the listener polled, closed peers dropped, and a server frame
    /// if one is due. Returns whether a frame ran.
    pub fn step(&mut self, t: &mut WsTransport, now: f64) -> bool {
        t.poll(now);
        for p in t.take_closed() {
            self.net.peer_closed(&mut self.engine, &mut self.game, t, p);
        }
        match self.timer.poll(now) {
            Some(f) => {
                self.net.frame(&mut self.engine, &mut self.game, t, f);
                t.poll(now);
                true
            }
            None => false,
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
