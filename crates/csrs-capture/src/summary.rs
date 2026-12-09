// SPDX-License-Identifier: GPL-3.0-or-later
//! First look at a capture without any protocol crate: per connection and direction, how many
//! datagrams of each header class, and which connectionless commands were sent.
//!
//! The class comes from the first 32-bit little-endian word of a datagram
//! (`engine/common/net_ws.h:46-48`): -1 out-of-band text command, -2 split packet piece (UDP only),
//! -3 compressed datagram, anything else a sequenced netchan packet.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::format::{Dir, Kind, Record};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Class {
    OutOfBand,
    Split,
    Compressed,
    Netchan,
    Short,
}

pub fn class(d: &[u8]) -> Class {
    match d.get(..4).map(|w| i32::from_le_bytes(w.try_into().unwrap())) {
        None => Class::Short,
        Some(-1) => Class::OutOfBand,
        Some(-2) => Class::Split,
        Some(-3) => Class::Compressed,
        Some(_) => Class::Netchan,
    }
}

/// The command word of an out-of-band datagram (`getchallenge`, `connect`, `challenge`, ...).
pub fn oob_command(d: &[u8]) -> String {
    let text = d.get(4..).unwrap_or_default();
    let word: String = text
        .iter()
        .take_while(|b| b.is_ascii_graphic())
        .take(32)
        .map(|&b| b as char)
        .collect();
    if word.is_empty() {
        format!("<{} bytes, not text>", text.len())
    } else {
        word
    }
}

#[derive(Default)]
struct Stats {
    count: BTreeMap<Class, (u64, u64)>,
    oob: BTreeMap<String, u64>,
    max: usize,
    other: BTreeMap<&'static str, u64>,
    first_us: Option<u64>,
    last_us: u64,
}

pub fn summary(records: &[Record]) -> String {
    let mut per: BTreeMap<(u32, Dir), Stats> = BTreeMap::new();
    let mut peers: BTreeMap<u32, String> = BTreeMap::new();
    for r in records {
        if r.kind == Kind::Open {
            peers.insert(r.conn, String::from_utf8_lossy(&r.data).into_owned());
            continue;
        }
        let s = per.entry((r.conn, r.dir)).or_default();
        s.first_us.get_or_insert(r.t_us);
        s.last_us = s.last_us.max(r.t_us);
        match r.kind {
            Kind::Binary => {
                let c = class(&r.data);
                let e = s.count.entry(c).or_default();
                e.0 += 1;
                e.1 += r.data.len() as u64;
                s.max = s.max.max(r.data.len());
                if c == Class::OutOfBand {
                    *s.oob.entry(oob_command(&r.data)).or_default() += 1;
                }
            }
            Kind::Http => *s.other.entry("http header").or_default() += 1,
            Kind::Text => *s.other.entry("text message").or_default() += 1,
            Kind::Control => *s.other.entry("control frame").or_default() += 1,
            Kind::Error => *s.other.entry("PROTOCOL ERROR").or_default() += 1,
            Kind::Raw => *s.other.entry("raw chunk").or_default() += 1,
            Kind::Close => *s.other.entry("end of stream").or_default() += 1,
            Kind::Open => {}
        }
    }
    let mut o = String::new();
    for ((conn, dir), s) in &per {
        let peer = peers.get(conn).map(String::as_str).unwrap_or("?");
        let span = (s.last_us - s.first_us.unwrap_or(0)) as f64 / 1e6;
        let _ = writeln!(o, "conn {conn} {dir:?} ({peer}), {span:.1} s, largest datagram {} B", s.max);
        for (c, (n, bytes)) in &s.count {
            let _ = writeln!(o, "  {c:?}: {n} datagrams, {bytes} B");
        }
        for (cmd, n) in &s.oob {
            let _ = writeln!(o, "    oob {cmd}: {n}");
        }
        for (k, n) in &s.other {
            let _ = writeln!(o, "  {k}: {n}");
        }
    }
    o
}

/// One line per record: time, connection, direction, kind, length, class, and the first bytes.
pub fn dump(records: &[Record], conn: Option<u32>, limit: usize) -> String {
    let mut o = String::new();
    for r in records.iter().filter(|r| conn.is_none_or(|c| c == r.conn)).take(limit) {
        let arrow = if r.dir == Dir::ToServer { "C>S" } else { "S>C" };
        let what = match r.kind {
            Kind::Binary => match class(&r.data) {
                Class::OutOfBand => format!("oob {:?}", String::from_utf8_lossy(&r.data[4..r.data.len().min(84)])),
                c => format!("{c:?} {}", hex(&r.data[..r.data.len().min(32)])),
            },
            Kind::Http | Kind::Open | Kind::Close | Kind::Error => {
                format!("{:?}", String::from_utf8_lossy(&r.data[..r.data.len().min(120)]))
            }
            _ => hex(&r.data[..r.data.len().min(32)]),
        };
        let _ = writeln!(o, "{:>12.6} c{} {arrow} {:?} {} {what}", r.t_us as f64 / 1e6, r.conn, r.kind, r.data.len());
    }
    o
}

pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}
