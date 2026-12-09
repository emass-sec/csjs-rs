// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture file: what the proxy saw, in order, with no interpretation beyond WebSocket framing.
//!
//! Layout (little-endian): the 8-byte magic `CSRSCAP\0`, a `u32` version (1), then records:
//! `u8 kind, u8 dir, u32 conn, u64 t_us, u32 len, [len] data`. `t_us` is microseconds since the
//! proxy started, taken when the bytes were read from the socket. Records of one connection and
//! direction are in stream order; the two directions interleave in the order they were read.
//!
//! Captures can hold file-transfer bytes (game data) and peer addresses: they are written under
//! `private/` only and never committed.

use std::io::{self, Write};

pub const MAGIC: &[u8; 8] = b"CSRSCAP\0";
pub const VERSION: u32 = 1;
const RECORD_HEAD: usize = 18;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    /// A TCP connection was accepted; data is a text line with the peer and upstream.
    Open = 0,
    /// The HTTP header block of one direction.
    Http = 1,
    /// One binary WebSocket message: one engine datagram.
    Binary = 2,
    Text = 3,
    /// A close, ping or pong frame: data is the opcode byte, then the payload.
    Control = 4,
    /// One direction reached end of stream (or a socket error; data says which).
    Close = 5,
    /// A WebSocket protocol violation (text).
    Error = 6,
    /// Bytes passed through but not parsed.
    Raw = 7,
}

impl Kind {
    fn from_u8(b: u8) -> Option<Kind> {
        use Kind::*;
        [Open, Http, Binary, Text, Control, Close, Error, Raw].into_iter().find(|k| *k as u8 == b)
    }
}

/// Direction of the bytes: `ToServer` is what the browser sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Dir {
    ToServer = 0,
    ToClient = 1,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Record {
    pub kind: Kind,
    pub dir: Dir,
    pub conn: u32,
    pub t_us: u64,
    pub data: Vec<u8>,
}

pub struct Writer<W: Write> {
    w: W,
}

impl<W: Write> Writer<W> {
    pub fn new(mut w: W) -> io::Result<Self> {
        w.write_all(MAGIC)?;
        w.write_all(&VERSION.to_le_bytes())?;
        Ok(Writer { w })
    }
    pub fn write(&mut self, r: &Record) -> io::Result<()> {
        let len = u32::try_from(r.data.len()).map_err(|_| io::Error::other("record over 4 GiB"))?;
        let mut head = [0u8; RECORD_HEAD];
        head[0] = r.kind as u8;
        head[1] = r.dir as u8;
        head[2..6].copy_from_slice(&r.conn.to_le_bytes());
        head[6..14].copy_from_slice(&r.t_us.to_le_bytes());
        head[14..18].copy_from_slice(&len.to_le_bytes());
        self.w.write_all(&head)?;
        self.w.write_all(&r.data)
    }
    pub fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
    pub fn into_inner(mut self) -> io::Result<W> {
        self.w.flush()?;
        Ok(self.w)
    }
}

/// Reads a whole capture. Errors name the byte offset of the bad record.
pub fn read_all(bytes: &[u8]) -> Result<Vec<Record>, String> {
    match read_prefix(bytes)? {
        (out, None) => Ok(out),
        (_, Some(e)) => Err(e),
    }
}

/// Reads the records before the first bad one: for a capture whose writer died (the VM restarted
/// during `cap1`, and its last page was lost). Returns the records and, if the file did not end
/// cleanly, why reading stopped. A bad file header is still an error.
pub fn read_prefix(bytes: &[u8]) -> Result<(Vec<Record>, Option<String>), String> {
    if bytes.len() < 12 || &bytes[..8] != MAGIC {
        return Err("not a capture file (magic)".into());
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version != VERSION {
        return Err(format!("capture version {version}, this reader knows {VERSION}"));
    }
    let mut out = Vec::new();
    let mut at = 12;
    while at < bytes.len() {
        match record_at(bytes, at) {
            Ok((r, next)) => {
                out.push(r);
                at = next;
            }
            Err(e) => return Ok((out, Some(e))),
        }
    }
    Ok((out, None))
}

fn record_at(bytes: &[u8], at: usize) -> Result<(Record, usize), String> {
    let head = bytes.get(at..at + RECORD_HEAD).ok_or(format!("truncated record head at offset {at}"))?;
    // The proxy never writes an all-zero head (connections count from 1, and an Open record holds
    // the peer). Zeros are a page the writer never got to disk: the file's size grew, its data didn't.
    if head.iter().all(|&b| b == 0) {
        return Err(format!("zero-filled bytes from offset {at} (data lost when the writer died)"));
    }
    let kind = Kind::from_u8(head[0]).ok_or(format!("unknown kind {} at offset {at}", head[0]))?;
    let dir = match head[1] {
        0 => Dir::ToServer,
        1 => Dir::ToClient,
        d => return Err(format!("unknown direction {d} at offset {at}")),
    };
    let conn = u32::from_le_bytes(head[2..6].try_into().unwrap());
    let t_us = u64::from_le_bytes(head[6..14].try_into().unwrap());
    let len = u32::from_le_bytes(head[14..18].try_into().unwrap()) as usize;
    let start = at + RECORD_HEAD;
    let data = bytes.get(start..start + len).ok_or(format!("truncated record data at offset {at}"))?;
    Ok((Record { kind, dir, conn, t_us, data: data.to_vec() }, start + len))
}
