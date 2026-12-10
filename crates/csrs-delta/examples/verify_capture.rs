// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks csrs-delta against a capture of the unmodified client and server (S3 task 4).
//!
//!   cargo run --release -p csrs-delta --example verify_capture -- <capture.cap> --delta-lst <delta.lst>
//!       [--spy <pmove-v2.bin>] [--prefix]
//!
//! The capture is walked with csrs-netchan as in its own verifier. Then, per session:
//! - **Delta tables**: the `svc_deltatable` messages the server's `delta.lst` gives are searched
//!   for, bit by bit, in the server's reliable data; the `svc_serverdata` right before them is
//!   parsed (it must end exactly where they start) for `maxclients`, `max_edicts` and the player
//!   slot. The tables decode into client tables equal to the server's.
//! - **Movevars**: the `svc_deltamovevars` that follows decodes and re-encodes bit for bit. With
//!   `--spy`, the server's own movevars (from its first recorded `PM_Move`) encoded from zeros
//!   give exactly the captured bits.
//! - **Baselines**: `svc_spawnbaseline` is found by a validated search (a full parse with
//!   increasing entity numbers that ends before the data does); decoded and re-encoded.
//! - **Usercmds**: every `clc_move` in client packets: each command decoded, the sent fields
//!   re-encoded bit for bit; re-encoding from the decoded *values* is measured, not required.
//!   With `--spy`, the new commands are compared with the commands the server's movement code
//!   received (the original engine decoder's output), byte for byte.
//! - **Frames**: server packets without reliable data or fragments start with `svc_time`,
//!   `svc_clientdata` and the packet entities. These are decoded through `snapshot::Client` (frame
//!   ring, baselines, baseline offsets) and re-encoded bit for bit. The server's baseline choice is
//!   recomputed on the reconstructed (quantized) frame with ReGameDLL's encoders, and a value
//!   re-encode of each frame is tried; both are measured.
//!
//! Prints counts only. Exits 1 on any strict mismatch. Captures stay in `private/`, and the
//! `delta.lst` is read where the game keeps it.

use std::collections::{BTreeMap, HashMap};

use csrs_bitio::{BitReader, BitWriter};
use csrs_capture::format::{read_all, read_prefix, Dir, Kind};
use csrs_delta::codec::{self, EntityUpdate};
use csrs_delta::snapshot::{self, Client, ServerCtx};
use csrs_delta::table::{read_table_field, write_wire_field, ClientTables, TableId, Tables, SVC_DELTATABLE};
use csrs_delta::{layout, NoEncoder, ReGame, StructId};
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

/// A bit range of a buffer.
#[derive(Clone)]
struct Blob {
    data: Vec<u8>,
    start: usize,
    end: usize,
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

/// Bit positions in `blob` where `pattern` (of `bits` bits) starts.
fn find_bits(blob: &Blob, pattern: &[u8], bits: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if blob.end < blob.start + bits {
        return out;
    }
    let first = BitReader::with_bits(pattern, bits).ubits(32).unwrap();
    let want = bits_of(pattern, 0, bits);
    let mut r = BitReader::with_bits(&blob.data, blob.end);
    for p in blob.start..=blob.end - bits {
        r.seek(p).unwrap();
        if r.ubits(32).unwrap() == first && bits_of(&blob.data, p, p + bits) == want {
            out.push(p);
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
struct ServerData {
    playernum: u8,
    maxclients: u8,
    max_edicts: u16,
}

/// `svc_serverdata` (`sv_client.c:1492-1512`) parsed forward from `p`; `Some` if it ends at `end`.
fn parse_serverdata(data: &[u8], p: usize, end: usize) -> Option<ServerData> {
    let mut r = BitReader::with_bits(data, end);
    r.seek(p).ok()?;
    (r.byte().ok()? == 11).then_some(())?;
    (r.long().ok()? == 49).then_some(())?;
    r.long().ok()?;
    r.long().ok()?;
    let playernum = r.byte().ok()?;
    let maxclients = r.byte().ok()?;
    let max_edicts = r.word().ok()?;
    r.word().ok()?;
    r.string().ok()?;
    r.string().ok()?;
    r.bit().ok()?;
    r.string().ok()?;
    r.long().ok()?;
    r.bytes(24).ok()?;
    (r.pos() == end).then_some(ServerData { playernum, maxclients, max_edicts })
}

/// Decodes the `svc_deltatable` run at `p`; returns the client tables and where the run ends.
fn read_tables(blob: &Blob, p: usize, c: &mut Counts, bad: &mut Counts) -> (ClientTables, usize) {
    let mut r = BitReader::with_bits(&blob.data, blob.end);
    r.seek(p).unwrap();
    let mut ct = ClientTables::default();
    loop {
        let at = r.pos();
        if r.bits_left() < 8 || r.byte().unwrap() != SVC_DELTATABLE {
            r.seek(at).unwrap();
            break;
        }
        match read_table_field(&mut r) {
            Ok(f) => {
                let mut w = BitWriter::new(64);
                write_wire_field(&mut w, &f);
                if same(w, &blob.data, at + 8, r.pos()) {
                    c.add("svc_deltatable fields re-encoded bit for bit");
                } else {
                    bad.add("svc_deltatable re-encode differs");
                }
                ct.apply(&f);
            }
            Err(e) => {
                bad.add(format!("svc_deltatable: {e:?}"));
                break;
            }
        }
    }
    (ct, r.pos())
}

/// A validated `svc_spawnbaseline`: parsed with strictly increasing entity numbers, ending inside
/// the data, re-encoded bit for bit.
fn try_baselines(blob: &Blob, p: usize, t: &Tables, cl: &mut Client) -> Option<(snapshot::Baselines, usize)> {
    let mut r = BitReader::with_bits(&blob.data, blob.end);
    r.seek(p).ok()?;
    (r.byte().ok()? == snapshot::SVC_SPAWNBASELINE).then_some(())?;
    // The world comes first: entity 0, alive.
    (r.ubits(15).ok()? == 0).then_some(())?;
    r.seek(p + 8).ok()?;
    let b = cl.read_baselines(&mut r, t).ok()?;
    if b.entities.len() < 2 || b.entities.windows(2).any(|w| w[0].0 >= w[1].0) || b.entities[0].0 != 0 {
        return None;
    }
    let end = r.pos();
    let mut w = BitWriter::new(1 << 17);
    snapshot::write_baselines_msg(&mut w, t, &b);
    same(w, &blob.data, p + 8, end).then_some((b, end))
}

struct Session {
    rx: [Netchan; 2],
    sd: Option<ServerData>,
    client: Option<Client>,
    /// The sequence each frame slot was parsed for, if it was.
    known: Vec<Option<i32>>,
    /// The sequence of the previous client packet (the first one "skips" from 0).
    last_seq_c2s: Option<u32>,
    /// The last decoded `svc_time`.
    last_time: Option<f64>,
}

#[derive(Default)]
struct Conn {
    pending: Option<Negotiated>,
    session: Option<Session>,
    split: Reassembler,
}

struct Ctx {
    tables: Tables,
    description: (Vec<u8>, usize),
    spy_movevars: Option<Vec<u8>>,
    capture_cmds: HashMap<Vec<u8>, u64>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().expect("capture path");
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let lst = std::fs::read(opt("--delta-lst").expect("--delta-lst <path>")).expect("read delta.lst");
    let tables = Tables::from_delta_lst(&lst).expect("delta.lst");
    let mut w = BitWriter::new(1 << 16);
    tables.write_description(&mut w);
    let description = (w.data()[..w.bytes_written()].to_vec(), w.pos());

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

    let mut cx = Ctx { tables, description, spy_movevars, capture_cmds: HashMap::new() };
    let mut c = Counts::default();
    let mut m = Counts::default(); // measured, not required
    let mut bad = Counts::default();
    let mut conns: BTreeMap<u32, Conn> = BTreeMap::new();

    for r in &records {
        if r.kind != Kind::Binary {
            continue;
        }
        let conn = conns.entry(r.conn).or_default();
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
                        c.add("sessions");
                        conn.session = Some(Session { rx, sd: None, client: None, known: vec![None; 64], last_seq_c2s: None, last_time: None });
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
        let mut blobs = Vec::new();
        if let Some(msg) = &a.message {
            let blob = Blob { data: msg.data.clone(), start: msg.start_bit, end: msg.end_bit };
            if di == 0 {
                client_message(&blob, a.dropped, s, &mut cx, &mut c, &mut m, &mut bad);
                s.last_seq_c2s = Some(a.header.sequence());
            } else if reliable || a.header.has_fragments() {
                find_frame(&blob, s, &cx, &mut c, &mut m, &mut bad);
                blobs.push(blob);
            } else {
                server_frame(&blob, blob.start, s, &cx, &mut c, &mut m, &mut bad);
            }
        }
        if di == 1 {
            while let Some(Ok(asm)) = s.rx[1].copy_normal_fragments() {
                let n = asm.data.len() * 8;
                blobs.push(Blob { data: asm.data, start: 0, end: n });
            }
            for b in &blobs {
                sign_on(b, s, &cx, &mut c, &mut bad);
            }
        } else {
            while s.rx[0].copy_normal_fragments().is_some() {}
        }
    }

    // The spy's commands against the capture's.
    if !spy_calls.is_empty() {
        let mut per: BTreeMap<i32, (u64, u64)> = BTreeMap::new();
        for call in &spy_calls {
            let e = per.entry(call.player_index).or_default();
            e.0 += 1;
            if cx.capture_cmds.contains_key(&call.before.cmd) {
                e.1 += 1;
            }
        }
        // For commands not found: the fields that differ from the nearest decoded command.
        let ut = &cx.tables[TableId::UserCmd];
        let mut keys: Vec<&Vec<u8>> = cx.capture_cmds.keys().collect();
        keys.sort();
        let msec_at = layout(StructId::UserCmd).member("msec").unwrap().offset;
        for call in spy_calls.iter().filter(|c| !cx.capture_cmds.contains_key(&c.before.cmd)) {
            // sv_pmove.c:911-920 runs a command over 50 ms as two halves (the second without impulse).
            let half = call.before.cmd[msec_at] as usize;
            let split = (half * 2..=half * 2 + 1).any(|full| {
                let mut k = call.before.cmd.clone();
                k[msec_at] = full as u8;
                let imp = layout(StructId::UserCmd).member("impulse").unwrap().offset;
                full > 50 && full < 256 && (cx.capture_cmds.contains_key(&k) || keys.iter().any(|c| {
                    let mut c2 = (*c).clone();
                    c2[imp] = 0;
                    c2 == k
                }))
            });
            if split {
                m.add("spy commands not found: a half of a decoded command over 50 ms (sv_pmove.c:911-920)");
                continue;
            }
            if half == 0 {
                // sv_client.c:3398-3406 zeroes msec, moves and buttons of a paused or frozen player.
                m.add("spy commands not found: msec 0 (paused or frozen player, sv_client.c:3398-3406)");
                continue;
            }
            let diff = |k: &Vec<u8>| -> Vec<&'static str> {
                ut.fields.iter().filter(|f| k[f.offset..f.offset + f.size.min(4)] != call.before.cmd[f.offset..f.offset + f.size.min(4)]).map(|f| f.name).collect()
            };
            let best = keys.iter().map(|k| diff(k)).min_by_key(|d| d.len());
            match best {
                Some(d) if !d.is_empty() && d.len() <= 2 => m.add(format!("spy commands not found: nearest decoded command differs in {}", d.join(", "))),
                Some(d) if d.is_empty() => m.add("spy commands not found: equal in every field, differ outside them"),
                _ => m.add("spy commands not found: no decoded command within 2 fields"),
            }
        }
        for (p, (n, found)) in per {
            m.addn(format!("spy PM_Move commands of player {p}"), n);
            m.addn(format!("spy PM_Move commands of player {p} found byte for byte among the capture's decoded commands"), found);
        }
    }

    println!("records: {}", records.len());
    for (k, v) in &c.0 {
        println!("  {k}: {v}");
    }
    println!("measured (not required to match):");
    for (k, v) in &m.0 {
        println!("  {k}: {v}");
    }
    if bad.0.is_empty() {
        println!("mismatches: none");
    } else {
        println!("MISMATCHES:");
        for (k, v) in &bad.0 {
            println!("  {k}: {v}");
        }
        std::process::exit(1);
    }
}

/// Server reliable data: delta tables, movevars, baselines.
fn sign_on(blob: &Blob, s: &mut Session, cx: &Ctx, c: &mut Counts, bad: &mut Counts) {
    let (pat, bits) = (&cx.description.0, cx.description.1);
    for p in find_bits(blob, pat, bits) {
        c.add("svc_deltatable runs found (the server's delta.lst, bit for bit)");
        // svc_serverdata must end exactly here.
        let lo = p.saturating_sub(8 * 2048).max(blob.start);
        let sd = (lo..p).rev().find_map(|q| parse_serverdata(&blob.data, q, p));
        match sd {
            Some(sd) => {
                c.add("svc_serverdata parsed, ending where the tables start");
                s.sd = Some(sd);
            }
            None => bad.add("no svc_serverdata before the delta tables"),
        }
        let (mut ct, end) = read_tables(blob, p, c, bad);
        if TableId::ALL.iter().all(|&id| ct.tables[id].fields == cx.tables[id].fields) {
            c.add("client tables equal the server's");
        } else {
            bad.add("client tables differ from the server's");
        }
        ct.init_client();
        // svc_deltamovevars from zeros follows.
        let mut r = BitReader::with_bits(&blob.data, blob.end);
        r.seek(end).unwrap();
        if r.byte().ok() != Some(codec::SVC_DELTAMOVEVARS) {
            bad.add("no svc_deltamovevars after the tables");
            continue;
        }
        let zero = vec![0; layout(StructId::MoveVars).size];
        let mut mv = Vec::new();
        match codec::read_movevars(&mut r, &ct.tables, &zero, &mut mv) {
            Ok(sent) => {
                let mut w = BitWriter::new(1024);
                codec::write_sent(&mut w, &ct.tables[TableId::MoveVars], &sent);
                if same(w, &blob.data, end + 8, r.pos()) {
                    c.add("svc_deltamovevars decoded and re-encoded bit for bit");
                } else {
                    bad.add("svc_deltamovevars re-encode differs");
                }
                if let Some(smv) = &cx.spy_movevars {
                    let mut w = BitWriter::new(1024);
                    let wrote = codec::write_movevars(&mut w, &cx.tables, &mut NoEncoder, &zero, smv).unwrap();
                    if wrote && same(w, &blob.data, end, r.pos()) {
                        c.add("svc_deltamovevars equals the server's movevars (spy) encoded from zeros");
                    } else {
                        bad.add("svc_deltamovevars differs from the server's movevars (spy) encoded");
                    }
                }
            }
            Err(e) => bad.add(format!("svc_deltamovevars: {e}")),
        }
    }
    // Baselines, once the server data is known.
    let Some(sd) = s.sd else { return };
    if s.client.is_some() {
        return;
    }
    let mut r = BitReader::with_bits(&blob.data, blob.end);
    let new_client = || Client::new(sd.maxclients as i32, sd.max_edicts as i32);
    let mut scratch = new_client();
    let mut best: Option<(usize, usize)> = None;
    for p in blob.start..blob.end.saturating_sub(8) {
        r.seek(p).unwrap();
        if r.byte().unwrap() != snapshot::SVC_SPAWNBASELINE {
            continue;
        }
        if let Some((b, _)) = try_baselines(blob, p, &cx.tables, &mut scratch) {
            if best.map_or(true, |(_, n)| b.entities.len() > n) {
                best = Some((p, b.entities.len()));
            }
        }
    }
    if let Some((p, _)) = best {
        // Again on a fresh client, so no state from rejected candidates remains.
        let mut cl = new_client();
        let (b, _) = try_baselines(blob, p, &cx.tables, &mut cl).expect("found before");
        c.add("svc_spawnbaseline found, decoded and re-encoded bit for bit");
        c.addn("baseline entities", b.entities.len() as u64);
        c.addn("instanced baselines", b.instanced.len() as u64);
        s.client = Some(cl);
    }
}

/// A client packet: `clc_nop`, `clc_stringcmd`, `clc_delta`, `clc_move`; the walk stops at anything else.
fn client_message(blob: &Blob, dropped: i32, s: &mut Session, cx: &mut Ctx, c: &mut Counts, m: &mut Counts, bad: &mut Counts) {
    let t = &cx.tables;
    let mut r = BitReader::with_bits(&blob.data, blob.end);
    r.seek(blob.start).unwrap();
    while r.bits_left() >= 8 {
        match r.byte().unwrap() {
            1 => {}
            3 => {
                if r.string().is_err() {
                    break;
                }
            }
            4 => {
                if r.byte().is_err() {
                    break;
                }
            }
            2 => {
                let Ok(hdr) = r.bytes(4) else { break };
                let (numbackup, newcmds) = (hdr[2] as usize, hdr[3] as usize);
                c.add("clc_move messages");
                if s.last_seq_c2s.is_some() {
                    let k = if newcmds as i32 == dropped + 1 { "clc_move newcmds == sequence gap + 1" } else { "clc_move newcmds != sequence gap + 1" };
                    m.add(k);
                }
                let zero = vec![0; layout(StructId::UserCmd).size];
                let mut from = zero.clone();
                for i in 0..numbackup + newcmds {
                    let a = r.pos();
                    let mut to = Vec::new();
                    match codec::read_usercmd(&mut r, t, &from, &mut to) {
                        Ok(sent) => {
                            let mut w = BitWriter::new(256);
                            codec::write_sent(&mut w, &t[TableId::UserCmd], &sent);
                            if same(w, &blob.data, a, r.pos()) {
                                c.add("usercmds decoded and re-encoded bit for bit");
                            } else {
                                bad.add("usercmd re-encode differs");
                            }
                            let mut w = BitWriter::new(256);
                            codec::write_usercmd(&mut w, t, &mut NoEncoder, &from, &to).unwrap();
                            m.add(if same(w, &blob.data, a, r.pos()) { "usercmds re-encoded from decoded values: same bits" } else { "usercmds re-encoded from decoded values: different bits" });
                            if i >= numbackup {
                                *cx.capture_cmds.entry(to.clone()).or_default() += 1;
                                c.add("new usercmds");
                            }
                            from = to;
                        }
                        Err(e) => {
                            bad.add(format!("usercmd: {e}"));
                            return;
                        }
                    }
                }
            }
            _ => {
                c.add("c>s walks stopped at another clc command");
                return;
            }
        }
    }
}

fn merge(into: &mut Counts, from: Counts) {
    for (k, v) in from.0 {
        into.addn(k, v);
    }
}

/// A server packet with reliable data or fragments: the frame follows the reliable part, which is
/// not walked here (message interpretation is `csrs-msg`'s). It is found by a validated search: a
/// `svc_time` later than the last one (by less than 2 s), then a frame that decodes and
/// re-encodes bit for bit. Each candidate runs on a copy of the client state.
fn find_frame(blob: &Blob, s: &mut Session, cx: &Ctx, c: &mut Counts, m: &mut Counts, bad: &mut Counts) {
    if s.client.is_none() {
        c.add("s>c packets with reliable data before the baselines");
        return;
    }
    let mut r = BitReader::with_bits(&blob.data, blob.end);
    let mut chained = false;
    for p in blob.start..blob.end.saturating_sub(40) {
        r.seek(p).unwrap();
        if r.byte().unwrap() != 7 {
            continue;
        }
        let t = r.float().unwrap() as f64;
        let plausible = match s.last_time {
            Some(l) => t > l && t < l + 2.0,
            None => t > 0.0 && t < 1e7,
        };
        if !plausible {
            continue;
        }
        let saved = (s.client.clone(), s.known.clone(), s.last_time);
        let (mut c2, mut m2, mut b2) = (Counts::default(), Counts::default(), Counts::default());
        if server_frame(blob, p, s, cx, &mut c2, &mut m2, &mut b2) && b2.0.is_empty() {
            merge(c, c2);
            merge(m, m2);
            c.add("s>c frames found after reliable data (validated search)");
            return;
        }
        chained |= c2.0.keys().any(|k| k.contains("not decoded here"));
        (s.client, s.known, s.last_time) = saved;
    }
    let _ = bad;
    // The client overwrote this slot with a frame we could not follow.
    s.known[s.rx[1].incoming_sequence as usize & 63] = None;
    c.add(if chained {
        "s>c packets with reliable data: frame deltas from a frame not decoded here (skipped)"
    } else {
        "s>c packets with reliable data: no frame found"
    });
}

/// A frame at bit `start`: `svc_time`, optional `svc_choke`/`svc_setangle`/`svc_addangle`,
/// `svc_clientdata`, packet entities. Returns whether it was decoded.
fn server_frame(blob: &Blob, start: usize, s: &mut Session, cx: &Ctx, c: &mut Counts, m: &mut Counts, bad: &mut Counts) -> bool {
    let (Some(sd), Some(cl)) = (s.sd, s.client.as_mut()) else {
        c.add("s>c frames before the baselines (not decoded)");
        return false;
    };
    let t = &cx.tables;
    let seq = s.rx[1].incoming_sequence as i32;
    let slot = seq as usize & 63;
    s.known[slot] = None;
    let mut r = BitReader::with_bits(&blob.data, blob.end);
    r.seek(start).unwrap();
    if start == blob.end {
        c.add("s>c packets without a message");
        return false;
    }
    if r.byte().ok() != Some(7) {
        c.add("s>c unreliable packets not starting with svc_time");
        return false;
    }
    let time = r.float().unwrap() as f64;
    loop {
        let at = r.pos();
        match r.byte() {
            Ok(42) => {}
            Ok(10) => drop(r.read_bits(48)),
            Ok(38) => drop(r.read_bits(16)),
            Ok(15) => break,
            _ => {
                r.seek(at).unwrap();
                bad.add("no svc_clientdata after svc_time");
                return false;
            }
        }
    }
    cl.incoming_sequence = seq;
    let a = r.pos();
    let cd = match cl.read_clientdata(&mut r, t, time) {
        Ok(x) => x,
        Err(e) => {
            bad.add(format!("svc_clientdata: {e}"));
            return false;
        }
    };
    let mut w = BitWriter::new(4096);
    snapshot::write_clientdata_msg(&mut w, t, &cd);
    if same(w, &blob.data, a, r.pos()) {
        c.add("svc_clientdata decoded and re-encoded bit for bit");
    } else {
        bad.add("svc_clientdata re-encode differs");
    }
    c.addn("weapon_data updates", cd.weapons.len() as u64);
    if cd.clientdata.is_none() {
        c.add("svc_clientdata with no change");
    }

    let at = r.pos();
    let cmd = r.byte().unwrap_or(0);
    if cmd != snapshot::SVC_PACKETENTITIES && cmd != snapshot::SVC_DELTAPACKETENTITIES {
        bad.add("no packet entities after svc_clientdata");
        return false;
    }
    let delta = cmd == snapshot::SVC_DELTAPACKETENTITIES;
    let mut old_frame = None;
    if delta {
        // Only from a frame decoded here: frames that came with reliable data were not walked.
        let mut peek = r.clone();
        peek.ubits(11).unwrap();
        let old = peek.byte().unwrap() as i32;
        let oslot = old as usize & 63;
        match s.known[oslot] {
            Some(q) if q & 0xff == old => old_frame = Some(cl.frame_entities(&cl.frames[oslot])),
            _ => {
                c.add("s>c frames delta from a frame not decoded here (skipped)");
                return false;
            }
        }
    }
    let b = r.pos();
    let pe = match cl.read_packet_entities(&mut r, t, delta, time) {
        Ok(x) => x,
        Err(e) => {
            bad.add(format!("packet entities: {e}"));
            return false;
        }
    };
    let mut w = BitWriter::new(1 << 16);
    snapshot::write_packet_entities_msg(&mut w, t, &pe);
    if same(w, &blob.data, b, r.pos()) {
        c.add(if delta { "svc_deltapacketentities decoded and re-encoded bit for bit" } else { "svc_packetentities decoded and re-encoded bit for bit" });
    } else {
        bad.add("packet entities re-encode differs");
    }
    if !pe.applied {
        c.add("packet entities flushed (CL_ValidateDeltaPacket)");
        s.last_time = Some(time);
        return true;
    }
    s.known[slot] = Some(seq);
    s.last_time = Some(time);
    c.addn("entity updates", pe.updates.len() as u64);
    let next = r.pos();

    // Measured: the server's baseline choice and a value re-encode, on the reconstructed frame.
    let to = cl.frame_entities(cl.frame());
    let mut enc = ReGame::new(sd.playernum as i32);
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
    let old: Vec<Vec<u8>> = old_frame.unwrap_or_default();
    for (n, u) in &pe.updates {
        let EntityUpdate::Delta { baseline, .. } = u else { continue };
        if old.iter().any(|s| i32::from_le_bytes(s[4..8].try_into().unwrap()) == *n) {
            continue;
        }
        let Some(idx) = to.iter().position(|s| i32::from_le_bytes(s[4..8].try_into().unwrap()) == *n) else { continue };
        let player = *n >= 1 && *n <= sd.maxclients as i32;
        let (_, off) = snapshot::find_best_baseline(t, &mut enc, idx, baselines(*n), &to, player, time).unwrap();
        m.add(if off == baseline.unwrap_or(0) { "new entities: recomputed baseline offset agrees" } else { "new entities: recomputed baseline offset differs" });
    }
    // Per entity in both frames: the fields we would send against the fields the server sent.
    let num = |s: &Vec<u8>| i32::from_le_bytes(s[4..8].try_into().unwrap());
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
        let active = codec::active_fields(t, id, &mut enc, o, new);
        let ours: Vec<usize> = t[id].fields.iter().enumerate().filter(|(i, f)| active[*i] && !csrs_delta::field::equal(f, o, new)).map(|(i, _)| i).collect();
        if ours == captured {
            m.add("entities in both frames: our changed fields equal the server's");
        } else if ours.iter().all(|i| captured.contains(i)) {
            m.add("entities in both frames: our changed fields a strict subset of the server's");
            for i in captured.iter().filter(|i| !ours.contains(i)) {
                m.add(format!("  fields the server sent and we would not: {}", t[id].fields[*i].name));
            }
        } else {
            m.add("entities in both frames: our changed fields include ones the server did not send");
            for i in ours.iter().filter(|i| !captured.contains(i)) {
                m.add(format!("  fields we would send and the server did not: {}", t[id].fields[*i].name));
            }
        }
    }
    let mut w = BitWriter::new(1 << 16);
    let from = delta.then(|| (pe.delta_from.unwrap(), &old[..]));
    snapshot::emit_packet_entities(&mut w, t, &mut enc, from, &to, &sx).unwrap();
    m.add(if same(w, &blob.data, at, next) { "frames re-encoded from reconstructed values: same bits" } else { "frames re-encoded from reconstructed values: different bits" });
    true
}
