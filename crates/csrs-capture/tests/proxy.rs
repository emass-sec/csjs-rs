// SPDX-License-Identifier: GPL-3.0-or-later
//! The proxy over loopback: a fake upstream answers the upgrade and echoes one datagram back as a
//! server frame. The client must receive exactly the upstream's bytes, the upstream exactly the
//! client's, and the capture must hold both datagrams in order.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use csrs_capture::format::{read_all, read_prefix, Dir, Kind};
use csrs_capture::proxy;

const REQUEST: &[u8] = b"GET /ws HTTP/1.1\r\nHost: s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
const RESPONSE: &[u8] = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";

fn read_exact_n(s: &mut TcpStream, n: usize) -> Vec<u8> {
    let mut v = vec![0; n];
    s.read_exact(&mut v).unwrap();
    v
}

#[test]
fn forwards_unchanged_and_records_both_directions() {
    let rtt = exchange([Duration::ZERO; 2]);
    assert!(rtt < Duration::from_millis(150), "{rtt:?}");
}

/// Simulated latency (S4-R R3): the same bytes, held 60 ms to the server and 90 ms to the client, so the client's
/// round trip is at least 150 ms.
#[test]
fn delays_each_direction_and_still_forwards_unchanged() {
    let rtt = exchange([Duration::from_millis(60), Duration::from_millis(90)]);
    assert!(rtt >= Duration::from_millis(150) && rtt < Duration::from_millis(400), "{rtt:?}");
}

/// One request and reply through the proxy with the given one-way delays, every check below; returns the time from
/// the client's write to the end of its reply.
fn exchange(delay: [Duration; 2]) -> Duration {
    let upstream = TcpListener::bind("127.0.0.1:0").unwrap();
    let up_addr = upstream.local_addr().unwrap().to_string();
    // Client frame: masked binary, 6 bytes (an out-of-band "getc").
    let key = [9u8, 8, 7, 6];
    let datagram = [0xff, 0xff, 0xff, 0xff, b'h', b'i'];
    let mut client_bytes = REQUEST.to_vec();
    client_bytes.extend([0x82, 0x80 | 6]);
    client_bytes.extend(key);
    client_bytes.extend(datagram.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
    let reply = [1u8, 0, 0, 0, 0, 0, 0, 0, 42];
    let mut server_bytes = RESPONSE.to_vec();
    server_bytes.extend([0x82, reply.len() as u8]);
    server_bytes.extend(reply);

    let (cb, sb) = (client_bytes.clone(), server_bytes.clone());
    let fake = std::thread::spawn(move || {
        let (mut s, _) = upstream.accept().unwrap();
        let got = read_exact_n(&mut s, cb.len());
        s.write_all(&sb).unwrap();
        s.shutdown(Shutdown::Write).unwrap();
        got
    });

    let dir = std::env::temp_dir().join(format!("csrs-capture-test-{}-{}", std::process::id(), delay[1].as_millis()));
    std::fs::create_dir_all(&dir).unwrap();
    let cap = dir.join("t.cap");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let cap2 = cap.clone();
    std::thread::spawn(move || proxy::serve(listener, &up_addr, &cap2, delay));

    let mut c = TcpStream::connect(addr).unwrap();
    let sent_at = Instant::now();
    c.write_all(&client_bytes).unwrap();
    let mut got = Vec::new();
    c.read_to_end(&mut got).unwrap();
    let rtt = sent_at.elapsed();
    assert_eq!(got, server_bytes, "client received the upstream's bytes unchanged");
    assert_eq!(fake.join().unwrap(), client_bytes, "upstream received the client's bytes unchanged");
    drop(c);

    // The writer thread flushes per batch, and its first batch carries the file header: until that thread has run,
    // the file exists but is empty (a starved writer did this once under load, in S4 task 6c). Wait for both ends of
    // stream, taking an unreadable file as not written yet; then read the whole file strictly.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let bytes = std::fs::read(&cap).unwrap();
        let closes = read_prefix(&bytes).map_or(0, |(r, _)| r.iter().filter(|r| r.kind == Kind::Close).count());
        if closes == 2 || Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let recs = read_all(&std::fs::read(&cap).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let kinds: Vec<(Kind, Dir)> = recs.iter().map(|r| (r.kind, r.dir)).collect();
    assert_eq!(kinds[0], (Kind::Open, Dir::ToServer));
    // Each direction is pumped by its own thread, which forwards a read before it records it: the order between
    // the two directions in the file is not fixed (the reply can be recorded first; seen once in S4 task 5c), only
    // the order within each.
    let bin = |d: Dir| -> Vec<&[u8]> { recs.iter().filter(|r| r.kind == Kind::Binary && r.dir == d).map(|r| &r.data[..]).collect() };
    assert_eq!(bin(Dir::ToServer), vec![&datagram[..]]);
    assert_eq!(bin(Dir::ToClient), vec![&reply[..]]);
    assert_eq!(recs.iter().filter(|r| r.kind == Kind::Http).count(), 2);
    assert_eq!(recs.iter().filter(|r| r.kind == Kind::Close).count(), 2);
    assert!(recs.iter().all(|r| r.conn == 1));
    assert!(!recs.iter().any(|r| r.kind == Kind::Error));
    rtt
}
