// SPDX-License-Identifier: GPL-3.0-or-later
//! Reference comparison (S4 task 5c): the Rust engine's sign-on against the C engine's, message by message.
//!
//!   signon_compare <capture.cap> --root <game-data root> [--session N] [--rust-capture <capture.cap>]
//!
//! With `--rust-capture` (S4 task 6c) the Rust side is not the mimic game but a capture of the Rust engine hosting
//! the real game library (`csrs-server --game library`, `e2e/s4/library-probe.sh`), and the C side a capture of the
//! same client against the C engine with the same library (`SERVER=c`). Both sides then carry the library's own
//! entities, so the baselines are compared too, entity by entity and field by field.
//!
//! The C side is an S3 capture (the unmodified engine with ReGameDLL serving the browser client, `private/s3/`).
//! The capture's first sign-on is decoded with S3's client-side reader. The Rust side is the Rust engine on the
//! same map with a **mimic game** that repeats only what the game library did during load: register the same user
//! messages, set the same light styles, precache the same models, sounds, events and game-chosen generic files in
//! the same order (with the same optional flags), and set the movement cvars the capture's movevars show. Everything
//! else the engine does itself: the server data, the delta descriptions, the movevars encoding, the resource list
//! (sizes from the game files, the `.res` file and the map's WADs, the fatal flags), the voice codec, the view and
//! sign-on numbers. A headless probe joins the Rust engine over memory and its messages are compared.
//!
//! Per message: equal as decoded (exact), equal after naming what may differ (the server number in the banner, the
//! spawn count, the player slot), or not compared (baselines are the game's entities; other players' userinfo).
//! Prints counts and message names only (no file names, no URLs).

use std::collections::BTreeMap;

use csrs_capture::format::{read_all, Dir, Kind};
use csrs_delta::layout::{State, StructId};
use csrs_delta::{NoEncoder, Tables};
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::{Clock, HostTimer, ManualClock};
use csrs_engine::{Cx, Engine, Resources, Settings};
use csrs_game::{ClientId, Context, EntityId, ForceType, Game, MsgSize, NativeStore, PlayerMoveState, Record, Spawned};
use csrs_host::files::DirResources;
use csrs_msg::client::ClientState;
use csrs_msg::svc::{ResourceList, Svc};
use csrs_netchan::chan::{Config, Netchan, Sock};
use csrs_netchan::cookie::{self, ClientEcho, Negotiated};
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::Scripted;
use csrs_probe::Probe;

/// What the C side's game library did, read from the capture.
/// A box: mins, maxs.
type Bounds = ([f32; 3], [f32; 3]);

#[derive(Clone, Debug, Default)]
struct GameLoad {
    /// Server info keys the game (or a plugin) registered as `FCVAR_USERINFO` cvars, with values: in memory only.
    serverinfo: Vec<(String, String)>,
    /// The game's `GetHullBounds` answers, from the capture's server data.
    hulls: Vec<Bounds>,
    /// The game's `ForceUnmodified` calls: the checked resources, with a box when the resource carried one.
    forced: Vec<(String, Option<Bounds>)>,
    /// Whether the game called `SetView` on the joining player during `ClientPutInServer`.
    set_view: bool,
    user: Vec<(String, MsgSize)>,
    styles: Vec<(u8, String)>,
    models: Vec<(String, bool)>,
    sounds: Vec<String>,
    events: Vec<String>,
    generic: Vec<String>,
}

struct Mimic(GameLoad);

/// `FCVAR_USERINFO` (`cvardef.h`): on a dedicated server such a cvar's value goes into the server info.
const FCVAR_SERVER_INFO: i32 = 1 << 1;

impl<'a> Game<Cx<'a, NativeStore>> for Mimic {
    fn init(&mut self, cx: &mut Cx<'a, NativeStore>) {
        for (n, s) in &self.0.user {
            let _ = cx.register_message(n, *s);
        }
        for (k, v) in &self.0.serverinfo {
            cx.cvar_register(k, v, FCVAR_SERVER_INFO);
        }
    }
    fn hull_bounds(&self, hull: usize) -> Option<Bounds> {
        self.0.hulls.get(hull).copied()
    }
    fn client_put_in_server(&mut self, cx: &mut Cx<'a, NativeStore>, c: ClientId) {
        if self.0.set_view {
            cx.set_view(c, None);
        }
    }
    fn create(&mut self, _cx: &mut Cx<'a, NativeStore>, _e: EntityId, classname: &str) -> bool {
        classname == "worldspawn"
    }
    fn key_value(&mut self, cx: &mut Cx<'a, NativeStore>, e: EntityId, key: &str, value: &str) -> bool {
        // `EntvarsKeyvalue`: the world's `message` is the map title.
        if key == "message" {
            let s = cx.alloc_string(value);
            if let Some(r) = cx.ent_mut(e) {
                r.set_message(s);
            }
            return true;
        }
        false
    }
    fn spawn(&mut self, cx: &mut Cx<'a, NativeStore>, _e: EntityId) -> Spawned {
        for (n, fatal) in &self.0.models {
            let _ = cx.precache_model(&if *fatal { n.clone() } else { format!("!{n}") });
        }
        for s in &self.0.sounds {
            let _ = cx.precache_sound(s);
        }
        for ev in &self.0.events {
            let _ = cx.precache_event(ev);
        }
        for g in &self.0.generic {
            let _ = cx.precache_generic(g);
        }
        for (k, p) in &self.0.styles {
            cx.light_style(*k, p);
        }
        for (f, bounds) in &self.0.forced {
            match bounds {
                Some((mins, maxs)) => cx.force_unmodified(ForceType::ModelSpecifyBounds, Some(*mins), Some(*maxs), f),
                None => cx.force_unmodified(ForceType::ExactFile, None, None, f),
            }
        }
        Spawned::Keep
    }
    fn client_connect(&mut self, _cx: &mut Cx<'a, NativeStore>, _c: ClientId, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn player_move(&mut self, _cx: &mut Cx<'a, NativeStore>, _c: ClientId, _mv: &mut PlayerMoveState) {}
}

/// The capture's first sign-on: every server message until the first frame, in order, and the movevars image.
fn capture_signon(path: &str, tables: &Tables, session: usize) -> (Vec<Svc>, Vec<u8>) {
    let bytes = std::fs::read(path).expect("read capture");
    // A capture whose writer died ends in zeros: its readable prefix is enough for the first sign-on.
    let records = match read_all(&bytes) {
        Ok(r) => r,
        Err(_) => csrs_capture::format::read_prefix(&bytes).expect("capture").0,
    };
    let mut pending: BTreeMap<u32, Negotiated> = BTreeMap::new();
    let mut sessions: Vec<(u32, Netchan, ClientState, Vec<Svc>, bool)> = Vec::new();
    let _ = tables;
    for r in &records {
        if r.kind != Kind::Binary || r.dir != Dir::ToClient && r.dir != Dir::ToServer {
            continue;
        }
        let d = &r.data;
        if packet::classify(d) == Class::OutOfBand {
            let text = String::from_utf8_lossy(&d[4..]).into_owned();
            if r.dir == Dir::ToServer && text.starts_with("connect ") {
                if let Ok(n) = cookie::server_negotiate(text.split('"').nth(1).unwrap_or("")) {
                    pending.insert(r.conn, n);
                }
            } else if r.dir == Dir::ToClient && text.starts_with("client_connect ") {
                let Some(n) = pending.remove(&r.conn) else { continue };
                if let ClientEcho::Accept { use_cookie, cookie: k } = cookie::client_check_reply(n.cookie.unwrap_or(0), &text["client_connect ".len()..]) {
                    let cfg = Config { sock: Sock::Client, qport: n.qport as u16, use_lzss: true, use_cookie, local: false, sequence_window: csrs_netchan::chan::DEFAULT_SEQUENCE_WINDOW };
                    let mut ch = Netchan::setup(cfg, &mut Scripted::new(&[]));
                    ch.set_cookie(k);
                    sessions.push((r.conn, ch, ClientState::new(), Vec::new(), false));
                }
            }
            continue;
        }
        if r.dir != Dir::ToClient {
            continue;
        }
        let Some(s) = sessions.iter_mut().rev().find(|s| s.0 == r.conn) else { continue };
        if s.4 {
            continue;
        }
        let Ok(a) = s.1.process(d) else { continue };
        let seq = s.1.incoming_sequence;
        let mut bufs = Vec::new();
        if let Some(m) = a.message {
            bufs.push((m.data, m.start_bit, m.end_bit));
        }
        while let Some(Ok(asm)) = s.1.copy_normal_fragments() {
            let n = asm.data.len() * 8;
            bufs.push((asm.data, 0, n));
        }
        for (data, st, end) in bufs {
            s.2.begin(seq);
            let mut rd = csrs_bitio::BitReader::with_bits(&data, end);
            rd.seek(st).unwrap();
            let (msgs, _, _) = s.2.read_all(&mut rd);
            for m in msgs {
                if matches!(m.msg, Svc::Time(_)) {
                    s.4 = true;
                    break;
                }
                s.3.push(m.msg);
            }
        }
    }
    let s = sessions.into_iter().nth(session).expect("no such session in the capture");
    let mv = s.2.movevars.clone();
    (s.3, mv)
}

fn game_load(c: &[Svc], engine_generic: &[String], inline: usize) -> GameLoad {
    let mut g = GameLoad::default();
    // The engine itself puts no key in the server info, so every key in the C sign-on's came from the game side.
    if let Some(t) = c.iter().find_map(|m| if let Svc::StuffText(t) = m { Some(String::from_utf8_lossy(&t.bytes).into_owned()) } else { None }) {
        if let Some(body) = t.strip_prefix("fullserverinfo \"").and_then(|b| b.split('"').next()) {
            let parts: Vec<&str> = body.split('\\').skip(1).collect();
            g.serverinfo = parts.chunks(2).filter(|p| p.len() == 2).map(|p| (p[0].to_owned(), p[1].to_owned())).collect();
        }
    }
    if let Some(d) = c.iter().find_map(|m| if let Svc::ServerData(d) = m { Some(d.clone()) } else { None }) {
        // Interleaved: for each hull, x/y/z each as (min, max) signed chars (`sv_client.c:1505-1511`).
        g.hulls = (0..4)
            .map(|h| {
                let b = |i: usize| f32::from(d.hulls[h * 6 + i] as i8);
                ([b(0), b(2), b(4)], [b(1), b(3), b(5)])
            })
            .collect();
    }
    // The engine sends one `svc_setview` (with the spawn data); a second, earlier one is the game's `SetView`.
    g.set_view = c.iter().filter(|m| matches!(m, Svc::SetView(_))).count() > 1;
    for m in c {
        match m {
            Svc::RegisterUserMessage { id: _, size, name } => {
                // A variable size is -1, written as a word (`SV_SendUserReg`).
                let size = if *size == 0xFFFF { MsgSize::Variable } else { MsgSize::Fixed(*size) };
                g.user.push((String::from_utf8_lossy(&name.bytes).into_owned(), size));
            }
            Svc::LightStyle { style, pattern, .. } => g.styles.push((*style, String::from_utf8_lossy(&pattern.bytes).into_owned())),
            Svc::ResourceList(l @ ResourceList { resources, .. }) => {
                for i in l.checked() {
                    let r = &resources[i as usize];
                    let f = |b: &[u8; 32], o: usize| -> [f32; 3] { std::array::from_fn(|k| f32::from_le_bytes(b[o + 4 * k..o + 4 * k + 4].try_into().unwrap())) };
                    g.forced.push((String::from_utf8_lossy(&r.name.bytes).into_owned(), r.reserved.filter(|b| b[0] == 2).map(|b| (f(&b, 1), f(&b, 13)))));
                }
                let mut list: Vec<_> = resources.iter().collect();
                list.sort_by_key(|r| (r.kind, r.index));
                for r in list {
                    let name = String::from_utf8_lossy(&r.name.bytes).into_owned();
                    match r.kind {
                        // The world and its inline models come from the map; the rest are the game's.
                        2 if (r.index as usize) > 1 + inline => g.models.push((name, r.flags & 1 != 0)),
                        0 if name == "!" => g.sounds.push("!sentence".into()),
                        0 => g.sounds.push(name),
                        5 => g.events.push(name),
                        4 if !engine_generic.iter().any(|x| x.eq_ignore_ascii_case(&name)) => g.generic.push(name),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    g
}

/// A message with the fields that may differ between two servers named and cleared. `baselines`: compare
/// `svc_spawnbaseline` too (both sides host the same game library).
fn normal(m: &Svc, baselines: bool) -> Option<Svc> {
    Some(match m {
        Svc::Print(t) => {
            let s: String = String::from_utf8_lossy(&t.bytes).chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
            let mut s2 = String::new();
            for c in s.chars() {
                if !(c == '#' && s2.ends_with('#')) {
                    s2.push(c);
                }
            }
            Svc::Print(csrs_msg::Text::new(s2.as_bytes()))
        }
        Svc::ServerData(d) => {
            let mut d = d.clone();
            d.spawncount = 0;
            d.playernum = 0;
            Svc::ServerData(d)
        }
        Svc::SetView(_) => Svc::SetView(0),
        // The clock is the server's uptime: compared separately (both must have advanced).
        Svc::LightStyle { style, pattern, .. } => Svc::LightStyle { style: *style, pattern: pattern.clone(), time: 0.0 },
        Svc::ResourceRequest { start, .. } => Svc::ResourceRequest { spawncount: 0, start: *start },
        Svc::SpawnBaseline(_) if baselines => m.clone(),
        Svc::UpdateUserInfo { .. } | Svc::SpawnBaseline(_) => return None,
        other => other.clone(),
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cap = args.first().expect("capture path").clone();
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let root = opt("--root").expect("--root <game-data root>");
    let session: usize = opt("--session").map_or(0, |s| s.parse().unwrap());
    let files = DirResources::open(std::path::Path::new(&root)).unwrap_or_else(|e| panic!("{e}"));
    let tables = Tables::from_delta_lst(&files.load("delta.lst").unwrap()).unwrap();
    let (c_msgs, c_movevars) = capture_signon(&cap, &tables, session);
    let sd = c_msgs.iter().find_map(|m| if let Svc::ServerData(d) = m { Some(d.clone()) } else { None }).expect("serverdata in capture");
    let map = String::from_utf8_lossy(&sd.map.bytes).into_owned();
    let bsp = files.load(&format!("maps/{map}.bsp")).expect("map");
    let url = c_msgs.iter().find_map(|m| if let Svc::ResourceLocation(t) = m { Some(String::from_utf8_lossy(&t.bytes).into_owned()) } else { None });

    // The engine's own generic files for this map (no game precaches), to tell the game's apart.
    let build = |load: GameLoad| -> Engine<NativeStore> {
        // The deployed server's own `gameinfo.txt` sets the edict limit, which the game-data root does not carry.
        let settings = Settings { max_clients: sd.maxclients, max_edicts: usize::from(sd.max_edicts), ..Settings::default() };
        let mut e = Engine::new(NativeStore::new(settings.max_edicts), settings, 99);
        // `GetHullBounds` is asked at engine start (`Host_InitCommon`); here the game is built first.
        e.set_resources(Box::new(files.clone()));
        e.set_delta(tables.clone(), Box::new(NoEncoder));
        let mv = State::from_bytes(StructId::MoveVars, &c_movevars);
        for (cvar, member) in [
            ("sv_gravity", "gravity"), ("sv_stopspeed", "stopspeed"), ("sv_maxspeed", "maxspeed"), ("sv_spectatormaxspeed", "spectatormaxspeed"),
            ("sv_accelerate", "accelerate"), ("sv_airaccelerate", "airaccelerate"), ("sv_wateraccelerate", "wateraccelerate"), ("sv_friction", "friction"),
            ("edgefriction", "edgefriction"), ("sv_waterfriction", "waterfriction"), ("sv_bounce", "bounce"), ("sv_stepsize", "stepsize"),
            ("sv_maxvelocity", "maxvelocity"), ("sv_zmax", "zmax"), ("sv_wateramp", "waveHeight"), ("sv_rollangle", "rollangle"), ("sv_rollspeed", "rollspeed"),
            ("sv_skycolor_r", "skycolor[0]"), ("sv_skycolor_g", "skycolor[1]"), ("sv_skycolor_b", "skycolor[2]"),
            ("sv_skyvec_x", "skyvec[0]"), ("sv_skyvec_y", "skyvec[1]"), ("sv_skyvec_z", "skyvec[2]"), ("sv_wateralpha", "wateralpha"),
        ] {
            e.set_cvar(cvar, &format!("{}", mv.f32(member)));
        }
        e.set_cvar("mp_footsteps", &format!("{}", mv.i32("footsteps")));
        let sky = String::from_utf8_lossy(mv.str("skyName")).trim_end_matches('\0').to_owned();
        e.set_cvar("sv_skyname", &sky);
        if let Some(u) = &url {
            e.set_cvar("sv_downloadurl", u);
        }
        let mut g = Mimic(load);
        e.init(&mut g);
        e.load_map(&mut g, &map, &bsp).expect("load map");
        e
    };
    let probe_engine = build(GameLoad::default());
    let engine_generic: Vec<String> = probe_engine.generic_files().to_vec();
    let inline = probe_engine.models().iter().filter(|m| m.starts_with('*')).count();
    let load = game_load(&c_msgs, &engine_generic, inline);
    println!(
        "C sign-on: {} messages; the game library registered {} user messages, {} light styles, {} server info keys, precached {} models, {} sounds, {} events, {} generic files; SetView at join: {}",
        c_msgs.len(), load.user.len(), load.styles.len(), load.serverinfo.len(), load.models.len(), load.sounds.len(), load.events.len(), load.generic.len(), load.set_view
    );

    let rust_cap = opt("--rust-capture");
    let pair = rust_cap.is_some();
    let r_msgs: Vec<Svc> = match &rust_cap {
        Some(path) => capture_signon(path, &tables, 0).0,
        None => mimic_join(build(load.clone()), Mimic(load), &tables, &files, &sd),
    };
    compare(&c_msgs, &r_msgs, pair, &tables);
}

/// The Rust side with the mimic game, joined by the probe over memory: its sign-on messages.
fn mimic_join(mut e: Engine<NativeStore>, mut g: Mimic, tables: &Tables, files: &DirResources, sd: &csrs_msg::svc::ServerData) -> Vec<Svc> {
    let mut net = NetServer::new(tables.clone(), sd.maxclients);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 1, addr: [10, 0, 0, 1], port: 27005 };
    let mut clock = ManualClock(10.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut p = Probe::new("\\name\\probe\\rate\\25000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1", tables.clone(), 5);
    let pf = files.clone();
    p.set_files(Box::new(move |path| pf.load(path)));
    for d in p.start() {
        tr.inbox.push_back((peer, d));
    }
    for _ in 0..600 {
        if let Some(d) = p.tick() {
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.01);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut g, &mut tr, f);
        }
        for (_, d) in std::mem::take(&mut tr.outbox) {
            for r in p.receive(&d) {
                tr.inbox.push_back((peer, r));
            }
        }
        if p.active() {
            break;
        }
    }
    assert!(p.active(), "the probe did not join the Rust engine: {:?}", e.take_messages());
    println!("probe commands: {:?}", p.sent_commands);
    p.log.iter().take_while(|r| !matches!(r.msg, Svc::Time(_))).map(|r| r.msg.clone()).collect()
}

/// Compares the two sign-ons, in order, per message kind.
fn compare(c_msgs: &[Svc], r_msgs: &[Svc], pair: bool, tables: &Tables) {
    let cn: Vec<(String, Option<Svc>)> = c_msgs.iter().map(|m| (csrs_probe::name(m), normal(m, pair))).collect();
    let rn: Vec<(String, Option<Svc>)> = r_msgs.iter().map(|m| (csrs_probe::name(m), normal(m, pair))).collect();
    // The game's own messages (user messages it sends at join) are not the engine's; other players' userinfo neither.
    let keep = |n: &&str| *n != "UpdateUserInfo" && *n != "User";
    let order_c = runs(cn.iter().map(|x| x.0.as_str()).filter(keep));
    let order_r = runs(rn.iter().map(|x| x.0.as_str()).filter(keep));
    let clock = |m: &[Svc]| m.iter().filter_map(|m| if let Svc::LightStyle { time, .. } = m { Some(*time) } else { None }).fold(f32::MAX, f32::min);
    println!("light-style clocks advanced: C {} Rust {}", clock(c_msgs) > 0.0, clock(r_msgs) > 0.0);
    let mut rows: BTreeMap<String, [usize; 4]> = BTreeMap::new(); // C count, Rust count, equal, not compared
    for (n, _) in &cn {
        rows.entry(n.clone()).or_default()[0] += 1;
    }
    for (n, _) in &rn {
        rows.entry(n.clone()).or_default()[1] += 1;
    }
    let mut diffs = Vec::new();
    for name in rows.keys().cloned().collect::<Vec<_>>() {
        let a: Vec<&Option<Svc>> = cn.iter().filter(|x| x.0 == name).map(|x| &x.1).collect();
        let b: Vec<&Option<Svc>> = rn.iter().filter(|x| x.0 == name).map(|x| &x.1).collect();
        for (k, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            match (x, y) {
                (None, None) => rows.get_mut(&name).unwrap()[3] += 1,
                (Some(x), Some(y)) if x == y => rows.get_mut(&name).unwrap()[2] += 1,
                (Some(x), Some(y)) => diffs.push(describe(&name, k, x, y, tables)),
                _ => diffs.push(format!("{name} #{k}: compared on one side only")),
            }
        }
    }
    println!("{:<20} {:>6} {:>6} {:>6} {:>12}", "message", "C", "Rust", "equal", "not compared");
    for (n, [c, r, eq, nc]) in &rows {
        println!("{n:<20} {c:>6} {r:>6} {eq:>6} {nc:>12}");
    }
    println!("engine message order equal (game user messages and other players' userinfo aside): {}", order_c == order_r);
    if order_c != order_r {
        println!("  C:    {order_c:?}");
        println!("  Rust: {order_r:?}");
    }
    println!("differences: {}", diffs.len());
    for d in &diffs {
        println!("  {d}");
    }
}

/// Consecutive equal names folded into `name xN`.
fn runs<'a>(it: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for n in it {
        match out.last_mut() {
            Some((m, k)) if m == n => *k += 1,
            _ => out.push((n.to_owned(), 1)),
        }
    }
    out.into_iter().map(|(n, k)| if k > 1 { format!("{n} x{k}") } else { n }).collect()
}

/// A difference in words, without file names or URLs.
fn describe(name: &str, k: usize, c: &Svc, r: &Svc, tables: &Tables) -> String {
    match (c, r) {
        (Svc::SpawnBaseline(a), Svc::SpawnBaseline(b)) => {
            // Per entity number: equal, or the fields that differ by name (sent on one side only, or other values).
            let fields = |u: &csrs_delta::codec::EntityUpdate| -> BTreeMap<String, csrs_delta::field::Raw> {
                match u {
                    csrs_delta::codec::EntityUpdate::Delta { table: Some(id), sent, .. } => {
                        sent.iter().map(|x| (tables[*id].fields[x.index].name.to_string(), x.raw.clone())).collect()
                    }
                    _ => BTreeMap::new(),
                }
            };
            let (mut equal, mut differ, mut one_side) = (0, Vec::new(), 0);
            for (n, u) in &a.entities {
                match b.entities.iter().find(|x| x.0 == *n) {
                    None => one_side += 1,
                    Some((_, v)) if v == u => equal += 1,
                    Some((_, v)) => {
                        let (fa, fb) = (fields(u), fields(v));
                        let mut names: Vec<String> = fa.keys().chain(fb.keys()).filter(|f| fa.get(*f) != fb.get(*f)).cloned().collect();
                        names.dedup();
                        differ.push(format!("{n}: {names:?}"));
                    }
                }
            }
            one_side += b.entities.iter().filter(|x| !a.entities.iter().any(|y| y.0 == x.0)).count();
            format!(
                "SpawnBaseline: {} C, {} Rust entities; equal {equal}; on one side only {one_side}; instanced equal {}; differing (entity: fields) {differ:?}",
                a.entities.len(),
                b.entities.len(),
                a.instanced == b.instanced
            )
        }
        (Svc::ResourceList(a), Svc::ResourceList(b)) => {
            let key = |x: &csrs_msg::svc::Resource| (x.kind, x.index);
            let mut by_kind: BTreeMap<u32, [usize; 4]> = BTreeMap::new(); // C only, Rust only, size differs, flags differ
            let mut reserved_differs = 0;
            for x in &a.resources {
                match b.resources.iter().find(|y| key(y) == key(x) && y.name.bytes.eq_ignore_ascii_case(&x.name.bytes)) {
                    None => by_kind.entry(x.kind).or_default()[0] += 1,
                    Some(y) => {
                        reserved_differs += usize::from(y.reserved != x.reserved);
                        if y.download_size != x.download_size {
                            by_kind.entry(x.kind).or_default()[2] += 1;
                        }
                        if y.flags != x.flags {
                            by_kind.entry(x.kind).or_default()[3] += 1;
                        }
                    }
                }
            }
            for y in &b.resources {
                if !a.resources.iter().any(|x| key(y) == key(x) && y.name.bytes.eq_ignore_ascii_case(&x.name.bytes)) {
                    by_kind.entry(y.kind).or_default()[1] += 1;
                }
            }
            let shape = |l: &ResourceList| -> String {
                let reserved: BTreeMap<u8, usize> = l.resources.iter().filter_map(|r| r.reserved.map(|b| b[0])).fold(BTreeMap::new(), |mut m, t| {
                    *m.entry(t).or_default() += 1;
                    m
                });
                format!("consistency {:?} entries, reserved bytes by check type {:?}", l.consistency.as_ref().map(Vec::len), reserved)
            };
            println!("  ResourceList shape: C {}; Rust {}", shape(a), shape(b));
            format!(
                "ResourceList: C {} entries, Rust {}; per type [C only, Rust only, size differs, flags differ]: {:?}; reserved bytes differ: {reserved_differs}; consistency equal: {}; entry order equal: {}",
                a.resources.len(),
                b.resources.len(),
                by_kind,
                a.consistency == b.consistency,
                a.resources.iter().map(key).eq(b.resources.iter().map(key))
            )
        }
        (Svc::ServerData(a), Svc::ServerData(b)) => {
            let mut f = Vec::new();
            if a.protocol != b.protocol { f.push("protocol") }
            if a.map_crc != b.map_crc { f.push("map_crc") }
            if a.maxclients != b.maxclients { f.push("maxclients") }
            if a.max_edicts != b.max_edicts { f.push("max_edicts") }
            if a.max_models != b.max_models { f.push("max_models") }
            if a.map != b.map { f.push("map") }
            if a.title != b.title { f.push("title") }
            if a.background != b.background { f.push("background") }
            if a.gamefolder != b.gamefolder { f.push("gamefolder") }
            if a.features != b.features { f.push("features") }
            if a.hulls != b.hulls { f.push("hulls") }
            format!(
                "ServerData: fields differ: {f:?} (max_edicts C {} Rust {}; max_models C {} Rust {}; hulls C {:?} Rust {:?})",
                a.max_edicts, b.max_edicts, a.max_models, b.max_models, a.hulls, b.hulls
            )
        }
        (Svc::StuffText(a), Svc::StuffText(b)) => {
            // Server info keys only (values can name the host).
            let keys = |t: &[u8]| -> Vec<String> {
                let s = String::from_utf8_lossy(t);
                let body = s.split('"').nth(1).unwrap_or("").to_owned();
                body.split('\\').skip(1).step_by(2).map(str::to_owned).collect()
            };
            format!("StuffText #{k}: C {} bytes, keys {:?}; Rust {} bytes, keys {:?}", a.bytes.len(), keys(&a.bytes), b.bytes.len(), keys(&b.bytes))
        }
        _ => format!("{name} #{k}: C {:.120} | Rust {:.120}", format!("{c:?}"), format!("{r:?}")),
    }
}
