// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks csrs-msg against a capture of the unmodified client and server (S3 task 5).
//!
//!   cargo run --release -p csrs-msg --example verify_capture -- <capture.cap> --delta-lst <delta.lst>
//!       [--spy <pmove-v2.bin>] [--prefix] [--resources <out.tsv>] [--usercmds] [--messages <out.txt>]
//!       [--inventory <out.jsonl>] [--server-frames <frames.bin>] [--movelog <out.jsonl>]
//!
//! The capture is walked with csrs-netchan as in its own verifier. Then every netchan message is
//! read **in order**, command by command, with the context the earlier messages built (no
//! searching): server messages with [`ClientState`] (the packet's message, then each reassembled
//! fragment buffer, as `CL_ReadNetMessage` does), client messages with [`ServerState`].
//!
//! Strict (exit 1 on any failure):
//! - every message of both directions is read to the end of its netchan message (only padding
//!   left, or the engine's own stop: `svc_disconnect`, a second `clc_move`);
//! - each message, written back with csrs-msg, gives exactly its bits;
//! - the client tables built from `svc_deltatable` equal the server's `delta.lst` tables.
//!
//! Measured (reported, not required): the `clc_move` checksum recomputed the server's way; the
//! server's movevars (spy) encoded from zeros against the first `svc_deltamovevars`; per new
//! entity, the server's baseline choice recomputed on the reconstructed (quantized) frame; per
//! entity in both frames, the fields we would send against the fields sent; a value re-encode of
//! each frame; and the spy's `PM_Move` commands against the decoded ones.
//!
//! Prints counts only. Captures stay in `private/`; `delta.lst` is read where the game keeps it.
//!
//! `--inventory` and `--server-frames` (S4 6c): every entity update and client command whose re-encode differs, with
//! the server's own unquantized frames when given (`support/inventory.rs`, `csrs-server --frame-dump`).
//!
//! `--movelog <out.jsonl>` (PT phase 2 movement anomaly): one line per client move packet with the capture time, the
//! connection, the netchan's sequence and drop count, the backups and new commands (each new command's `msec` and
//! pitch and yaw), and the newest command's movement and buttons, the fields of `csrs-server --movelog` that come from
//! the client; and one `s2c` line per server-to-client datagram (time, connection, bytes). Works on a capture of
//! either server, so `scripts/movelog-report.py` compares the C and Rust sessions on the same terms.
//!
//! `--resources <out.tsv>` (S4 task 2d) also writes each `svc_serverdata` (map, map CRC, hull sizes) and each
//! `svc_resourcelist` entry (kind, index, name), decoded as above, to a file: game file names, so keep it private.
//! Each `clc_fileconsistency` answer follows as `consistency` lines (list, resource index, then the MD5 word or
//! the client's model mins and maxs: S4 task 6a's reference for `csrs_world::studio::studio_bounds`).
//!
//! `--messages <out.txt>` (S4 6c part 5) writes one line per server-to-client command: the capture time in seconds,
//! the connection, and its name; a user message with its name, the printable characters of its body (TextMsg's
//! round results, ResetHUD at a spawn), then ` | ` and the body in hex (S4 M3: DeathMsg, Damage, Health). Player
//! names are in it too: keep it private.

use std::collections::{BTreeMap, HashMap};

#[path = "support/inventory.rs"]
mod inventory;

use csrs_bitio::{BitReader, BitWriter};
use csrs_capture::format::{read_all, read_prefix, Dir, Kind};
use csrs_delta::codec::{self, EntityUpdate};
use csrs_delta::snapshot::{self, ServerCtx};
use csrs_delta::table::{TableId, Tables};
use csrs_delta::{layout, NoEncoder, ReGame, StructId};
use csrs_msg::clc::{self, Clc};
use csrs_msg::client::ClientState;
use csrs_msg::server::ServerState;
use csrs_msg::svc::{self, Svc};
use csrs_msg::{Located, Step};
use csrs_netchan::chan::{Config, Netchan, Sock};
use csrs_netchan::cookie::{self, ClientEcho, Negotiated};
use csrs_netchan::packet::{self, Class, RELIABLE};
use csrs_netchan::random::Scripted;
use csrs_netchan::split::Reassembler;

#[derive(Default)]
struct Counts(BTreeMap<String, u64>);

impl Counts {
    fn add(&mut self, k: impl Into<String>) {
        self.addn(k, 1);
    }
    fn addn(&mut self, k: impl Into<String>, n: u64) {
        *self.0.entry(k.into()).or_default() += n;
    }
}

/// The bits `a..b` of `data`, re-packed from bit 0, with the pad bits cleared.
fn bits_of(data: &[u8], a: usize, b: usize) -> Vec<u8> {
    let mut r = BitReader::with_bits(data, b);
    r.seek(a).unwrap();
    let v = r.read_bits(b - a).unwrap();
    let mut w = BitWriter::new(v.len() + 8);
    w.write_bits(&v, b - a);
    masked(&w.finish(), b - a)
}

fn masked(b: &[u8], bits: usize) -> Vec<u8> {
    let mut v = b[..bits.div_ceil(8)].to_vec();
    if bits % 8 != 0 {
        *v.last_mut().unwrap() &= (1u8 << (bits % 8)) - 1;
    }
    v
}

/// Whether a writer's bits equal the bits `a..b` of `data`.
fn same(w: BitWriter, data: &[u8], a: usize, b: usize) -> bool {
    let n = w.pos();
    n == b - a && masked(&w.finish(), n) == bits_of(data, a, b)
}

struct Session {
    rx: [Netchan; 2],
    cl: ClientState,
    sv: ServerState,
    movevars_seen: bool,
    last_seq_c2s: Option<u32>,
}

#[derive(Default)]
struct Conn {
    pending: Option<Negotiated>,
    session: Option<Session>,
    split: Reassembler,
}

struct Ctx {
    tables: Tables,
    spy_movevars: Option<Vec<u8>>,
    capture_cmds: HashMap<Vec<u8>, u64>,
    /// Backup commands (re-sent ones), which the server runs again after a lost packet.
    backup_cmds: HashMap<Vec<u8>, u64>,
    c: Counts,
    m: Counts,
    bad: Counts,
    /// `--resources`: server data and resource list lines, in order.
    resources: Option<Vec<String>>,
    /// `--usercmds`: print each new client command.
    print_cmds: bool,
    /// `--messages <file>`: one line per server-to-client command: capture time (s), connection, name (user messages
    /// with their name and printable body), for timelines such as round ends and respawns (S4 6c part 5).
    messages: Option<std::io::BufWriter<std::fs::File>>,
    /// The record being read: capture time (microseconds) and connection.
    now: (u64, u32),
    /// `--movelog <file>`: each client move packet and each server datagram's time (PT phase 2).
    movelog: Option<std::io::BufWriter<std::fs::File>>,
    /// `--inventory` / `--server-frames`: every differing entity update and client command ([`inventory`]).
    inv: Option<inventory::Inventory>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().expect("capture path");
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let lst = std::fs::read(opt("--delta-lst").expect("--delta-lst <path>")).expect("read delta.lst");
    let tables = Tables::from_delta_lst(&lst).expect("delta.lst");

    let print_cmds = args.iter().any(|a| a == "--usercmds");
    let spy = opt("--spy").map(|p| std::fs::read(p).expect("read spy stream"));
    let spy_calls: Vec<Box<csrs_spy::stream::RecCall>> = spy
        .as_deref()
        .map(|s| {
            csrs_spy::stream::events(s)
                .filter_map(|e| match e {
                    csrs_spy::stream::Event::Call(c) if c.entry == 1 => Some(c),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let spy_movevars = spy_calls.first().map(|c| c.before.movevars.clone());

    let bytes = std::fs::read(path).expect("read capture");
    let records = if args.iter().any(|a| a == "--prefix") {
        let (r, stop) = read_prefix(&bytes).expect("capture");
        if let Some(e) = stop {
            eprintln!("note: stopped early: {e}");
        }
        r
    } else {
        read_all(&bytes).expect("capture")
    };

    let mut cx = Ctx { tables, spy_movevars, capture_cmds: HashMap::new(), backup_cmds: HashMap::new(), c: Counts::default(), m: Counts::default(), bad: Counts::default(), resources: opt("--resources").map(|_| Vec::new()), print_cmds,
        messages: opt("--messages").map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("create --messages"))), now: (0, 0),
        movelog: opt("--movelog").map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("create --movelog"))),
        inv: (opt("--inventory").is_some() || opt("--server-frames").is_some()).then(|| inventory::Inventory::new(opt("--inventory").as_deref(), opt("--server-frames").as_deref())) };
    let mut conns: BTreeMap<u32, Conn> = BTreeMap::new();

    for r in &records {
        if r.kind != Kind::Binary {
            continue;
        }
        let conn = conns.entry(r.conn).or_default();
        cx.now = (r.t_us, r.conn);
        if let Some(inv) = cx.inv.as_mut() {
            inv.conn = r.conn;
        }
        let di = (r.dir == Dir::ToClient) as usize;
        let mut d = r.data.clone();
        match packet::classify(&d) {
            Class::OutOfBand => {
                let text = String::from_utf8_lossy(&d[4..]).into_owned();
                if r.dir == Dir::ToServer && text.starts_with("connect ") {
                    conn.pending = cookie::server_negotiate(text.split('"').nth(1).unwrap_or("")).ok();
                } else if r.dir == Dir::ToClient && text.starts_with("client_connect ") {
                    let Some(n) = conn.pending.take() else { continue };
                    let info = &text["client_connect ".len()..];
                    if let ClientEcho::Accept { use_cookie, cookie: k } = cookie::client_check_reply(n.cookie.unwrap_or(0), info) {
                        let cfg = |sock| Config {
                            sock,
                            qport: n.qport as u16,
                            use_lzss: true,
                            use_cookie,
                            local: false,
                            sequence_window: csrs_netchan::chan::DEFAULT_SEQUENCE_WINDOW,
                        };
                        let mut rx = [Netchan::setup(cfg(Sock::Server), &mut Scripted::new(&[1])), Netchan::setup(cfg(Sock::Client), &mut Scripted::new(&[]))];
                        for ch in &mut rx {
                            ch.set_cookie(k);
                        }
                        cx.c.add("sessions");
                        conn.session = Some(Session { rx, cl: ClientState::new(), sv: ServerState::new(cx.tables.clone()), movevars_seen: false, last_seq_c2s: None });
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
        let Ok(a) = s.rx[di].process(&d) else { continue };
        let reliable = a.header.w1 & RELIABLE != 0;
        if di == 0 {
            if let Some(msg) = &a.message {
                let seq = s.rx[0].incoming_sequence;
                client_message(&msg.data, msg.start_bit, msg.end_bit, seq, a.dropped, reliable, s, &mut cx);
                s.last_seq_c2s = Some(a.header.sequence());
            }
            // The server reads the packet's message, then a reassembled fragment buffer
            // (`SV_ReadPackets`, `sv_main.c:431-456`): the client sends `spawn` this way.
            while let Some(Ok(asm)) = s.rx[0].copy_normal_fragments() {
                let seq = s.rx[0].incoming_sequence;
                let n = asm.data.len() * 8;
                cx.c.add("c>s fragment buffers");
                client_message(&asm.data, 0, n, seq, a.dropped, true, s, &mut cx);
            }
        } else {
            if let Some(w) = cx.movelog.as_mut() {
                use std::io::Write;
                writeln!(w, "{{\"s2c\":{:.6},\"c\":{},\"len\":{}}}", cx.now.0 as f64 / 1e6, cx.now.1, d.len()).expect("write --movelog");
            }
            let seq = s.rx[1].incoming_sequence;
            if let Some(msg) = &a.message {
                server_message(&msg.data, msg.start_bit, msg.end_bit, seq, if reliable { "reliable" } else { "unreliable" }, s, &mut cx);
            }
            while let Some(Ok(asm)) = s.rx[1].copy_normal_fragments() {
                let n = asm.data.len() * 8;
                server_message(&asm.data, 0, n, seq, "fragments", s, &mut cx);
            }
        }
    }

    spy_report(&spy_calls, &mut cx);
    if let (Some(path), Some(lines)) = (opt("--resources"), cx.resources.as_ref()) {
        std::fs::write(&path, lines.join("\n") + "\n").expect("write --resources");
        println!("resources: {} lines written", lines.len());
    }

    if let Some(o) = cx.messages.as_mut() {
        use std::io::Write;
        o.flush().expect("flush --messages");
    }
    if let Some(o) = cx.movelog.as_mut() {
        use std::io::Write;
        o.flush().expect("flush --movelog");
    }
    if let Some(inv) = cx.inv.as_mut() {
        inv.finish();
        println!("inventory (S4 6c; --inventory for each case):");
        for (k, v) in &inv.counts {
            println!("  {k}: {v}");
        }
    }
    println!("records: {}", records.len());
    for (k, v) in &cx.c.0 {
        println!("  {k}: {v}");
    }
    println!("measured (not required to match):");
    for (k, v) in &cx.m.0 {
        println!("  {k}: {v}");
    }
    if cx.bad.0.is_empty() {
        println!("mismatches: none");
    } else {
        println!("MISMATCHES:");
        for (k, v) in &cx.bad.0 {
            println!("  {k}: {v}");
        }
        std::process::exit(1);
    }
}

/// One server-to-client netchan message (or reassembled fragment buffer), read to the end.
fn server_message(data: &[u8], start: usize, end: usize, seq: u32, kind: &str, s: &mut Session, cx: &mut Ctx) {
    s.cl.begin(seq);
    let mut r = BitReader::with_bits(data, end);
    r.seek(start).unwrap();
    let mut n = 0;
    let mut frame = false;
    loop {
        match s.cl.read(&mut r) {
            Step::Msg(m) => {
                n += 1;
                frame |= matches!(m.msg, Svc::Time(_));
                server_msg(data, &m, s, cx);
            }
            Step::End { ignored } => {
                if ignored > 0 {
                    cx.c.add("s>c bits left unread after svc_disconnect (the client stops)");
                }
                break;
            }
            Step::Err(f) => {
                let name = f.id.map(svc::name).unwrap_or("?");
                cx.bad.add(format!("s>c read stopped: {name}: {:?}", f.error));
                return;
            }
        }
    }
    cx.c.add(format!("s>c {kind} messages read to the end"));
    if n > 1 {
        cx.c.add(format!("s>c {kind} messages with more than one command"));
    }
    if kind == "reliable" && frame {
        cx.c.add("s>c reliable messages that also carried a frame (reliable then unreliable data)");
    }
    cx.c.addn("s>c commands", n);
}

fn server_msg(data: &[u8], m: &Located<Svc>, s: &mut Session, cx: &mut Ctx) {
    let t = &s.cl.tables.tables;
    let mut w = BitWriter::new(1 << 17);
    svc::write(&mut w, t, &m.msg);
    let name = match &m.msg {
        Svc::User(_) => "user messages".to_string(),
        msg => msg.name(),
    };
    if let Some(o) = cx.messages.as_mut() {
        use std::io::Write;
        let line = match &m.msg {
            Svc::User(u) => {
                let body: String = u.body.as_deref().unwrap_or(&[]).iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { ' ' }).collect();
                let hex: String = u.body.as_deref().unwrap_or(&[]).iter().map(|b| format!("{b:02x}")).collect();
                format!("user {} {} | {hex}", String::from_utf8_lossy(&u.name), body.split_whitespace().collect::<Vec<_>>().join(" "))
            }
            _ => name.clone(),
        };
        writeln!(o, "{:.3} {} {}", cx.now.0 as f64 / 1e6, cx.now.1, line).expect("write --messages");
    }
    if same(w, data, m.start, m.end) {
        cx.c.add(format!("s>c {name} re-encoded bit for bit"));
    } else {
        cx.bad.add(format!("s>c {name} re-encode differs"));
    }
    match &m.msg {
        Svc::User(u) => {
            cx.m.add(format!("  user message {}", String::from_utf8_lossy(&u.name)));
            if u.body.is_none() {
                cx.c.add("user messages too long to read (engine quirk)");
            }
        }
        Svc::ResourceList(l) => {
            if let Some(out) = cx.resources.as_mut() {
                let list = out.iter().filter(|l| l.starts_with("serverdata\t")).count();
                for r in &l.resources {
                    out.push(format!("resource\t{list}\t{}\t{}\t{}\t{}\t{}", r.kind, r.index, r.flags, r.download_size, String::from_utf8_lossy(&r.name.bytes)));
                }
            }
            s.sv.learn_resources(l)
        }
        Svc::ServerData(d) if cx.resources.is_some() => {
            let hulls: String = d.hulls.iter().map(|b| format!("{b:02x}")).collect();
            let line = format!("serverdata\t{}\t{}\t{}\t{}\t{hulls}", d.protocol, String::from_utf8_lossy(&d.map.bytes), d.map_crc as u32, d.max_models);
            cx.resources.as_mut().unwrap().push(line);
        }
        Svc::DeltaMoveVars(_) if !s.movevars_seen => {
            s.movevars_seen = true;
            if TableId::ALL.iter().all(|&id| t[id].fields == cx.tables[id].fields) {
                cx.c.add("client tables (from svc_deltatable) equal the server's");
            } else {
                cx.bad.add("client tables differ from the server's");
            }
            if let Some(smv) = &cx.spy_movevars {
                let zero = vec![0; layout(StructId::MoveVars).size];
                let mut w = BitWriter::new(1024);
                let wrote = codec::write_movevars(&mut w, &cx.tables, &mut NoEncoder, &zero, smv).unwrap();
                cx.m.add(if wrote && same(w, data, m.start, m.end) {
                    "first svc_deltamovevars equals the server's movevars (spy) encoded from zeros"
                } else {
                    "first svc_deltamovevars differs from the server's movevars (spy) encoded"
                });
            }
        }
        Svc::SpawnBaseline(b) => {
            cx.c.addn("baseline entities", b.entities.len() as u64);
            cx.c.addn("instanced baselines", b.instanced.len() as u64);
        }
        Svc::ClientData(Some(cd)) => {
            cx.c.addn("weapon_data updates", cd.weapons.len() as u64);
        }
        Svc::PacketEntities(pe) => {
            if pe.applied {
                cx.c.addn("entity updates", pe.updates.len() as u64);
                measure_frame(data, m, pe, s, cx);
            } else {
                cx.c.add("packet entities flushed (CL_ValidateDeltaPacket)");
            }
        }
        _ => {}
    }
}

/// Measured: the server's baseline choice, the field sets, and a value re-encode, on the
/// reconstructed frame (as in task 4, now on every frame).
fn measure_frame(data: &[u8], m: &Located<Svc>, pe: &snapshot::PacketEntitiesMsg, s: &Session, cx: &mut Ctx) {
    let (Some(sd), Some(cl)) = (&s.cl.serverdata, &s.cl.frames) else { return };
    let t = &cx.tables;
    let time = s.cl.time as f64;
    let to = cl.frame_entities(cl.frame());
    let old: Vec<Vec<u8>> = pe.delta_from.map(|d| cl.frame_entities(&cl.frames[d as usize & (cl.frames.len() - 1)])).unwrap_or_default();
    // No game encoder: this engine unlinks them at every map spawn (`SV_SpawnServer` calls `Delta_Init` again,
    // `sv_init.c:941`, after `RegisterEncoders` ran at load), so a server built from this tree sends every entity with all
    // fields active (S4 6c: C's frames re-encode this way in all but 16 of 950 frames, with ReGameDLL's encoders 506
    // differ). CSRS_FRAME_ENCODERS=regame measures against ReGameDLL's, as a GoldSrc-like engine would apply them.
    let mut enc: Box<dyn csrs_delta::Encoder> = if std::env::var("CSRS_FRAME_ENCODERS").as_deref() == Ok("regame") {
        Box::new(ReGame::new(sd.playernum as i32))
    } else {
        Box::new(NoEncoder)
    };
    let baselines = |n: i32| cl.baselines[n as usize].clone();
    let removed: Vec<i32> = pe.updates.iter().filter(|u| u.1 == EntityUpdate::Removed(2)).map(|u| u.0).collect();
    let removed_fn = |n: i32| removed.contains(&n);
    let cls = |_| Vec::new();
    let sx = ServerCtx {
        maxclients: sd.maxclients as i32,
        max_edicts: sd.max_edicts as i32,
        timebase: time,
        baseline: &baselines,
        instanced: &[],
        instanced_on: false,
        last_valid_baseline: 0,
        classname: &cls,
        removed_from_server: &removed_fn,
    };
    let num = |s: &Vec<u8>| i32::from_le_bytes(s[4..8].try_into().unwrap());
    for (n, u) in &pe.updates {
        let EntityUpdate::Delta { baseline, .. } = u else { continue };
        if old.iter().any(|s| num(s) == *n) {
            continue;
        }
        let Some(idx) = to.iter().position(|s| num(s) == *n) else { continue };
        let player = *n >= 1 && *n <= sd.maxclients as i32;
        let (_, off) = snapshot::find_best_baseline(t, &mut *enc, idx, baselines(*n), &to, player, time).unwrap();
        cx.m.add(if off == baseline.unwrap_or(0) { "new entities: recomputed baseline offset agrees" } else { "new entities: recomputed baseline offset differs" });
    }
    for o in &old {
        let n = num(o);
        let Some(new) = to.iter().find(|s| num(s) == n) else { continue };
        let captured: Vec<usize> = match pe.updates.iter().find(|u| u.0 == n) {
            Some((_, EntityUpdate::Delta { baseline: None, sent, .. })) => sent.iter().map(|x| x.index).collect(),
            Some(_) => continue,
            None => Vec::new(),
        };
        let player = n >= 1 && n <= sd.maxclients as i32;
        let et = i32::from_le_bytes(new[0..4].try_into().unwrap());
        let id = codec::entity_table(et, if player { codec::DeltaType::Player } else { codec::DeltaType::Entity });
        let active = codec::active_fields(t, id, &mut *enc, o, new);
        let ours: Vec<usize> = t[id].fields.iter().enumerate().filter(|(i, f)| active[*i] && !csrs_delta::field::equal(f, o, new)).map(|(i, _)| i).collect();
        cx.m.add(if ours == captured {
            "entities in both frames: our changed fields equal the server's"
        } else if ours.iter().all(|i| captured.contains(i)) {
            "entities in both frames: our changed fields a strict subset of the server's"
        } else {
            "entities in both frames: our changed fields include ones the server did not send"
        });
    }
    let mut w = BitWriter::new(1 << 17);
    let from = pe.delta_from.map(|d| (d, &old[..]));
    snapshot::emit_packet_entities(&mut w, t, &mut *enc, from, &to, &sx).unwrap();
    // CSRS_EXPLAIN_FRAMES=N: for the first N differing frames, the two lengths and the first differing bit (offsets
    // and counts only), to tell a value's rounding from the frame's structure.
    let explain = std::env::var("CSRS_EXPLAIN_FRAMES").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let ours_bits = w.pos();
    let ours = masked(&w.clone().finish(), ours_bits);
    let theirs = bits_of(data, m.start, m.end);
    let equal = ours_bits == m.end - m.start && ours == theirs;
    if let Some(inv) = cx.inv.as_mut() {
        let fi = inventory::FrameIn {
            tables: t,
            sequence: cl.incoming_sequence as u32,
            playernum: sd.playernum,
            maxclients: sd.maxclients as i32,
            time,
            delta_from: pe.delta_from,
            updates: &pe.updates,
            old: &old,
            to: &to,
            baseline: &baselines,
            captured_bits: m.end - m.start,
            ours_bits,
            equal,
        };
        inv.frame(&fi, &mut *enc);
    }
    if !equal && explain > 0 {
        let k = cx.m.0.get("frames re-encoded from reconstructed values: different bits").copied().unwrap_or(0);
        if k < explain {
            let first = (0..ours_bits.min(m.end - m.start)).find(|&i| (ours[i / 8] >> (i % 8)) & 1 != (theirs[i / 8] >> (i % 8)) & 1);
            let kinds: Vec<String> = pe
                .updates
                .iter()
                .map(|(n, u)| match u {
                    EntityUpdate::Removed(r) => format!("{n}:rm{r}"),
                    EntityUpdate::Delta { baseline, entity_type, sent, .. } => {
                        format!("{n}:{}{}{}", sent.len(), if baseline.is_some() { "b" } else { "" }, if entity_type.is_some() { "t" } else { "" })
                    }
                })
                .collect();
            // The player's fields as sent, by name, and the fields our encoder finds active and changed.
            if let (Some((_, EntityUpdate::Delta { table: Some(id), sent, .. })), Some(new)) = (pe.updates.iter().find(|u| u.0 == 1), to.iter().find(|s| num(s) == 1)) {
                let names: Vec<&str> = sent.iter().map(|x| t[*id].fields[x.index].name).collect();
                let o = old.iter().find(|s| num(s) == 1).cloned().unwrap_or_else(|| baselines(1));
                let active = codec::active_fields(t, *id, &mut *enc, &o, new);
                let ours: Vec<&str> = t[*id].fields.iter().enumerate().filter(|(i, f)| active[*i] && !csrs_delta::field::equal(f, &o, new)).map(|(_, f)| f.name).collect();
                eprintln!("explain player: table {id:?}; sent {names:?}; ours {ours:?}");
            }
            eprintln!(
                "explain frame: delta_from {:?}, captured {} bits, ours {ours_bits}, first difference at bit {first:?}; updates {}",
                pe.delta_from.is_some(),
                m.end - m.start,
                kinds.join(" ")
            );
        }
    }
    cx.m.add(if equal { "frames re-encoded from reconstructed values: same bits" } else { "frames re-encoded from reconstructed values: different bits" });
}

/// One client-to-server netchan message, read to the end.
#[allow(clippy::too_many_arguments)]
fn client_message(data: &[u8], start: usize, end: usize, seq: u32, dropped: i32, reliable: bool, s: &mut Session, cx: &mut Ctx) {
    s.sv.begin();
    let mut r = BitReader::with_bits(data, end);
    r.seek(start).unwrap();
    let mut n = 0;
    let mut kinds = (false, false);
    loop {
        match s.sv.read(&mut r) {
            Step::Msg(m) => {
                n += 1;
                let mut w = BitWriter::new(1 << 14);
                clc::write(&mut w, &s.sv.tables, &m.msg);
                if same(w, data, m.start, m.end) {
                    cx.c.add(format!("c>s {} re-encoded bit for bit", m.msg.name()));
                } else {
                    cx.bad.add(format!("c>s {} re-encode differs", m.msg.name()));
                }
                match &m.msg {
                    Clc::Move(mv) => {
                        kinds.1 = true;
                        cx.c.addn("usercmds", mv.cmds.len() as u64);
                        cx.c.addn("new usercmds", mv.newcmds as u64);
                        // Measured: each command re-encoded from its decoded *values* (task 4).
                        let mut from = vec![0; layout(StructId::UserCmd).size];
                        let numcmds = mv.cmds.len();
                        for (k, (d, sent)) in mv.decoded.iter().zip(&mv.cmds).enumerate() {
                            let mut a = BitWriter::new(256);
                            codec::write_usercmd(&mut a, &s.sv.tables, &mut NoEncoder, &from, d).unwrap();
                            let mut b = BitWriter::new(256);
                            codec::write_sent(&mut b, &s.sv.tables[TableId::UserCmd], sent);
                            let (na, nb) = (a.pos(), b.pos());
                            let equal = na == nb && masked(&a.finish(), na) == masked(&b.finish(), nb);
                            cx.m.add(if equal { "usercmds re-encoded from decoded values: same bits" } else { "usercmds re-encoded from decoded values: different bits" });
                            if let Some(inv) = cx.inv.as_mut() {
                                // `CL_WritePacket` writes the oldest command first: the k-th of n is number seq - (n - 1 - k).
                                let number = seq.wrapping_sub((numcmds - 1 - k) as u32);
                                inv.usercmd(&s.sv.tables, seq, k, number, &from, d, sent, equal);
                            }
                            from = d.clone();
                        }
                        for d in &mv.decoded[mv.numbackup as usize..] {
                            *cx.capture_cmds.entry(d.clone()).or_default() += 1;
                        }
                        if cx.print_cmds {
                            // `--usercmds` (S4 task 5c): each new command's fields, from the `usercmd_t` layout.
                            let l = layout(StructId::UserCmd);
                            let at = |_: &[u8], n: &str| l.members.iter().find(|m| m.name == n || m.name.strip_suffix("[0]") == Some(n)).map(|m| m.offset).unwrap_or_else(|| panic!("usercmd member {n}"));
                            let f = |d: &[u8], n: &str| { let o = at(d, n); f32::from_le_bytes(d[o..o + 4].try_into().unwrap()) };
                            let first_new = mv.decoded.len() - mv.newcmds as usize;
                            for (j, d) in mv.decoded[first_new..].iter().enumerate() {
                                // The command number, as the inventory counts it (`CL_WritePacket` writes the oldest first).
                                let number = seq.wrapping_sub((mv.decoded.len() - 1 - (first_new + j)) as u32);
                                print!("cmd {number} ");
                                let o = at(d, "msec");
                                let va = at(d, "viewangles");
                                let ang: Vec<f32> = (0..3).map(|k| f32::from_le_bytes(d[va + 4 * k..va + 4 * k + 4].try_into().unwrap())).collect();
                                let b = at(d, "buttons");
                                println!(
                                    "usercmd msec {} angles {:.1} {:.1} {:.1} fwd {} side {} up {} buttons {:#x} lerp {} impulse {} weapon {}",
                                    d[o], ang[0], ang[1], ang[2], f(d, "forwardmove"), f(d, "sidemove"), f(d, "upmove"),
                                    u16::from_le_bytes([d[b], d[b + 1]]), i16::from_le_bytes([d[at(d, "lerp_msec")], d[at(d, "lerp_msec") + 1]]),
                                    d[at(d, "impulse")], d[at(d, "weaponselect")]
                                );
                            }
                        }
                        if let Some(w) = cx.movelog.as_mut() {
                            use std::io::Write;
                            let l = layout(StructId::UserCmd);
                            let at = |n: &str| l.members.iter().find(|m| m.name == n || m.name.strip_suffix("[0]") == Some(n)).map(|m| m.offset).unwrap_or_else(|| panic!("usercmd member {n}"));
                            let f = |d: &[u8], o: usize| f32::from_le_bytes(d[o..o + 4].try_into().unwrap());
                            let new = &mv.decoded[mv.decoded.len() - mv.newcmds as usize..];
                            let (o, va, b) = (at("msec"), at("viewangles"), at("buttons"));
                            let ms: Vec<String> = new.iter().map(|d| d[o].to_string()).collect();
                            let ang: Vec<String> = new.iter().map(|d| format!("[{:.3},{:.3}]", f(d, va), f(d, va + 4))).collect();
                            let (fm, sm, bt) = new.last().map_or((0.0, 0.0, 0), |d| (f(d, at("forwardmove")), f(d, at("sidemove")), u16::from_le_bytes([d[b], d[b + 1]])));
                            writeln!(
                                w,
                                "{{\"t\":{:.6},\"c\":{},\"seq\":{seq},\"drop\":{dropped},\"nb\":{},\"nc\":{},\"ms\":[{}],\"ang\":[{}],\"fm\":{fm},\"sm\":{sm},\"b\":{bt}}}",
                                cx.now.0 as f64 / 1e6, cx.now.1, mv.numbackup, mv.newcmds, ms.join(","), ang.join(",")
                            )
                            .expect("write --movelog");
                        }
                        for d in &mv.decoded[..mv.numbackup as usize] {
                            *cx.backup_cmds.entry(d.clone()).or_default() += 1;
                        }
                        if s.last_seq_c2s.is_some() {
                            cx.m.add(if mv.newcmds as i32 == dropped + 1 { "clc_move newcmds == sequence gap + 1" } else { "clc_move newcmds != sequence gap + 1" });
                        }
                        // SV_ParseClientMove (sv_client.c:3349-3385): CRC32_BlockSequence over the
                        // packet bytes after the checksum byte, keyed by the incoming sequence.
                        let key = (m.start + 8) >> 3;
                        let size = (m.end >> 3) as isize - key as isize - 1;
                        if size >= 0 && key + 1 + size as usize <= data.len() {
                            let crc = clc::block_sequence_crc(&data[key + 1..key + 1 + size as usize], seq as i32);
                            let aligned = (m.start + 8) % 8 == 0;
                            cx.m.add(match (crc == mv.checksum, aligned) {
                                (true, true) => "clc_move checksum matches (byte-aligned move)",
                                (false, true) => "clc_move checksum differs (byte-aligned move)",
                                (true, false) => "clc_move checksum matches (unaligned move)",
                                (false, false) => "clc_move checksum differs (unaligned move)",
                            });
                        }
                    }
                    Clc::StringCmd(_) => kinds.0 = true,
                    Clc::FileConsistency { replies, unplaced } => {
                        if unplaced.is_some() {
                            cx.c.add("clc_fileconsistency stopped at an unplaced index (engine quirk)");
                        }
                        // The client's answers, joined later with the resource lines of the same list.
                        if let Some(out) = cx.resources.as_mut() {
                            let list = out.iter().filter(|l| l.starts_with("serverdata\t")).count();
                            for r in replies {
                                out.push(match r {
                                    clc::Reply::Hash { index, value } => format!("consistency\t{list}\t{index}\thash\t{value:08x}"),
                                    clc::Reply::Bounds { index, bounds } => {
                                        let f: Vec<String> = bounds.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()).to_string()).collect();
                                        format!("consistency\t{list}\t{index}\tbounds\t{}", f.join("\t"))
                                    }
                                });
                            }
                        }
                    }
                    Clc::ResourceList { stopped: true, .. } => cx.c.add("clc_resourcelist stopped at a bad resource (engine quirk)"),
                    _ => {}
                }
            }
            Step::End { ignored } => {
                if ignored > 0 {
                    cx.c.add("c>s bits left unread after a second clc_move (the server stops)");
                }
                break;
            }
            Step::Err(f) => {
                cx.bad.add(format!("c>s read stopped: {}: {:?}", f.id.map(clc::name).unwrap_or("?"), f.error));
                return;
            }
        }
    }
    cx.c.add("c>s messages read to the end");
    if n > 1 {
        cx.c.add("c>s messages with more than one command");
    }
    if reliable && kinds.0 && kinds.1 {
        cx.c.add("c>s reliable messages with a stringcmd and a clc_move (reliable then unreliable data)");
    }
    cx.c.addn("c>s commands", n);
}

/// The spy's commands (what the server's movement code received) against the capture's decoded
/// new commands, with the task 4 explanations for the ones not found.
fn spy_report(spy_calls: &[Box<csrs_spy::stream::RecCall>], cx: &mut Ctx) {
    if spy_calls.is_empty() {
        return;
    }
    let mut per: BTreeMap<i32, (u64, u64)> = BTreeMap::new();
    for call in spy_calls {
        let e = per.entry(call.player_index).or_default();
        e.0 += 1;
        if cx.capture_cmds.contains_key(&call.before.cmd) {
            e.1 += 1;
        }
    }
    let ut = &cx.tables[TableId::UserCmd];
    let mut keys: Vec<&Vec<u8>> = cx.capture_cmds.keys().collect();
    keys.sort();
    let l = layout(StructId::UserCmd);
    let msec_at = l.member("msec").unwrap().offset;
    let imp = l.member("impulse").unwrap().offset;
    for call in spy_calls.iter().filter(|c| !cx.capture_cmds.contains_key(&c.before.cmd)) {
        // sv_pmove.c:911-920 runs a command over 50 ms as two halves (the second without impulse).
        let half = call.before.cmd[msec_at] as usize;
        let split = (half * 2..=half * 2 + 1).any(|full| {
            let mut k = call.before.cmd.clone();
            k[msec_at] = full as u8;
            full > 50
                && full < 256
                && (cx.capture_cmds.contains_key(&k)
                    || keys.iter().any(|c| {
                        let mut c2 = (*c).clone();
                        c2[imp] = 0;
                        c2 == k
                    }))
        });
        if split {
            cx.m.add("spy commands not found: a half of a decoded command over 50 ms (sv_pmove.c:911-920)");
            continue;
        }
        // SV_RunCmd halves by calling itself, so a command over 101 ms is halved again: its pieces
        // have msec M/4, M/8... (integer halving while over 50). Same fields otherwise; impulse
        // may be cleared.
        let deeper = keys.iter().any(|k| {
            let mut a = (*k).clone();
            let mut b = call.before.cmd.clone();
            a[msec_at] = 0;
            b[msec_at] = 0;
            if a != b {
                a[imp] = 0;
                b[imp] = 0;
                if a != b {
                    return false;
                }
            }
            let mut m = k[msec_at] as usize;
            let mut level = 0;
            while m > 50 {
                m /= 2;
                level += 1;
                if level >= 2 && m == half {
                    return true;
                }
            }
            false
        });
        if deeper {
            cx.m.add("spy commands not found: a quarter or smaller piece of a decoded command over 101 ms (the halving recurses)");
            continue;
        }
        if cx.backup_cmds.contains_key(&call.before.cmd) {
            cx.m.add("spy commands not found: equal to a decoded backup command (run again after a lost packet)");
            continue;
        }
        if half == 0 {
            cx.m.add("spy commands not found: msec 0 (paused or frozen player, sv_client.c:3398-3406)");
            continue;
        }
        let diff = |k: &Vec<u8>| -> Vec<&'static str> {
            ut.fields.iter().filter(|f| k[f.offset..f.offset + f.size.min(4)] != call.before.cmd[f.offset..f.offset + f.size.min(4)]).map(|f| f.name).collect()
        };
        let best = keys.iter().map(|k| diff(k)).min_by_key(|d| d.len());
        match best {
            Some(d) if !d.is_empty() && d.len() <= 2 => cx.m.add(format!("spy commands not found: nearest decoded command differs in {}", d.join(", "))),
            Some(d) if d.is_empty() => cx.m.add("spy commands not found: equal in every field, differ outside them"),
            _ => cx.m.add("spy commands not found: no decoded command within 2 fields"),
        }
    }
    for (p, (n, found)) in per {
        cx.m.addn(format!("spy PM_Move commands of player {p}"), n);
        cx.m.addn(format!("spy PM_Move commands of player {p} found byte for byte among the capture's decoded commands"), found);
    }
}
