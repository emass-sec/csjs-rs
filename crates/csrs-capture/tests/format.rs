// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture file format: write, read back, and reject damaged files (synthetic records only).

use csrs_capture::format::{read_all, read_prefix, Dir, Kind, Record, Writer, MAGIC};

fn sample() -> Vec<Record> {
    vec![
        Record { kind: Kind::Open, dir: Dir::ToServer, conn: 1, t_us: 0, data: b"peer client:5000".to_vec() },
        Record { kind: Kind::Http, dir: Dir::ToServer, conn: 1, t_us: 12, data: b"GET /ws HTTP/1.1\r\n\r\n".to_vec() },
        Record { kind: Kind::Binary, dir: Dir::ToClient, conn: 1, t_us: 1_000_001, data: vec![0xff; 4] },
        Record { kind: Kind::Binary, dir: Dir::ToServer, conn: 2, t_us: u64::MAX, data: vec![] },
        Record { kind: Kind::Close, dir: Dir::ToClient, conn: 1, t_us: 5, data: vec![] },
    ]
}

#[test]
fn round_trip() {
    let mut w = Writer::new(Vec::new()).unwrap();
    for r in sample() {
        w.write(&r).unwrap();
    }
    let bytes = w.into_inner().unwrap();
    assert_eq!(&bytes[..8], MAGIC);
    assert_eq!(read_all(&bytes).unwrap(), sample());
}

#[test]
fn damaged_files_are_rejected_with_the_offset() {
    let mut w = Writer::new(Vec::new()).unwrap();
    for r in sample() {
        w.write(&r).unwrap();
    }
    let bytes = w.into_inner().unwrap();
    assert!(read_all(b"NOTACAPT\x01\0\0\0").unwrap_err().contains("magic"));
    let mut v = bytes.clone();
    v[8] = 9; // version
    assert!(read_all(&v).unwrap_err().contains("version"));
    // A truncated last record: the error names where it starts.
    let cut = &bytes[..bytes.len() - 1];
    let e = read_all(cut).unwrap_err();
    assert!(e.contains("truncated") && e.contains("offset"), "{e}");
    // An unknown kind byte.
    let mut v = bytes.clone();
    v[12] = 0xee;
    assert!(read_all(&v).unwrap_err().contains("kind"));
}

#[test]
fn prefix_reader_keeps_the_records_before_a_lost_tail() {
    let mut w = Writer::new(Vec::new()).unwrap();
    for r in sample() {
        w.write(&r).unwrap();
    }
    let bytes = w.into_inner().unwrap();
    // A clean file: everything, no stop reason, same as read_all.
    assert_eq!(read_prefix(&bytes).unwrap(), (sample(), None));
    // The writer died: the last record is cut short.
    let (got, stop) = read_prefix(&bytes[..bytes.len() - 3]).unwrap();
    assert_eq!(got, sample()[..sample().len() - 1]);
    assert!(stop.unwrap().contains("truncated"));
    // The file grew but its last page never reached the disk, so it reads back as NUL bytes (cap1).
    // Zero heads would otherwise parse as empty Open records of connection 0.
    let mut v = bytes.clone();
    v.extend_from_slice(&[0; 18 * 3 + 7]);
    let (got, stop) = read_prefix(&v).unwrap();
    assert_eq!(got, sample());
    let stop = stop.unwrap();
    assert!(stop.contains("zero-filled") && stop.contains(&format!("offset {}", bytes.len())), "{stop}");
    assert!(read_all(&v).unwrap_err().contains("zero-filled"));
    // A bad header is still an error.
    assert!(read_prefix(b"NOTACAPT\x01\0\0\0").is_err());
}
