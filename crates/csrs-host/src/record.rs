// SPDX-License-Identifier: GPL-3.0-or-later
//! Session recordings that replay deterministically (S4 PT phase 2).
//!
//! The server's output is a function of its start (game, map, settings, seed), of each frame's host times
//! (`HostFrame`: `realtime` and `frametime`), of the datagrams each frame read, in order, and of the peers that closed
//! between frames. A recording keeps exactly those, plus a digest of what the server sent, so a replay can feed the
//! same inputs to a server started the same way and check that it sends the same bytes:
//!
//! - `Closed`: a peer that closed (before the frame that follows);
//! - `Frame`: the host times of a frame, then the `Recv` datagrams the frame read;
//! - `Sent`: the end of each step that did anything (a closed peer or a frame): the count and a 64-bit FNV-1a digest
//!   of every datagram the step sent (peer id, length and bytes of each, in order), zero and the empty digest if
//!   none. The bytes themselves are not kept: a capture (`csrs-capture`) keeps those;
//! - `Mark`: an operator's marker (`mark <note>` on the console) with its time; replays skip it;
//! - `Command` (version 2, S4 task 9): a console line the engine ran between frames (`bot_add_t`, `kick ...`), which
//!   changes the simulation; replays run it at the same point.
//!
//! Layout (little-endian): the magic `CSRSREC\0`, a `u32` version (2; 1 is read too), a `u32` length and that many bytes of UTF-8
//! header (the server's arguments, one per line), then events, each a tag byte:
//! `1` Frame (`f64 realtime, f64 frametime`), `2` Recv (`u64 peer, [u8; 4] addr, u16 port, u32 len, bytes`),
//! `3` Closed (`u64 peer, [u8; 4] addr, u16 port`), `4` Sent (`u32 count, u64 digest`), `5` Mark (`f64 time,
//! u32 len, UTF-8`), `6` Command (`u32 len, UTF-8`).
//!
//! What replays cannot reproduce: anything an operator did to the simulation outside the inputs (`csrs-server`
//! refuses `--record` with `--duel` or `--nudge`).

use std::io::{self, BufWriter, Read, Write};

use csrs_engine::net::{Peer, Transport};
use csrs_engine::time::HostFrame;

const MAGIC: &[u8; 8] = b"CSRSREC\0";
const VERSION: u32 = 2;

/// One recorded event.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Frame(HostFrame),
    Recv(Peer, Vec<u8>),
    Closed(Peer),
    Sent { count: u32, digest: u64 },
    Mark { time: f64, note: String },
    Command(String),
}

/// The digest of the datagrams sent since the last `Sent` (FNV-1a, 64 bits, over each one's peer id, length and
/// bytes).
#[derive(Clone, Copy, Debug)]
pub struct Digest {
    pub count: u32,
    pub hash: u64,
}

impl Default for Digest {
    fn default() -> Self {
        Digest { count: 0, hash: 0xcbf2_9ce4_8422_2325 }
    }
}

impl Digest {
    pub fn add(&mut self, to: Peer, data: &[u8]) {
        self.count += 1;
        for b in to.id.to_le_bytes().iter().chain(&(data.len() as u32).to_le_bytes()).chain(data) {
            self.hash ^= u64::from(*b);
            self.hash = self.hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

/// Packets and bytes through the transport, for the metrics (`csrs-server --metrics`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub packets_in: u64,
    pub bytes_in: u64,
    pub packets_out: u64,
    pub bytes_out: u64,
}

/// Writes a recording.
pub struct Recorder {
    out: BufWriter<std::fs::File>,
    digest: Digest,
    /// Whether this step did anything (a closed peer or a frame), so it ends with a `Sent`.
    busy: bool,
}

impl Recorder {
    /// Creates `path` with `header` (the server's arguments).
    pub fn create(path: &std::path::Path, header: &str) -> io::Result<Recorder> {
        let mut out = BufWriter::new(std::fs::File::create(path)?);
        out.write_all(MAGIC)?;
        out.write_all(&VERSION.to_le_bytes())?;
        out.write_all(&(header.len() as u32).to_le_bytes())?;
        out.write_all(header.as_bytes())?;
        Ok(Recorder { out, digest: Digest::default(), busy: false })
    }

    pub fn frame(&mut self, f: HostFrame) -> io::Result<()> {
        self.busy = true;
        self.out.write_all(&[1])?;
        self.out.write_all(&f.realtime.to_le_bytes())?;
        self.out.write_all(&f.frametime.to_le_bytes())
    }

    fn peer(&mut self, tag: u8, p: Peer) -> io::Result<()> {
        self.out.write_all(&[tag])?;
        self.out.write_all(&p.id.to_le_bytes())?;
        self.out.write_all(&p.addr)?;
        self.out.write_all(&p.port.to_le_bytes())
    }

    pub fn recv(&mut self, p: Peer, data: &[u8]) -> io::Result<()> {
        self.peer(2, p)?;
        self.out.write_all(&(data.len() as u32).to_le_bytes())?;
        self.out.write_all(data)
    }

    pub fn closed(&mut self, p: Peer) -> io::Result<()> {
        self.busy = true;
        self.peer(3, p)
    }

    pub fn sent(&mut self, to: Peer, data: &[u8]) {
        self.digest.add(to, data);
    }

    /// Closes the step: the `Sent` digest of what went out during it (written only if the step did anything).
    pub fn end_step(&mut self) -> io::Result<()> {
        let d = std::mem::take(&mut self.digest);
        if !std::mem::take(&mut self.busy) && d.count == 0 {
            return Ok(());
        }
        self.out.write_all(&[4])?;
        self.out.write_all(&d.count.to_le_bytes())?;
        self.out.write_all(&d.hash.to_le_bytes())
    }

    pub fn mark(&mut self, time: f64, note: &str) -> io::Result<()> {
        self.out.write_all(&[5])?;
        self.out.write_all(&time.to_le_bytes())?;
        self.out.write_all(&(note.len() as u32).to_le_bytes())?;
        self.out.write_all(note.as_bytes())
    }

    /// A console line the engine ran between frames.
    pub fn command(&mut self, line: &str) -> io::Result<()> {
        self.out.write_all(&[6])?;
        self.out.write_all(&(line.len() as u32).to_le_bytes())?;
        self.out.write_all(line.as_bytes())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// A transport seen through a recorder and a meter: what the frame reads and sends is recorded and counted.
pub struct Recording<'a, T: Transport> {
    pub inner: &'a mut T,
    pub rec: Option<&'a mut Recorder>,
    pub meter: &'a mut Meter,
    /// The first write error, if any (the session goes on; the recording is then incomplete).
    pub error: &'a mut Option<io::Error>,
}

impl<T: Transport> Transport for Recording<'_, T> {
    fn recv(&mut self) -> Option<(Peer, Vec<u8>)> {
        let (p, d) = self.inner.recv()?;
        self.meter.packets_in += 1;
        self.meter.bytes_in += d.len() as u64;
        if let Some(r) = self.rec.as_deref_mut() {
            if let Err(e) = r.recv(p, &d) {
                self.error.get_or_insert(e);
            }
        }
        Some((p, d))
    }

    fn send(&mut self, to: Peer, data: Vec<u8>) {
        self.meter.packets_out += 1;
        self.meter.bytes_out += data.len() as u64;
        if let Some(r) = self.rec.as_deref_mut() {
            r.sent(to, &data);
        }
        self.inner.send(to, data);
    }

    fn splits(&self) -> bool {
        self.inner.splits()
    }
}

/// A recording read back: its header and events.
#[derive(Debug)]
pub struct Session {
    pub header: String,
    pub events: Vec<Event>,
}

/// Reads a whole recording. A recording cut short (the server stopped while writing) ends at its last whole event,
/// and `truncated` says so.
pub fn read(mut r: impl Read) -> io::Result<(Session, bool)> {
    let mut b = Vec::new();
    r.read_to_end(&mut b)?;
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_owned());
    if b.len() < 16 || &b[..8] != MAGIC {
        return Err(bad("not a csrs-server recording"));
    }
    let u32_at = |b: &[u8], at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    if !matches!(u32_at(&b, 8), Some(1 | VERSION)) {
        return Err(bad("recording version is not 1 or 2"));
    }
    let hl = u32_at(&b, 12).unwrap() as usize;
    let header = String::from_utf8(b.get(16..16 + hl).ok_or_else(|| bad("header cut short"))?.to_vec()).map_err(|_| bad("header not UTF-8"))?;
    let mut at = 16 + hl;
    let mut events = Vec::new();
    let f64_at = |b: &[u8], at: usize| b.get(at..at + 8).map(|s| f64::from_le_bytes(s.try_into().unwrap()));
    let peer_at = |b: &[u8], at: usize| -> Option<Peer> {
        let s = b.get(at..at + 14)?;
        Some(Peer { id: u64::from_le_bytes(s[..8].try_into().unwrap()), addr: s[8..12].try_into().unwrap(), port: u16::from_le_bytes(s[12..14].try_into().unwrap()) })
    };
    let truncated = loop {
        let Some(&tag) = b.get(at) else { break false };
        let next = match tag {
            1 => f64_at(&b, at + 1).zip(f64_at(&b, at + 9)).map(|(realtime, frametime)| (Event::Frame(HostFrame { realtime, frametime }), at + 17)),
            2 => peer_at(&b, at + 1).and_then(|p| {
                let n = u32_at(&b, at + 15)? as usize;
                Some((Event::Recv(p, b.get(at + 19..at + 19 + n)?.to_vec()), at + 19 + n))
            }),
            3 => peer_at(&b, at + 1).map(|p| (Event::Closed(p), at + 15)),
            4 => u32_at(&b, at + 1).zip(b.get(at + 5..at + 13)).map(|(count, d)| (Event::Sent { count, digest: u64::from_le_bytes(d.try_into().unwrap()) }, at + 13)),
            5 => f64_at(&b, at + 1).and_then(|time| {
                let n = u32_at(&b, at + 9)? as usize;
                let note = String::from_utf8_lossy(b.get(at + 13..at + 13 + n)?).into_owned();
                Some((Event::Mark { time, note }, at + 13 + n))
            }),
            6 => u32_at(&b, at + 1).and_then(|n| {
                let n = n as usize;
                Some((Event::Command(String::from_utf8_lossy(b.get(at + 5..at + 5 + n)?).into_owned()), at + 5 + n))
            }),
            _ => return Err(bad(&format!("unknown event tag {tag} at byte {at}"))),
        };
        match next {
            Some((e, n)) => {
                events.push(e);
                at = n;
            }
            None => break true,
        }
    };
    Ok((Session { header, events }, truncated))
}

/// Whether a recording [`read`] back may be replayed by a server started with `header` (S4-R R10, review M6): not one
/// cut short, and not one made with other arguments; either would compare something else than the session.
pub fn replayable(s: &Session, truncated: bool, header: &str) -> Result<(), String> {
    if truncated {
        return Err(format!("the recording is cut short (it ends inside an event after {} whole ones); not replayed", s.events.len()));
    }
    if s.header != header {
        return Err(format!("the recording was made with other arguments; not replayed:\n  recorded: {}\n  now:      {}", s.header.replace('\n', " "), header.replace('\n', " ")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_reads_back_and_a_cut_one_ends_at_its_last_whole_event() {
        let dir = std::env::temp_dir().join(format!("csrs-rec-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.rec");
        let p = Peer { id: 7, addr: [10, 0, 0, 7], port: 27005 };
        let mut r = Recorder::create(&path, "--map de_dust2\n--seed 1").unwrap();
        r.closed(p).unwrap();
        r.frame(HostFrame { realtime: 1.5, frametime: 0.01 }).unwrap();
        r.recv(p, b"\xff\xff\xff\xffgetchallenge").unwrap();
        r.sent(p, b"abc");
        r.sent(p, b"defg");
        r.end_step().unwrap();
        r.end_step().unwrap(); // the step did nothing: no event
        r.mark(2.0, "rubber-banding").unwrap();
        r.command("bot_add_t").unwrap();
        r.flush().unwrap();
        drop(r);
        let bytes = std::fs::read(&path).unwrap();
        let (s, cut) = read(&bytes[..]).unwrap();
        assert!(!cut);
        assert_eq!(s.header, "--map de_dust2\n--seed 1");
        let mut d = Digest::default();
        d.add(p, b"abc");
        d.add(p, b"defg");
        assert_eq!(
            s.events,
            vec![
                Event::Closed(p),
                Event::Frame(HostFrame { realtime: 1.5, frametime: 0.01 }),
                Event::Recv(p, b"\xff\xff\xff\xffgetchallenge".to_vec()),
                Event::Sent { count: 2, digest: d.hash },
                Event::Mark { time: 2.0, note: "rubber-banding".into() },
                Event::Command("bot_add_t".into()),
            ]
        );
        assert_eq!(replayable(&s, cut, "--map de_dust2\n--seed 1"), Ok(()));
        assert!(replayable(&s, cut, "--map de_dust2\n--seed 2").unwrap_err().contains("other arguments"));
        let (s, cut) = read(&bytes[..bytes.len() - 3]).unwrap();
        assert!(cut);
        assert_eq!(s.events.len(), 5);
        assert!(replayable(&s, cut, "--map de_dust2\n--seed 1").unwrap_err().contains("cut short"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
