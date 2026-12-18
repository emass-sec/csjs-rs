// SPDX-License-Identifier: GPL-3.0-or-later
//! `serve` on a synthetic staged tree, over a real loopback socket. No game files are used.

use std::io::{BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

use csrs_assets::serve::{self, check_origin, key, read_request, respond, Config, Kind, Request};

mod common;
use common::Fixture;

const HASH: &str = "ab00000000000000000000000000000000000000000000000000000000000001";

fn tree(f: &Fixture) {
    f.file(&format!("a/ab/{HASH}"), b"object bytes")
        .file("m/20261129T011914Z.json", b"{\"format\":1}")
        .file("m/latest.json", b"{\"manifest\":\"m/20261129T011914Z.json\"}")
        .file("secret.txt", b"not served");
}

#[test]
fn only_the_three_key_shapes_map_to_files() {
    assert_eq!(key(&format!("/a/ab/{HASH}")), Some((format!("a/ab/{HASH}"), Kind::Object)));
    assert_eq!(key("/m/latest.json").map(|k| k.1), Some(Kind::Pointer));
    assert_eq!(key("/m/20261129T011914Z.json").map(|k| k.1), Some(Kind::Manifest));
    for bad in [
        format!("/a/cd/{HASH}"),          // prefix does not match the hash
        format!("/a/AB/{}", HASH.to_uppercase()),
        format!("/a/ab/{HASH}/x"),
        "/a/ab/../../secret.txt".to_string(),
        "/m/../secret.txt".to_string(),
        "/m/a.b.json".to_string(),
        "/m/.json".to_string(),
        "/secret.txt".to_string(),
        "/".to_string(),
        "a/ab/x".to_string(),
    ] {
        assert_eq!(key(&bad), None, "{bad}");
    }
}

#[test]
fn parses_request_heads_and_keep_alive() {
    let mut r = BufReader::new(&b"GET /m/latest.json?v=2 HTTP/1.1\r\nHost: x\r\n\r\nHEAD /x HTTP/1.0\r\n\r\n"[..]);
    let first = read_request(&mut r).unwrap().unwrap();
    assert_eq!(first, Request { method: "GET".into(), path: "/m/latest.json".into(), keep_alive: true });
    let second = read_request(&mut r).unwrap().unwrap();
    assert!(!second.keep_alive);
    assert_eq!(read_request(&mut r).unwrap(), None);
    let mut close = BufReader::new(&b"GET / HTTP/1.1\r\nconnection: Close\r\n\r\n"[..]);
    assert!(!read_request(&mut close).unwrap().unwrap().keep_alive);
    let mut truncated = BufReader::new(&b"GET / HTTP/1.1\r\nHost: x\r\n"[..]);
    assert!(read_request(&mut truncated).is_err());
}

fn answer(config: &Config, method: &str, path: &str) -> (String, Vec<u8>, serve::Outcome) {
    let mut out = Vec::new();
    let req = Request { method: method.into(), path: path.into(), keep_alive: true };
    let outcome = respond(&mut out, &req, config).unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    (String::from_utf8(out[..split].to_vec()).unwrap(), out[split..].to_vec(), outcome)
}

#[test]
fn headers_match_the_hosting_plan() {
    let f = Fixture::new("serve-headers");
    tree(&f);
    let config = Config { root: f.path().to_path_buf(), allow_origin: "http://127.0.0.1:3000".into(), objects: None };
    let (head, body, o) = answer(&config, "GET", &format!("/a/ab/{HASH}"));
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.contains("Content-Type: application/octet-stream\r\n"));
    assert!(head.contains("Cache-Control: public, max-age=31536000, immutable, no-transform\r\n"));
    assert!(head.contains("Access-Control-Allow-Origin: http://127.0.0.1:3000\r\nVary: Origin\r\n"));
    assert!(head.contains("Content-Length: 12\r\n"));
    assert!(!head.to_ascii_lowercase().contains("content-encoding"));
    assert_eq!(body, b"object bytes");
    assert_eq!(o.body_bytes, 12);

    let (head, _, _) = answer(&config, "GET", "/m/latest.json");
    assert!(head.contains("Content-Type: application/json\r\n") && head.contains("Cache-Control: public, max-age=60\r\n"));
    let (head, _, _) = answer(&config, "GET", "/m/20261129T011914Z.json");
    assert!(head.contains("Cache-Control: public, max-age=31536000, immutable\r\n"));

    let (head, body, o) = answer(&config, "HEAD", &format!("/a/ab/{HASH}"));
    assert!(head.contains("Content-Length: 12\r\n") && body.is_empty() && o.body_bytes == 0);
    let (head, _, _) = answer(&config, "OPTIONS", "/m/latest.json");
    assert!(head.starts_with("HTTP/1.1 204") && head.contains("Access-Control-Allow-Methods: GET, HEAD\r\n"));
    assert!(answer(&config, "PUT", "/m/latest.json").0.starts_with("HTTP/1.1 405"));
    assert!(answer(&config, "GET", "/secret.txt").0.starts_with("HTTP/1.1 404"));
    assert!(answer(&config, "GET", &format!("/a/ab/{}", HASH.replace("01", "02"))).0.starts_with("HTTP/1.1 404"));
}

#[test]
fn origin_values_are_checked() {
    for ok in ["*", "http://127.0.0.1:3000", "https://localhost"] {
        check_origin(ok).unwrap();
    }
    for bad in ["", "127.0.0.1", "http://", "http://x/path", "http://x\r\nSet-Cookie: a"] {
        assert!(check_origin(bad).is_err(), "{bad:?}");
    }
}

/// A `Write` the test can read back after the server thread logged into it.
#[derive(Clone, Default)]
struct SharedLog(Arc<Mutex<Vec<u8>>>);
impl Write for SharedLog {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn serves_keep_alive_requests_over_a_socket_and_logs_bytes() {
    let f = Fixture::new("serve-socket");
    tree(&f);
    // Pick a free port, then serve on it from a background thread.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let listen = format!("127.0.0.1:{port}");
    let log = SharedLog::default();
    let (root, l, sink) = (f.path().to_path_buf(), listen.clone(), log.clone());
    std::thread::spawn(move || serve::serve(Config { root, allow_origin: "*".into(), objects: None }, &l, Box::new(sink)));
    let mut stream = (0..100)
        .find_map(|_| TcpStream::connect(&listen).ok().or_else(|| { std::thread::sleep(std::time::Duration::from_millis(20)); None }))
        .expect("server came up");
    write!(stream, "GET /a/ab/{HASH} HTTP/1.1\r\nHost: t\r\n\r\nGET /m/latest.json HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n").unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    assert_eq!(all.matches("HTTP/1.1 200 OK").count(), 2, "{all}");
    assert!(all.contains("object bytes") && all.contains("Connection: close"));
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(&lines[0][1..5], &["GET", &format!("/a/ab/{HASH}")[..], "200", "12"]);
    assert_eq!(&lines[1][2..4], &["/m/latest.json", "200"]);
}

#[test]
fn refuses_a_folder_without_a_pointer() {
    let f = Fixture::new("serve-empty");
    let err = serve::serve(Config { root: f.path().to_path_buf(), allow_origin: "*".into(), objects: None }, "127.0.0.1:0", Box::new(std::io::sink()));
    assert!(err.unwrap_err().contains("no m/latest.json"));
}
