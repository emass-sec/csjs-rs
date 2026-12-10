// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks csrs-netchan against a capture of the unmodified client and server (S3 task 3).
//!
//!   cargo run --release -p csrs-netchan --example verify_capture -- private/s3/cap2/capture.cap [--prefix]
//!
//! Per connection and per session (a `connect` / `client_connect` exchange starts one):
//! - the handshake through `cookie::server_negotiate` and `client_check_reply`, and the server's reply
//!   rebuilt by `cookie::server_reply` and compared byte for byte;
//! - every netchan header re-encoded and compared with the captured bytes;
//! - every packet through a receiving channel per direction (the server's for client packets, the
//!   client's for server packets), counting accepts and drops by reason;
//! - every completed fragment buffer: LZSS decompressed, recompressed and compared byte for byte,
//!   or, if it came uncompressed, checked against the engine's rule that compression would not
//!   have made it smaller; and its fragment sizes (all equal but the last).
//!
//! Prints counts only. Exits 1 on any mismatch. Captures stay in `private/`.

use std::collections::BTreeMap;

use csrs_capture::format::{read_all, read_prefix, Dir, Kind};
use csrs_netchan::chan::{Config, Drop, Netchan, Sock};
use csrs_netchan::cookie::{self, ClientEcho, Negotiated};
use csrs_netchan::info::{q_atoi, value_for_key};
use csrs_netchan::packet::{self, Class, Layout};
use csrs_netchan::random::Scripted;
use csrs_netchan::split::Reassembler;

#[derive(Default)]
struct Counts(BTreeMap<String, u64>);

impl Counts {
    fn add(&mut self, k: impl Into<String>) {
        *self.0.entry(k.into()).or_default() += 1;
    }
}

struct Session {
    n: Negotiated,
    rx: [Netchan; 2], // [0]: server receiving client packets, [1]: client receiving server packets
    frag_sizes: [Vec<usize>; 2],
    first_seq: [Option<u32>; 2],
}

#[derive(Default)]
struct Conn {
    pending: Option<Negotiated>,
    session: Option<Session>,
    previous_cookie: Option<u64>,
    sessions: usize,
    split: Reassembler,
}

fn dir_index(d: Dir) -> usize {
    match d {
        Dir::ToServer => 0,
        Dir::ToClient => 1,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().expect("capture path");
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

    let mut c = Counts::default();
    let mut bad = Counts::default();
    let mut conns: BTreeMap<u32, Conn> = BTreeMap::new();

    for r in &records {
        if r.kind != Kind::Binary {
            continue;
        }
        let conn = conns.entry(r.conn).or_default();
        let di = dir_index(r.dir);
        let dname = ["c>s", "s>c"][di];
        let mut d = r.data.clone();
        match packet::classify(&d) {
            Class::OutOfBand => {
                c.add(format!("{dname} out-of-band"));
                let text = String::from_utf8_lossy(&d[4..]).into_owned();
                if r.dir == Dir::ToServer && text.starts_with("connect ") {
                    let protinfo = text.split('"').nth(1).unwrap_or("");
                    match cookie::server_negotiate(protinfo) {
                        Ok(n) => conn.pending = Some(n),
                        Err(e) => bad.add(format!("connect rejected: {}", e.0.trim())),
                    }
                } else if r.dir == Dir::ToClient && text.starts_with("client_connect ") {
                    let Some(n) = conn.pending.take() else {
                        bad.add("client_connect without connect");
                        continue;
                    };
                    let info = &text["client_connect ".len()..];
                    let rebuilt = cookie::server_reply(&n, value_for_key(info, "cheats") == "1", q_atoi(value_for_key(info, "challenge")));
                    if rebuilt.as_bytes() == &d[4..] {
                        c.add("handshake reply rebuilt byte for byte");
                    } else {
                        bad.add("handshake reply differs");
                    }
                    match cookie::client_check_reply(n.cookie.unwrap_or(0), info) {
                        ClientEcho::Accept { use_cookie, cookie: k } if Some(k) == n.cookie || (!use_cookie && n.cookie.is_none()) => {
                            c.add(if use_cookie { "sessions with cookie" } else { "sessions without cookie" });
                            let cfg = |sock| Config {
                                sock,
                                qport: n.qport as u16,
                                use_lzss: true,
                                use_cookie,
                                local: false,
                                sequence_window: csrs_netchan::chan::DEFAULT_SEQUENCE_WINDOW,
                            };
                            let mut rx = [
                                Netchan::setup(cfg(Sock::Server), &mut Scripted::new(&[1])),
                                Netchan::setup(cfg(Sock::Client), &mut Scripted::new(&[])),
                            ];
                            for ch in &mut rx {
                                ch.set_cookie(k);
                            }
                            if let Some(old) = conn.session.take() {
                                conn.previous_cookie = old.n.cookie;
                            }
                            conn.sessions += 1;
                            conn.session = Some(Session { n, rx, frag_sizes: Default::default(), first_seq: [None; 2] });
                        }
                        other => bad.add(format!("client would not accept the reply: {other:?}")),
                    }
                }
                continue;
            }
            Class::Split => {
                c.add(format!("{dname} split piece"));
                match conn.split.push(&d, 1400) {
                    Ok(Some(whole)) => d = whole,
                    Ok(None) => continue,
                    Err(e) => {
                        bad.add(format!("split: {e:?}"));
                        continue;
                    }
                }
            }
            Class::Compressed => {
                bad.add(format!("{dname} compressed (-3) packet"));
                continue;
            }
            Class::Runt | Class::Netchan => {}
        }
        let Some(s) = conn.session.as_mut() else {
            bad.add(format!("{dname} netchan before a handshake"));
            continue;
        };
        c.add(format!("{dname} netchan"));

        // Stateless: the header re-encodes to the same bytes.
        let layout = Layout { cookie: s.n.cookie.is_some(), qport: r.dir == Dir::ToServer };
        let h = packet::parse_header(&d, layout);
        if h.overflowed || h.bits % 8 != 0 {
            bad.add(format!("{dname} short header"));
        } else if packet::encode_header(&h) == d[..h.bits / 8] {
            c.add(format!("{dname} header re-encoded byte for byte"));
        } else {
            bad.add(format!("{dname} header re-encode differs"));
        }
        if h.has_fragments() {
            c.add(format!("{dname} carrying fragments"));
            for f in h.frags.unwrap().iter().flatten() {
                if f.length % 8 != 0 {
                    bad.add("fragment length not whole bytes");
                }
                s.frag_sizes[di].push(f.length as usize / 8);
            }
        }

        // Stateful.
        match s.rx[di].process(&d) {
            Ok(a) => {
                c.add(format!("{dname} accepted"));
                // The first packet of a session "skips" from 0 to its (random) first sequence.
                if a.dropped > 0 && s.first_seq[di].is_some() {
                    c.add(format!("{dname} gaps in sequence"));
                    let k = format!("{dname} sequence numbers skipped in gaps of {}", if a.dropped > 3 { ">3".to_string() } else { a.dropped.to_string() });
                    c.add(k);
                }
                if a.fragment_gap {
                    bad.add(format!("{dname} fragment ids out of step"));
                }
                if s.first_seq[di].is_none() {
                    let seq = a.header.sequence();
                    s.first_seq[di] = Some(seq);
                    let ok = if di == 0 { seq == 1 } else { (1..1 << 27).contains(&seq) };
                    if ok {
                        c.add(format!("{dname} first sequence as expected"));
                    } else {
                        bad.add(format!("{dname} first sequence {seq}"));
                    }
                }
            }
            Err(Drop::CookieMismatch { got }) if Some(got) == conn.previous_cookie => c.add(format!("{dname} dropped: previous session's cookie")),
            Err(e) => bad.add(format!("{dname} dropped: {e:?}")),
        }
        while let Some(res) = s.rx[di].copy_normal_fragments() {
            let sizes = std::mem::take(&mut s.frag_sizes[di]);
            if sizes.len() > 1 && (sizes[..sizes.len() - 1].iter().any(|&x| x != sizes[0]) || sizes[sizes.len() - 1] > sizes[0]) {
                bad.add(format!("{dname} fragment sizes uneven"));
            } else {
                c.add(format!("{dname} fragment buffers with even chunks"));
            }
            match res {
                Err(e) => bad.add(format!("{dname} assemble: {e:?}")),
                Ok(a) => match a.lzss {
                    Some(Ok(())) => {
                        if csrs_lzss::compress(&a.data).as_deref() == Some(&a.raw[..]) {
                            c.add(format!("{dname} LZSS buffers decompressed and recompressed byte for byte"));
                        } else {
                            bad.add(format!("{dname} LZSS recompress differs"));
                        }
                    }
                    Some(Err(e)) => bad.add(format!("{dname} LZSS decompress: {e:?}")),
                    None => {
                        let shrinks = csrs_lzss::compress(&a.data).is_some_and(|z| z.len() < a.data.len());
                        if shrinks {
                            bad.add(format!("{dname} uncompressed buffer that LZSS would shrink"));
                        } else {
                            c.add(format!("{dname} uncompressed buffers (LZSS would not shrink them)"));
                        }
                    }
                },
            }
        }
        if s.rx[di].take_stream(1).is_some() {
            c.add(format!("{dname} file-stream buffers"));
        }
    }

    println!("records: {}", records.len());
    for (k, v) in &c.0 {
        println!("  {k}: {v}");
    }
    let sessions: usize = conns.values().map(|x| x.sessions).sum();
    println!("connections: {}, sessions: {sessions}", conns.len());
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
