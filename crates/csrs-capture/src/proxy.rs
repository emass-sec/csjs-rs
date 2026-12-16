// SPDX-License-Identifier: GPL-3.0-or-later
//! A byte-transparent TCP proxy that records WebSocket traffic.
//!
//! Each accepted connection gets an upstream connection and two threads, one per direction. A
//! thread reads from one socket, writes the same bytes to the other at once, and then gives a
//! copy to that direction's [`Parser`]. The proxy never builds or changes a frame. That keeps the
//! capture an oracle: what the browser and the server saw is exactly what is recorded (minus the
//! TCP segmentation, which WebSocket does not preserve anyway).
//!
//! One writer thread owns the file and flushes after every batch, so a killed proxy loses at
//! most the batch in flight.
//!
//! Simulated latency (S4-R R3): each direction can hold what it reads for a fixed one-way delay
//! before writing it on, in order (a delivery thread per direction). The round trip a client sees
//! is the sum of the two directions' delays plus the real one. Records keep the time the proxy
//! read the bytes, before the delay: a record to the server arrives there one to-server delay
//! later, a record to the client arrives there one to-client delay later.

use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::format::{Dir, Kind, Record, Writer};
use crate::ws::{Event, Parser, Side};

/// Runs until the process is stopped. Every connection to `listen` is forwarded to `upstream`,
/// each direction held for its one-way delay (to the server, to the client; zero: at once).
pub fn run(listen: &str, upstream: &str, out: &Path, delay: [Duration; 2]) -> io::Result<()> {
    serve(TcpListener::bind(listen)?, upstream, out, delay)
}

/// As [`run`], on a listener that is already bound (tests bind port 0).
pub fn serve(listener: TcpListener, upstream: &str, out: &Path, delay: [Duration; 2]) -> io::Result<()> {
    let listen = listener.local_addr()?;
    let file = BufWriter::new(File::create(out)?);
    let (tx, rx) = channel::<Record>();
    let writer = thread::spawn(move || write_records(file, rx));
    let t0 = Instant::now();
    let next = AtomicU32::new(1);
    eprintln!("csrs-capture: {listen} -> {upstream}, writing {}, one-way delay to server {:?}, to client {:?}", out.display(), delay[0], delay[1]);
    for client in listener.incoming() {
        let client = match client {
            Ok(c) => c,
            Err(e) => {
                eprintln!("csrs-capture: accept: {e}");
                continue;
            }
        };
        let conn = next.fetch_add(1, Ordering::Relaxed);
        let peer = client.peer_addr().map(|a| a.to_string()).unwrap_or_default();
        let us = |t0: Instant| t0.elapsed().as_micros() as u64;
        let server = match TcpStream::connect(upstream) {
            Ok(s) => s,
            Err(e) => {
                let _ = tx.send(Record { kind: Kind::Error, dir: Dir::ToServer, conn, t_us: us(t0), data: format!("upstream {upstream}: {e}").into_bytes() });
                let _ = client.shutdown(Shutdown::Both);
                continue;
            }
        };
        let _ = client.set_nodelay(true);
        let _ = server.set_nodelay(true);
        let line = format!("peer {peer} upstream {upstream}");
        eprintln!("csrs-capture: conn {conn}: {line}");
        let _ = tx.send(Record { kind: Kind::Open, dir: Dir::ToServer, conn, t_us: us(t0), data: line.into_bytes() });
        for (dir, from, to, d) in [(Dir::ToServer, client.try_clone()?, server.try_clone()?, delay[0]), (Dir::ToClient, server, client, delay[1])] {
            let tx = tx.clone();
            thread::spawn(move || pump(conn, dir, from, to, tx, t0, d));
        }
    }
    drop(tx);
    writer.join().map_err(|_| io::Error::other("writer thread panicked"))?
}

fn write_records(file: BufWriter<File>, rx: Receiver<Record>) -> io::Result<()> {
    let mut w = Writer::new(file)?;
    while let Ok(r) = rx.recv() {
        w.write(&r)?;
        while let Ok(r) = rx.try_recv() {
            w.write(&r)?;
        }
        w.flush()?;
    }
    w.flush()
}

/// Writes each chunk to `to` once its time comes, in order; returns at the first write error or
/// when the sender is gone and everything is written.
fn deliver(mut to: TcpStream, rx: Receiver<(Instant, Vec<u8>)>) -> Result<(), String> {
    while let Ok((due, bytes)) = rx.recv() {
        thread::sleep(due.saturating_duration_since(Instant::now()));
        to.write_all(&bytes).map_err(|e| format!("write error: {e}"))?;
    }
    Ok(())
}

fn pump(conn: u32, dir: Dir, mut from: TcpStream, mut to: TcpStream, tx: Sender<Record>, t0: Instant, delay: Duration) {
    let side = if dir == Dir::ToServer { Side::Client } else { Side::Server };
    let mut parser = Parser::new(side);
    let mut buf = vec![0u8; 64 * 1024];
    let mut events = Vec::new();
    let send = |kind: Kind, t_us: u64, data: Vec<u8>| {
        let _ = tx.send(Record { kind, dir, conn, t_us, data });
    };
    let delayed = (!delay.is_zero()).then(|| {
        let (dtx, drx) = channel::<(Instant, Vec<u8>)>();
        let out = to.try_clone().expect("clone the socket for delivery");
        (dtx, thread::spawn(move || deliver(out, drx)))
    });
    let mut end = loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break "eof".to_string(),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => break format!("read error: {e}"),
        };
        let t_us = t0.elapsed().as_micros() as u64;
        let sent = match &delayed {
            Some((dtx, _)) => dtx.send((Instant::now() + delay, buf[..n].to_vec())).map_err(|_| "write error: delivery stopped".to_string()),
            None => to.write_all(&buf[..n]).map_err(|e| format!("write error: {e}")),
        };
        if let Err(e) = sent {
            break e;
        }
        parser.push(&buf[..n], &mut events);
        for ev in events.drain(..) {
            match ev {
                Event::Http(h) => send(Kind::Http, t_us, h),
                Event::Binary(d) => send(Kind::Binary, t_us, d),
                Event::Text(d) => send(Kind::Text, t_us, d),
                Event::Control { opcode, payload } => send(Kind::Control, t_us, [vec![opcode], payload].concat()),
                Event::Error(e) => send(Kind::Error, t_us, e.into_bytes()),
                Event::Raw(d) => send(Kind::Raw, t_us, d),
            }
        }
    };
    // A delayed direction ends once what it holds is written.
    if let Some((dtx, h)) = delayed {
        drop(dtx);
        if let Ok(Err(e)) = h.join() {
            end = e;
        }
    }
    send(Kind::Close, t0.elapsed().as_micros() as u64, end.into_bytes());
    // Pass the end of stream on: the other direction's thread then sees its own end.
    let _ = to.shutdown(Shutdown::Write);
    let _ = from.shutdown(Shutdown::Read);
}
