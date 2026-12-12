// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: the server's client-command processing against the C server, from a real session.
//!
//!   cmd_replay --delta-lst <delta.lst> --spy <pmove-v2.bin> <capture.cap>
//!
//! The capture (S3, `e2e/s3/capture.sh`) holds every WebSocket message between two unmodified browser clients and
//! the original server; the spy's movement stream from the same run holds every `PM_Move` the server ran, with the
//! command it ran. This replays each client's packets through the netchan and `clc` decoders (S3) and then through
//! **the engine's own decision code** (`csrs_engine::client::plan_move` and `split`, the port of
//! `SV_ParseClientMove`, `SV_EstablishTimeBase` and `SV_RunCmd`'s halving), and requires the commands it decides to
//! run to equal, **in order and byte for byte**, the commands the C server handed to its movement code for that
//! player. Every packet loss, backup replay, repeat of the previous packet's last command, long-command split and
//! unspawned or failed-checksum packet is therefore checked by its effect.
//!
//! Two things the capture cannot show, each handled by a fixed rule and counted:
//! - **a level change** inactivates the clients at a moment between the server's last ordinary packet to a client
//!   and its `reconnect`; a client packet recorded in that window may or may not have been read before. Such a
//!   packet is taken whole or not at all, whichever C's sequence shows;
//! - **the end of the spy stream**: commands after C's last recorded one are counted, not compared.
//!
//! Inputs not modelled: a pause (none in these runs), `FL_FROZEN` (the spy's record of the player's flags is
//! counted: a frozen player would show as differences), and the `SV_CheckCmdTimes` clock gate (a gated command
//! would show as a missing one). Exit 1 on any difference, or if nothing was compared. Counts only.
//! `CMD_REPLAY_DEBUG=1` prints the sign-on, level changes and a window around a difference;
//! `CMD_REPLAY_RECORDS=a-b` lists capture records (direction, time, size, out-of-band text).

use std::collections::BTreeMap;

use csrs_bitio::BitReader;
use csrs_capture::format::{read_prefix, Dir, Kind};
use csrs_delta::table::Tables;
use csrs_engine::client::{plan_move, split, usercmd_from_bytes, usercmd_to_bytes, ClientMove, MoveContext};
use csrs_game::UserCmd;
use csrs_msg::clc::{self, Clc};
use csrs_msg::client::ClientState;
use csrs_msg::server::ServerState;
use csrs_msg::svc::Svc;
use csrs_msg::Step;
use csrs_netchan::chan::{Config, Netchan, Sock};
use csrs_netchan::cookie::{self, ClientEcho, Negotiated};
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::Scripted;
use csrs_netchan::split::Reassembler;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Signon {
    Connected,
    Spawning,
    Spawned,
}

/// Where a command the replay decided to run came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    New,
    Backup,
    Repeat,
}

struct Run {
    cmd: [u8; 52],
    origin: Origin,
    split: bool,
    /// The capture record index of the packet that carried it.
    packet: usize,
    /// Carried by a packet in flight at a level change (see `in_flight`).
    in_flight: bool,
}

struct Session {
    rx: [Netchan; 2],
    sv: ServerState,
    cl: ClientState,
    state: Signon,
    lastcmd: UserCmd,
    runs: Vec<Run>,
    packet: usize,
    /// The record index of the last server-to-client packet before the current one.
    last_s2c: usize,
}

#[derive(Default)]
struct Conn {
    pending: Option<Negotiated>,
    session: Option<Session>,
    split: Reassembler,
}

#[derive(Default)]
struct Counts(BTreeMap<String, u64>);
impl Counts {
    fn add(&mut self, k: impl Into<String>, n: u64) {
        *self.0.entry(k.into()).or_default() += n;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let cap = args.last().expect("capture path");
    let tables = Tables::from_delta_lst(&std::fs::read(opt("--delta-lst").expect("--delta-lst")).expect("read delta.lst")).expect("delta.lst");
    let spy = std::fs::read(opt("--spy").expect("--spy <pmove-v2.bin>")).expect("read spy stream");
    let mut c = Counts::default();

    // The C server's commands, per player, in order, with the player's flags as the movement code saw them.
    let mut spy_cmds: BTreeMap<i32, Vec<(Vec<u8>, i32)>> = BTreeMap::new();
    for e in csrs_spy::stream::events(&spy) {
        if let csrs_spy::stream::Event::Call(call) = e {
            if call.entry == 1 {
                let h = &call.before.head;
                let flags = if h.len() >= 188 { i32::from_le_bytes([h[184], h[185], h[186], h[187]]) } else { 0 };
                spy_cmds.entry(call.player_index).or_default().push((call.before.cmd.clone(), flags));
            }
        }
    }

    // A capture whose writer died ends in zeros: read up to there (as S3's verifier does with --prefix).
    let (records, stop) = read_prefix(&std::fs::read(cap).expect("read capture")).expect("capture");
    if let Some(e) = stop {
        println!("note: capture read up to its end marker or damage: {e}");
    }
    let mut conns: BTreeMap<u32, Conn> = BTreeMap::new();
    if let Ok(range) = std::env::var("CMD_REPLAY_RECORDS") {
        let (a, b) = range.split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
        for (ri, r) in records.iter().enumerate().take(b + 1).skip(a) {
            let txt = if r.data.len() > 4 && r.data[..4] == [0xff; 4] { String::from_utf8_lossy(&r.data[4..r.data.len().min(40)]).into_owned() } else { String::new() };
            eprintln!("record {ri}: conn {} {:?} {:?} t {} us, {} bytes {txt:?}", r.conn, r.dir, r.kind, r.t_us, r.data.len());
        }
    }
    for (ri, r) in records.iter().enumerate() {
        if r.kind != Kind::Binary {
            continue;
        }
        let conn = conns.entry(r.conn).or_default();
        let di = usize::from(r.dir == Dir::ToClient);
        let mut d = r.data.clone();
        match packet::classify(&d) {
            Class::OutOfBand => {
                let text = String::from_utf8_lossy(&d[4..]).into_owned();
                if r.dir == Dir::ToServer && text.starts_with("connect ") {
                    conn.pending = cookie::server_negotiate(text.split('"').nth(1).unwrap_or("")).ok();
                } else if r.dir == Dir::ToClient && text.starts_with("client_connect ") {
                    let Some(n) = conn.pending.take() else { continue };
                    if let ClientEcho::Accept { use_cookie, cookie: k } = cookie::client_check_reply(n.cookie.unwrap_or(0), &text["client_connect ".len()..]) {
                        let cfg = |sock| Config { sock, qport: n.qport as u16, use_lzss: true, use_cookie, local: false, sequence_window: csrs_netchan::chan::DEFAULT_SEQUENCE_WINDOW };
                        let mut rx = [Netchan::setup(cfg(Sock::Server), &mut Scripted::new(&[1])), Netchan::setup(cfg(Sock::Client), &mut Scripted::new(&[]))];
                        for ch in &mut rx {
                            ch.set_cookie(k);
                        }
                        // A new connection on the same WebSocket keeps the commands decided so far.
                        let runs = conn.session.take().map(|s| s.runs).unwrap_or_default();
                        c.add("sessions", 1);
                        conn.session = Some(Session { rx, sv: ServerState::new(tables.clone()), cl: ClientState::new(), state: Signon::Connected, lastcmd: UserCmd::default(), runs, packet: 0, last_s2c: 0 });
                    }
                }
                continue;
            }
            Class::Split => match conn.split.push(&d, 1400) {
                Ok(Some(whole)) => d = whole,
                _ => continue,
            },
            Class::Compressed => continue,
            Class::Runt | Class::Netchan => {}
        }
        let Some(s) = conn.session.as_mut() else { continue };
        s.packet = ri;
        let a = match s.rx[di].process(&d) {
            Ok(a) => a,
            Err(e) => {
                if std::env::var_os("CMD_REPLAY_DEBUG").is_some() {
                    eprintln!("record {ri}: netchan refused: {e:?}");
                }
                continue;
            }
        };
        if std::env::var_os("CMD_REPLAY_DEBUG").is_some() && di == 1 && a.message.is_none() {
            eprintln!("record {ri}: s>c without a message");
        }
        if di == 0 {
            if let Some(msg) = &a.message {
                client_message(&msg.data, msg.start_bit, msg.end_bit, a.dropped, s, &mut c);
            }
            while let Some(asm) = s.rx[0].copy_normal_fragments() {
                let Ok(asm) = asm else {
                    c.add("c>s fragment buffers that do not assemble", 1);
                    continue;
                };
                let n = asm.data.len() * 8;
                c.add("c>s fragment buffers", 1);
                if std::env::var_os("CMD_REPLAY_DEBUG").is_some() {
                    eprintln!("fragment buffer {} bytes: {:?}", asm.data.len(), String::from_utf8_lossy(&asm.data[..asm.data.len().min(40)]));
                }
                client_message(&asm.data, 0, n, a.dropped, s, &mut c);
            }
        } else {
            if let Some(msg) = &a.message {
                server_message(&msg.data, msg.start_bit, msg.end_bit, s);
            }
            // The sign-on data (server info, resource list) comes as reassembled fragment buffers.
            while let Some(Ok(asm)) = s.rx[1].copy_normal_fragments() {
                let n = asm.data.len() * 8;
                server_message(&asm.data, 0, n, s);
            }
            s.last_s2c = ri;
        }
    }

    // Each connection's decided commands against the player whose sequence it is.
    let mut bad = 0u64;
    let mut used = Vec::new();
    for (id, conn) in &conns {
        let Some(s) = conn.session.as_ref() else { continue };
        if s.runs.is_empty() {
            continue;
        }
        let ours: Vec<&[u8]> = s.runs.iter().map(|r| &r.cmd[..]).collect();
        let pick = spy_cmds.iter().filter(|(p, _)| !used.contains(*p)).max_by_key(|(_, v)| common_prefix(&ours, v));
        let Some((&player, theirs)) = pick else {
            println!("connection {id}: no player left in the spy stream");
            bad += 1;
            continue;
        };
        used.push(player);
        let frozen = theirs.iter().filter(|(_, f)| f & (1 << 12) != 0).count();
        for r in &s.runs {
            c.add(format!("decided: {:?}{}", r.origin, if r.split { " (a piece of a split command)" } else { "" }), 1);
        }
        let m = align(&s.runs, theirs);
        c.add("compared: equal in order", m.equal as u64);
        c.add("in flight at a level change: packets C read", m.flight_read as u64);
        c.add("in flight at a level change: packets C did not read", m.flight_skipped as u64);
        c.add("after C's last recorded command (capture outlasts the spy stream)", m.tail as u64);
        println!(
            "connection {id} -> player {player}: decided {}, C ran {}; {} equal in order, {} after C's last command; FL_FROZEN in {frozen}",
            ours.len(),
            theirs.len(),
            m.equal,
            m.tail
        );
        if let Some((k, j)) = m.diverged {
            bad += 1;
            let show = |v: Option<&[u8]>| v.and_then(usercmd_from_bytes).map(|u| format!("msec {} fwd {} buttons {:#x} impulse {}", u.msec, u.forwardmove, u.buttons, u.impulse)).unwrap_or_else(|| "(none)".into());
            println!("  difference at ours {k} / C {j}: ours {} ({:?}), C {}", show(ours.get(k).copied()), s.runs.get(k).map(|r| r.origin), show(theirs.get(j).map(|(v, _)| &v[..])));
        }
    }
    println!("counts:");
    for (k, v) in &c.0 {
        println!("  {k}: {v}");
    }
    if used.is_empty() {
        println!("result: NOTHING COMPARED");
        std::process::exit(1);
    }
    if bad == 0 {
        println!("result: equal");
    } else {
        println!("result: DIFFERENT ({bad} connections)");
        std::process::exit(1);
    }
}

#[derive(Default)]
struct Aligned {
    equal: usize,
    flight_read: usize,
    flight_skipped: usize,
    tail: usize,
    diverged: Option<(usize, usize)>,
}

/// Walks both sequences in order. The only freedom: a packet in flight at a level change is either read whole or
/// not at all (decided by whether its commands come next in C's sequence); and commands after C's last one are
/// counted, not compared.
fn align(ours: &[Run], theirs: &[(Vec<u8>, i32)]) -> Aligned {
    let mut a = Aligned::default();
    let (mut i, mut j) = (0usize, 0usize);
    while i < ours.len() {
        if j == theirs.len() {
            a.tail = ours.len() - i;
            return a;
        }
        let r = &ours[i];
        if r.in_flight {
            let end = ours[i..].iter().position(|x| x.packet != r.packet).map_or(ours.len(), |p| i + p);
            let n = end - i;
            let read = j + n <= theirs.len() && (0..n).all(|q| ours[i + q].cmd[..] == theirs[j + q].0[..]);
            if read {
                a.flight_read += 1;
                a.equal += n;
                j += n;
            } else {
                a.flight_skipped += 1;
            }
            i = end;
            continue;
        }
        if r.cmd[..] != theirs[j].0[..] {
            a.diverged = Some((i, j));
            return a;
        }
        a.equal += 1;
        i += 1;
        j += 1;
    }
    if j < theirs.len() {
        a.diverged = Some((i, j));
    }
    a
}

fn common_prefix(ours: &[&[u8]], theirs: &[(Vec<u8>, i32)]) -> usize {
    ours.iter().zip(theirs).take_while(|(a, t)| a[..] == t.0[..]).count()
}

/// The server's messages to this client: a level change puts the slot back to connected (`SV_InactivateClients`,
/// which runs before the server sends `svc_changing` and `reconnect`).
fn server_message(data: &[u8], start: usize, end: usize, s: &mut Session) {
    s.cl.begin(s.rx[1].incoming_sequence);
    let mut r = BitReader::with_bits(data, end);
    if r.seek(start).is_err() {
        return;
    }
    let (msgs, failed, _) = s.cl.read_all(&mut r);
    if let (Some(f), true) = (failed, std::env::var_os("CMD_REPLAY_DEBUG").is_some()) {
        eprintln!("record {}: s>c read stopped: {:?} {:?}", s.packet, f.id, f.error);
    }
    for m in msgs {
        if std::env::var_os("CMD_REPLAY_DEBUG").is_some() {
            if let Svc::StuffText(t) = &m.msg {
                eprintln!("stufftext at record {}: {:?}", s.packet, t.lossy().chars().take(40).collect::<String>());
            }
        }
        match &m.msg {
            Svc::Changing(_) => {
                if std::env::var_os("CMD_REPLAY_DEBUG").is_some() {
                    eprintln!("svc_changing at record {}", s.packet);
                }
                s.state = Signon::Connected
            }
            Svc::StuffText(t) if t.lossy().contains("reconnect") => {
                // The server inactivated the client at the level change, at a moment between its last ordinary
                // packet to it and this one; client packets recorded in between may or may not have been read
                // before (C reads them while the client is still spawned, or ignores them after).
                let since = s.last_s2c;
                for r in s.runs.iter_mut().rev().take_while(|r| r.packet > since) {
                    r.in_flight = true;
                }
                s.state = Signon::Connected
            }
            // The client's `clc_resourcelist` answer is read against the server's list.
            Svc::ResourceList(l) => s.sv.learn_resources(l),
            _ => {}
        }
    }
}

fn client_message(data: &[u8], start: usize, end: usize, dropped: i32, s: &mut Session, c: &mut Counts) {
    s.sv.begin();
    let mut r = BitReader::with_bits(data, end);
    if r.seek(start).is_err() {
        return;
    }
    let seq = s.rx[0].incoming_sequence;
    loop {
        match s.sv.read(&mut r) {
            Step::Msg(m) => match &m.msg {
                Clc::StringCmd(t) => {
                    let t = t.lossy();
                    if std::env::var_os("CMD_REPLAY_DEBUG").is_some() {
                        eprintln!("stringcmd {:?} in {:?}", t.chars().take(24).collect::<String>(), s.state);
                    }
                    match t.split_whitespace().next() {
                        Some("new") => s.state = Signon::Connected,
                        Some("spawn") if s.state == Signon::Connected => s.state = Signon::Spawning,
                        Some("begin") if s.state == Signon::Spawning => s.state = Signon::Spawned,
                        _ => {}
                    }
                }
                Clc::Move(mv) => {
                    let key = (m.start + 8) >> 3;
                    let size = (m.end >> 3) as isize - key as isize - 1;
                    let checksum_ok = size >= 0 && key + 1 + size as usize <= data.len() && clc::block_sequence_crc(&data[key + 1..key + 1 + size as usize], seq as i32) == mv.checksum;
                    let cmds: Vec<UserCmd> = mv.decoded.iter().filter_map(|b| usercmd_from_bytes(b)).collect();
                    let cm = ClientMove { packet_loss: mv.packet_loss, numbackup: mv.numbackup, numcmds: mv.newcmds, cmds, checksum_ok };
                    let cx = MoveContext { net_drop: dropped, incoming_sequence: seq, spawned: s.state == Signon::Spawned, paused: false, frozen: false, fixangle: false };
                    let plan = plan_move(&cm, &cx, s.lastcmd.msec);
                    c.add("clc_move packets", 1);
                    if plan.drop_client {
                        c.add("clc_move: client dropped (too many commands)", 1);
                        continue;
                    }
                    if plan.ignored {
                        c.add(if checksum_ok { "clc_move: ignored, not spawned" } else { "clc_move: ignored, checksum differs" }, 1);
                        continue;
                    }
                    if dropped > 0 {
                        c.add("clc_move: after a loss", 1);
                    }
                    // The plan's order: repeats of the last command, then backups, then the new commands.
                    let first_new = plan.runs.len().saturating_sub(usize::from(mv.newcmds));
                    for (k, (cmd, _seed)) in plan.runs.iter().enumerate() {
                        let (cmd, origin) = match cmd {
                            None => (s.lastcmd, Origin::Repeat),
                            Some(x) => (*x, if k >= first_new { Origin::New } else { Origin::Backup }),
                        };
                        let mut pieces = Vec::new();
                        split(&cmd, &mut pieces);
                        let was_split = pieces.len() > 1;
                        for p in pieces {
                            s.runs.push(Run { cmd: usercmd_to_bytes(&p), origin, split: was_split, packet: s.packet, in_flight: false });
                        }
                    }
                    if let Some(l) = plan.lastcmd {
                        s.lastcmd = l;
                    }
                }
                _ => {}
            },
            Step::End { ignored } => {
                if std::env::var_os("CMD_REPLAY_DEBUG").is_some() && ignored > 0 {
                    eprintln!("end, {ignored} bits ignored");
                }
                break;
            }
            Step::Err(f) => {
                if std::env::var_os("CMD_REPLAY_DEBUG").is_some() {
                    eprintln!("read error {:?} {:?}", f.id, f.error);
                }
                break;
            }
        }
    }
}
