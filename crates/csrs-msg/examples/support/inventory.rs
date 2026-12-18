// SPDX-License-Identifier: GPL-3.0-or-later
//! `verify_capture --inventory <out.jsonl> [--server-frames <frames.bin>]` (S4 6c, after D28): every entity update and
//! every client command whose re-encode from reconstructed values differs from the capture, one JSON object per line.
//!
//! For each one: the field mask the sender used and ours, the reference state the delta is read against, and for every
//! field the two masks disagree on: the wire value sent, the wire value of the reference, the decoded values, and the
//! field's width. A frame is *explained* when its bit difference is exactly the width of the fields only the sender
//! sent, every value it sent equals the value we reconstruct, and every such extra field repeats the reference's wire
//! value. That establishes redundancy on the wire; it cannot say why the sender sent the field.
//!
//! With `--server-frames` (written by `csrs-server --frame-dump`), the server's own stored states, before
//! quantization, answer that: each extra field is classified by the authoritative values, the client's reference is
//! checked against the server's (a wrong reference or baseline shows here), and every field of every entity in every
//! frame is checked to decode to the quantized authoritative value (the semantic check).
//!
//! Client commands come from the unmodified client, whose values before quantization are not available. Each command
//! is sent several times (new, then as a backup in later packets): every copy of one command number is compared.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;

use csrs_bitio::BitWriter;
use csrs_delta::codec::{self, EntityUpdate, Sent};
use csrs_delta::field::{self, Raw};
use csrs_delta::table::{Field, TableId, Tables, DT_ANGLE, DT_FLOAT, DT_SIGNED, DT_STRING, DT_TIMEWINDOW_8, DT_TIMEWINDOW_BIG};
use csrs_delta::Encoder;

/// One frame from `csrs-server --frame-dump`.
pub struct ServerFrame {
    pub time: f64,
    pub delta_sequence: i32,
    pub entities: Vec<Vec<u8>>,
}

/// Reads a frame dump: (client, sequence) to the frame.
pub fn read_server_frames(b: &[u8]) -> HashMap<(u8, u32), ServerFrame> {
    assert!(b.len() >= 12 && &b[..8] == b"CSRSFRM\0", "not a frame dump");
    assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()), 1, "frame dump version");
    let mut at = 12;
    let mut out = HashMap::new();
    let take = |at: &mut usize, n: usize| -> Option<&[u8]> {
        let s = b.get(*at..*at + n)?;
        *at += n;
        Some(s)
    };
    // A dump cut by the stop signal ends mid-frame: the frames before it are kept.
    while let Some(head) = take(&mut at, 1 + 4 + 8 + 4 + 2) {
        let client = head[0];
        let sequence = u32::from_le_bytes(head[1..5].try_into().unwrap());
        let time = f64::from_le_bytes(head[5..13].try_into().unwrap());
        let delta_sequence = i32::from_le_bytes(head[13..17].try_into().unwrap());
        let count = u16::from_le_bytes(head[17..19].try_into().unwrap());
        let mut entities = Vec::new();
        for _ in 0..count {
            let Some(l) = take(&mut at, 2) else { return out };
            let l = u16::from_le_bytes(l.try_into().unwrap()) as usize;
            let Some(e) = take(&mut at, l) else { return out };
            entities.push(e.to_vec());
        }
        out.insert((client, sequence), ServerFrame { time, delta_sequence, entities });
    }
    out
}

fn num(s: &[u8]) -> i32 {
    i32::from_le_bytes(s[4..8].try_into().unwrap())
}

fn q(s: &str) -> String {
    let mut o = String::from("\"");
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

fn kind(f: &Field) -> &'static str {
    match f.flags {
        x if x & DT_ANGLE != 0 => "angle",
        x if x & DT_FLOAT != 0 => "float",
        x if x & DT_TIMEWINDOW_8 != 0 => "timewindow_8",
        x if x & DT_TIMEWINDOW_BIG != 0 => "timewindow_big",
        x if x & DT_STRING != 0 => "string",
        _ => "integer",
    }
}

/// The value in a state image, as JSON: floats as numbers (non-finite as strings), integers by size and sign.
fn value(f: &Field, b: &[u8]) -> String {
    let o = f.offset;
    if f.flags & (DT_ANGLE | DT_FLOAT | DT_TIMEWINDOW_8 | DT_TIMEWINDOW_BIG) != 0 {
        let v = f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        return if v.is_finite() { format!("{v:?}") } else { q(&format!("{v}")) };
    }
    if f.flags & DT_STRING != 0 {
        let end = b[o..].iter().position(|&c| c == 0).map_or(b.len(), |p| o + p);
        return q(&String::from_utf8_lossy(&b[o..end]));
    }
    let n = f.size.min(4);
    let mut x = [0u8; 4];
    x[..n].copy_from_slice(&b[o..o + n]);
    let u = u32::from_le_bytes(x);
    if f.flags & DT_SIGNED != 0 {
        let sh = 32 - 8 * n as u32;
        format!("{}", ((u << sh) as i32) >> sh)
    } else {
        format!("{u}")
    }
}

/// The field's bytes in a state image, as hex (the raw pattern `Delta_CompareField` compares for floats).
fn pattern(f: &Field, b: &[u8]) -> String {
    let n = if f.flags & DT_STRING != 0 { 0 } else { f.size.min(4) };
    q(&b[f.offset..f.offset + n].iter().rev().map(|x| format!("{x:02x}")).collect::<String>())
}

fn wire(r: &Raw) -> String {
    match r {
        Raw::U(u) => format!("{u}"),
        Raw::S(s) => format!("{s}"),
        Raw::Str { bytes, .. } => q(&String::from_utf8_lossy(bytes)),
        Raw::Nothing => "null".into(),
    }
}

fn width(f: &Field, r: &Raw) -> i64 {
    let mut w = BitWriter::new(1 << 16);
    field::write_raw(&mut w, f, r);
    w.pos() as i64
}

#[derive(Default)]
pub struct Inventory {
    out: Option<std::io::BufWriter<std::fs::File>>,
    server: Option<HashMap<(u8, u32), ServerFrame>>,
    pub counts: BTreeMap<String, u64>,
    /// Every decoded copy of each client command, by connection and command number (command numbers are per
    /// netchan: in a capture of several clients they repeat across connections).
    cmd_copies: HashMap<(u32, u32), Vec<Vec<u8>>>,
    /// The commands whose re-encode differed (each copy).
    cmd_differing: Vec<(u32, u32)>,
    /// The capture connection of the record being read (`verify_capture` sets it).
    pub conn: u32,
}

/// A frame as `verify_capture` reconstructed it.
pub struct FrameIn<'a> {
    pub tables: &'a Tables,
    pub sequence: u32,
    pub playernum: u8,
    pub maxclients: i32,
    pub time: f64,
    pub delta_from: Option<u8>,
    pub updates: &'a [(i32, EntityUpdate)],
    pub old: &'a [Vec<u8>],
    pub to: &'a [Vec<u8>],
    pub baseline: &'a dyn Fn(i32) -> Vec<u8>,
    pub captured_bits: usize,
    pub ours_bits: usize,
    pub equal: bool,
}

impl Inventory {
    pub fn new(out: Option<&str>, server: Option<&str>) -> Inventory {
        Inventory {
            out: out.map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("create --inventory file"))),
            server: server.map(|p| read_server_frames(&std::fs::read(p).expect("read --server-frames"))),
            ..Inventory::default()
        }
    }

    fn add(&mut self, k: impl Into<String>) {
        *self.counts.entry(k.into()).or_default() += 1;
    }

    fn line(&mut self, s: String) {
        if let Some(o) = self.out.as_mut() {
            writeln!(o, "{s}").expect("write --inventory");
        }
    }

    fn table_of(s: &[u8], maxclients: i32) -> TableId {
        let n = num(s);
        let et = i32::from_le_bytes(s[0..4].try_into().unwrap());
        codec::entity_table(et, if n >= 1 && n <= maxclients { codec::DeltaType::Player } else { codec::DeltaType::Entity })
    }

    /// One reconstructed `svc_(delta)packetentities`.
    pub fn frame(&mut self, f: &FrameIn, enc: &mut dyn Encoder) {
        let t = f.tables;
        let srv = self.server.as_ref().and_then(|m| m.get(&(f.playernum, f.sequence))).map(|s| (s.time, s.delta_sequence, s.entities.clone()));
        // `delta_sequence` is the client's `clc_delta` byte: the reference is the newest earlier frame with that low
        // byte (within the 64-frame backup, as the server's own lookup is).
        let srv_old = match (&srv, &self.server) {
            (Some((_, ds, _)), Some(m)) if *ds >= 0 => {
                let back = f.sequence.wrapping_sub(*ds as u32) & 0xff;
                let back = if back == 0 { 256 } else { back };
                m.get(&(f.playernum, f.sequence.wrapping_sub(back))).map(|s| (s.time, s.entities.clone()))
            }
            _ => None,
        };
        if srv.as_ref().is_some_and(|s| s.1 >= 0) {
            self.add(if srv_old.is_some() { "server frames: reference frame found in the dump" } else { "server frames: reference frame missing from the dump" });
        }
        if self.server.is_some() {
            self.add(if srv.is_some() { "server frames: captured frame found in the dump" } else { "server frames: captured frame missing from the dump" });
        }
        // The semantic check: every field of every entity decodes to the quantized authoritative value.
        if let Some((st, ds, se)) = &srv {
            if (*ds >= 0) != f.delta_from.is_some() || f.delta_from.is_some_and(|d| d != *ds as u8) {
                self.add("server frames: delta_from differs from the server's delta_sequence");
            }
            let a: Vec<i32> = f.to.iter().map(|s| num(s)).collect();
            let b: Vec<i32> = se.iter().map(|s| num(s)).collect();
            self.add(if a == b { "semantic: entity set equals the server's" } else { "semantic: entity set differs from the server's" });
            for c in f.to {
                let Some(s) = se.iter().find(|s| num(s) == num(c)) else { continue };
                let id = Self::table_of(s, f.maxclients);
                let differing: Vec<&str> =
                    t[id].fields.iter().filter(|fl| field::encode(fl, c, f.time).as_read(fl.bits) != field::encode(fl, s, *st).as_read(fl.bits)).map(|fl| fl.name).collect();
                let fields = t[id].fields.len() as u64;
                *self.counts.entry("semantic: fields equal to the quantized authoritative value".into()).or_default() += fields - differing.len() as u64;
                if !differing.is_empty() {
                    *self.counts.entry("semantic: fields differing from the quantized authoritative value".into()).or_default() += differing.len() as u64;
                    let line = format!(
                        "{{\"kind\":\"semantic\",\"sequence\":{},\"entity\":{},\"fields\":[{}]}}",
                        f.sequence,
                        num(c),
                        differing.iter().map(|n| q(n)).collect::<Vec<_>>().join(",")
                    );
                    self.line(line);
                }
            }
        }
        let mut extra_bits = 0i64;
        let mut cases = 0;
        let mut all_values = true;
        let mut all_redundant = true;
        let mut any_missing = false;
        for (n, u) in f.updates {
            let EntityUpdate::Delta { baseline, table: Some(id), sent, .. } = u else { continue };
            let Some(new) = f.to.iter().find(|s| num(s) == *n) else { continue };
            let in_old = f.old.iter().find(|s| num(s) == *n);
            let (reference, refstate) = match (baseline, in_old) {
                (None, Some(o)) => ("old frame", o.clone()),
                (None, None) | (Some(0), _) => ("baseline", (f.baseline)(*n)),
                // A positive offset: the state that many slots earlier in this frame (`MSG_ReadDeltaEntity`'s `from`;
                // csrs-delta `snapshot.rs:12-14`), already decoded when this one is read.
                (Some(k), _) if *k > 0 && f.to.iter().position(|s| num(s) == *n).is_some_and(|p| p >= *k as usize) => {
                    let p = f.to.iter().position(|s| num(s) == *n).unwrap();
                    ("baseline offset", f.to[p - *k as usize].clone())
                }
                (Some(_), _) => {
                    self.add("entities: instanced baseline (reference not reconstructed here; offsets checked apart)");
                    continue;
                }
            };
            let tb = &t[*id];
            let active = codec::active_fields(t, *id, enc, &refstate, new);
            let ours: Vec<usize> = tb.fields.iter().enumerate().filter(|(i, fl)| active[*i] && !field::equal(fl, &refstate, new)).map(|(i, _)| i).collect();
            let captured: Vec<usize> = sent.iter().map(|s| s.index).collect();
            let values_ok = sent.iter().all(|s| field::encode(&tb.fields[s.index], new, f.time).as_read(tb.fields[s.index].bits) == s.raw);
            let srv_new = srv.as_ref().and_then(|(_, _, e)| e.iter().find(|s| num(s) == *n).cloned());
            let srv_ref = if reference == "old frame" { srv_old.as_ref().and_then(|(_, e)| e.iter().find(|s| num(s) == *n).cloned()) } else { None };
            // The client's reference against the server's, quantized: a wrong reference or baseline shows here. Both at
            // the reference frame's own timebase (time-window fields are sent relative to it): the server's stored
            // `sv.time`, and for the client the `svc_time` it got with that frame, the same time as an f32.
            if let Some(sr) = &srv_ref {
                let st = srv_old.as_ref().unwrap().0;
                let ct = st as f32 as f64;
                let differing: Vec<String> = tb
                    .fields
                    .iter()
                    .filter(|fl| field::encode(fl, &refstate, ct).as_read(fl.bits) != field::encode(fl, sr, st).as_read(fl.bits))
                    .map(|fl| format!("{{\"field\":{},\"type\":{},\"client\":{},\"server\":{},\"client_wire\":{},\"server_wire\":{}}}", q(fl.name), q(kind(fl)), value(fl, &refstate), value(fl, sr), wire(&field::encode(fl, &refstate, ct).as_read(fl.bits)), wire(&field::encode(fl, sr, st).as_read(fl.bits))))
                    .collect();
                self.add(if differing.is_empty() { "reference: the client's equals the server's, quantized" } else { "reference: the client's differs from the server's, quantized" });
                if !differing.is_empty() {
                    let line = format!(
                        "{{\"kind\":\"reference\",\"sequence\":{},\"delta_from\":{},\"entity\":{n},\"client_time\":{},\"reference_server_time\":{st},\"sent_mask\":[{}],\"fields\":[{}]}}",
                        f.sequence,
                        f.delta_from.map_or("null".into(), |d| d.to_string()),
                        ct,
                        sent.iter().map(|s| q(tb.fields[s.index].name)).collect::<Vec<_>>().join(","),
                        differing.join(",")
                    );
                    self.line(line);
                }
            }
            if ours == captured && values_ok {
                continue;
            }
            cases += 1;
            all_values &= values_ok;
            let mut fields = Vec::new();
            for (i, fl) in tb.fields.iter().enumerate() {
                let (s_has, o_has) = (captured.contains(&i), ours.contains(&i));
                if s_has == o_has {
                    continue;
                }
                let sent_raw = sent.iter().find(|s| s.index == i).map(|s| s.raw.clone());
                let ref_raw = field::encode(fl, &refstate, f.time).as_read(fl.bits);
                let new_raw = field::encode(fl, new, f.time).as_read(fl.bits);
                let w = width(fl, sent_raw.as_ref().unwrap_or(&new_raw));
                let class: String = if !s_has {
                    any_missing = true;
                    "only ours: a change the sender did not send (lost information)".into()
                } else {
                    extra_bits += w;
                    let redundant = sent_raw.as_ref() == Some(&ref_raw);
                    all_redundant &= redundant;
                    match (redundant, &srv_ref, &srv_new) {
                        (false, _, _) => "only the sender's: its wire value differs from the reference's (not redundant)".into(),
                        (true, Some(sr), Some(sn)) => {
                            let st = srv.as_ref().unwrap().0;
                            let raw_moved = sr[fl.offset..fl.offset + fl.size.min(4)] != sn[fl.offset..fl.offset + fl.size.min(4)];
                            let q_same = field::encode(fl, sr, st).as_read(fl.bits) == field::encode(fl, sn, st).as_read(fl.bits);
                            match (raw_moved, q_same) {
                                (true, true) => "redundant: the authoritative value moved by less than one wire step".into(),
                                (false, _) => "redundant: the authoritative value did not move (sender defect)".into(),
                                (true, false) => "redundant on the wire, but the authoritative values quantize differently (reference mismatch)".into(),
                            }
                        }
                        (true, _, _) => "redundant on the wire: the sent value repeats the reference's (authoritative values not recorded)".into(),
                    }
                };
                self.add(format!("entity fields: {} ({}): {class}", fl.name, kind(fl)));
                let srv_part = match (&srv_ref, &srv_new) {
                    (Some(sr), Some(sn)) => format!(
                        ",\"server_ref\":{},\"server_ref_bits\":{},\"server_new\":{},\"server_new_bits\":{},\"server_ref_wire\":{},\"server_new_wire\":{}",
                        value(fl, sr),
                        pattern(fl, sr),
                        value(fl, sn),
                        pattern(fl, sn),
                        wire(&field::encode(fl, sr, srv.as_ref().unwrap().0).as_read(fl.bits)),
                        wire(&field::encode(fl, sn, srv.as_ref().unwrap().0).as_read(fl.bits))
                    ),
                    _ => String::new(),
                };
                fields.push(format!(
                    "{{\"field\":{},\"type\":{},\"bits\":{},\"multiplier\":{:?},\"width\":{w},\"sent_by\":{},\"wire_sent\":{},\"wire_ref\":{},\"wire_new\":{},\"ref\":{},\"new\":{}{srv_part},\"class\":{}}}",
                    q(fl.name),
                    q(kind(fl)),
                    fl.bits,
                    fl.mul,
                    q(if s_has { "sender only" } else { "ours only" }),
                    sent_raw.as_ref().map_or("null".into(), wire),
                    wire(&ref_raw),
                    wire(&new_raw),
                    value(fl, &refstate),
                    value(fl, new),
                    q(&class)
                ));
            }
            let names = |v: &[usize]| v.iter().map(|&i| q(tb.fields[i].name)).collect::<Vec<_>>().join(",");
            let line = format!(
                "{{\"kind\":\"entity\",\"sequence\":{},\"delta_from\":{},\"entity\":{n},\"table\":{},\"reference\":{},\"sent_mask\":[{}],\"our_mask\":[{}],\"sent_values_reconstruct\":{values_ok},\"fields\":[{}]}}",
                f.sequence,
                f.delta_from.map_or("null".into(), |d| d.to_string()),
                q(&format!("{id:?}")),
                q(reference),
                names(&captured),
                names(&ours),
                fields.join(",")
            );
            self.line(line);
        }
        if f.equal && cases == 0 {
            return;
        }
        let diff = f.captured_bits as i64 - f.ours_bits as i64;
        let explained = !f.equal && diff == extra_bits && all_values && all_redundant && !any_missing && cases > 0;
        self.add(if explained {
            "frames: difference fully explained by redundant fields the sender sent"
        } else if f.equal {
            "frames: same bits although an entity's mask differs (unexpected)"
        } else {
            "frames: difference NOT explained by redundant fields"
        });
        let line = format!(
            "{{\"kind\":\"frame\",\"sequence\":{},\"delta_from\":{},\"captured_bits\":{},\"our_bits\":{},\"difference\":{diff},\"extra_field_bits\":{extra_bits},\"entities_differing\":{cases},\"explained\":{explained}}}",
            f.sequence,
            f.delta_from.map_or("null".into(), |d| d.to_string()),
            f.captured_bits,
            f.ours_bits
        );
        self.line(line);
    }

    /// One client command of a `clc_move`: `number` is its command number (the packet's sequence minus its distance
    /// from the newest command).
    #[allow(clippy::too_many_arguments)]
    pub fn usercmd(&mut self, t: &Tables, sequence: u32, index: usize, number: u32, from: &[u8], to: &[u8], sent: &[Sent], equal: bool) {
        self.cmd_copies.entry((self.conn, number)).or_default().push(to.to_vec());
        if equal {
            return;
        }
        self.cmd_differing.push((self.conn, number));
        let tb = &t[TableId::UserCmd];
        let ours: Vec<usize> = tb.fields.iter().enumerate().filter(|(_, fl)| !field::equal(fl, from, to)).map(|(i, _)| i).collect();
        let captured: Vec<usize> = sent.iter().map(|s| s.index).collect();
        let values_ok = sent.iter().all(|s| field::encode(&tb.fields[s.index], to, 0.0).as_read(tb.fields[s.index].bits) == s.raw);
        let mut fields = Vec::new();
        for (i, fl) in tb.fields.iter().enumerate() {
            let (s_has, o_has) = (captured.contains(&i), ours.contains(&i));
            if s_has == o_has {
                continue;
            }
            let sent_raw = sent.iter().find(|s| s.index == i).map(|s| s.raw.clone());
            let ref_raw = field::encode(fl, from, 0.0).as_read(fl.bits);
            let class = if !s_has {
                "only ours: a change the client did not send"
            } else if sent_raw.as_ref() == Some(&ref_raw) {
                "redundant on the wire: the sent value repeats the previous command's"
            } else {
                "only the client's: its wire value differs from the previous command's"
            };
            self.add(format!("usercmd fields: {} ({}): {class}", fl.name, kind(fl)));
            fields.push(format!(
                "{{\"field\":{},\"type\":{},\"bits\":{},\"multiplier\":{:?},\"sent_by\":{},\"wire_sent\":{},\"wire_from\":{},\"from\":{},\"to\":{},\"from_bits\":{},\"to_bits\":{},\"class\":{}}}",
                q(fl.name),
                q(kind(fl)),
                fl.bits,
                fl.mul,
                q(if s_has { "client only" } else { "ours only" }),
                sent_raw.as_ref().map_or("null".into(), wire),
                wire(&ref_raw),
                value(fl, from),
                value(fl, to),
                pattern(fl, from),
                pattern(fl, to),
                q(class)
            ));
        }
        let names = |v: &[usize]| v.iter().map(|&i| q(tb.fields[i].name)).collect::<Vec<_>>().join(",");
        let line = format!(
            "{{\"kind\":\"usercmd\",\"conn\":{},\"sequence\":{sequence},\"index\":{index},\"command\":{number},\"from\":{},\"sent_mask\":[{}],\"our_mask\":[{}],\"sent_values_reconstruct\":{values_ok},\"fields\":[{}]}}",
            self.conn,
            q(if index == 0 { "null command" } else { "previous command in the packet" }),
            names(&captured),
            names(&ours),
            fields.join(",")
        );
        self.line(line);
    }

    /// After the capture: the copies of each command, and the counts.
    pub fn finish(&mut self) {
        let (mut one, mut more) = (0u64, 0u64);
        let mut varied = Vec::new();
        for (n, copies) in &self.cmd_copies {
            let mut d = copies.clone();
            d.sort();
            d.dedup();
            if d.len() == 1 {
                one += 1;
            } else {
                more += 1;
                varied.push(*n);
            }
        }
        *self.counts.entry("usercmd copies: command numbers whose copies all decode equal".into()).or_default() += one;
        *self.counts.entry("usercmd copies: command numbers whose copies decode differently".into()).or_default() += more;
        let mut differing = self.cmd_differing.clone();
        differing.sort();
        differing.dedup();
        for n in differing {
            let copies = self.cmd_copies.get(&n).map_or(0, |c| c.len());
            let line = format!("{{\"kind\":\"usercmd_copies\",\"conn\":{},\"command\":{},\"copies\":{copies},\"copies_decode_equal\":{}}}", n.0, n.1, !varied.contains(&n));
            self.line(line);
        }
        if let Some(o) = self.out.as_mut() {
            o.flush().expect("flush --inventory");
        }
    }
}
