// SPDX-License-Identifier: GPL-3.0-or-later
//! Datagrams without state: their class, the netchan header, and the fragment slices.
//!
//! **Class.** The receiver looks at the first 32-bit word (`sv_main.c:389`, `cl_main.c:3057`,
//! `net_ws.c:1404`):
//! - `-1`: out-of-band, a command in text;
//! - `-2`: one piece of a split datagram (the client only, [`crate::split`]);
//! - anything else: a netchan packet.
//!
//! With the cookie, the first word of a netchan packet is the cookie's low half. A client whose
//! cookie's low 32 bits are `0xFFFFFFFF` (or `0xFFFFFFFE`, on the client side) would have every
//! packet taken for another class. About 2 in 2^32 connections; the engine does nothing about it,
//! and neither does this crate.
//!
//! **Netchan header** (`Netchan_TransmitBits`, `net_chan.c:1699-1760`; `Netchan_Process`,
//! `:1842-1910`), all byte-aligned:
//! - cookie, 8 bytes, only when the connection uses it;
//! - `w1`: the sequence, with bit 31 "reliable" and bit 30 "carries fragments";
//! - `w2`: the acknowledged sequence, with bit 31 the reliable bit being acknowledged;
//! - qport (16 bits), only in packets *to the server*;
//! - when bit 30 is set, for each of the 2 streams a byte (0 or 1), then if set three longs:
//!   fragid (buffer index << 16 | buffer count), offset and length, both in bits.
//!
//! After the header come the payload bits. A stream's fragment data sits at `offset` bits after the
//! header, for `length` bits, inside the payload; the receiver cuts it out (`MSG_ExciseBits`) and
//! hands on what remains.
//!
//! **Reads past the end give 0.** `Netchan_Process` does not check for overflow after the header
//! reads, so a short packet is processed with zeros for the missing fields. [`parse_header`] does the
//! same and reports `overflowed`.

use csrs_bitio::{BitReader, BitWriter};

pub const OOB: i32 = -1;
pub const SPLIT: i32 = -2;
pub const COMPRESSED: i32 = -3;
pub const MAX_STREAMS: usize = 2;
/// `FRAGMENT_MAX_SIZE`.
pub const FRAGMENT_MAX_SIZE: i32 = 64000;
/// `NET_MAX_BUFFER_ID`, `NET_MAX_BUFFERS_COUNT`.
pub const NET_MAX_BUFFER_ID: i32 = 32767;
pub const NET_MAX_BUFFERS_COUNT: i32 = 32767;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    OutOfBand,
    Split,
    Compressed,
    Netchan,
    /// Fewer than 4 bytes: no class word. The receivers pass such packets to the netchan.
    Runt,
}

pub fn classify(d: &[u8]) -> Class {
    match d.get(..4).map(|w| i32::from_le_bytes(w.try_into().unwrap())) {
        None => Class::Runt,
        Some(OOB) => Class::OutOfBand,
        Some(SPLIT) => Class::Split,
        Some(COMPRESSED) => Class::Compressed,
        Some(_) => Class::Netchan,
    }
}

/// An out-of-band datagram: `FF FF FF FF` and the bytes (`Netchan_OutOfBand`, `net_chan.c:445-467`).
pub fn out_of_band(payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xff; 4];
    v.extend_from_slice(payload);
    v
}

/// Which optional fields a packet has: the cookie (per connection) and the qport (packets to the
/// server).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub cookie: bool,
    pub qport: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frag {
    /// The byte the engine tests (`MSG_ReadByte` != 0); the engine always writes 1.
    pub flag: u8,
    pub fragid: u32,
    /// Bits after the header.
    pub offset: i32,
    pub length: i32,
}

impl Frag {
    pub fn buffer(&self) -> i32 {
        (self.fragid >> 16 & 0xffff) as i32
    }
    pub fn count(&self) -> i32 {
        (self.fragid & 0xffff) as i32
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub cookie: Option<u64>,
    pub w1: u32,
    pub w2: u32,
    pub qport: Option<u16>,
    /// Present when `w1` bit 30 is set: one entry per stream, `None` for a 0 byte.
    pub frags: Option<[Option<Frag>; MAX_STREAMS]>,
    /// Bits taken by the header.
    pub bits: usize,
    /// Some field was read past the end (and is 0).
    pub overflowed: bool,
}

pub const RELIABLE: u32 = 1 << 31;
pub const FRAGMENTS: u32 = 1 << 30;
pub const SEQ_MASK: u32 = !(RELIABLE | FRAGMENTS);

impl Header {
    pub fn sequence(&self) -> u32 {
        self.w1 & SEQ_MASK
    }
    pub fn ack(&self) -> u32 {
        self.w2 & SEQ_MASK
    }
    pub fn reliable(&self) -> bool {
        self.w1 & RELIABLE != 0
    }
    pub fn reliable_ack(&self) -> bool {
        self.w2 & RELIABLE != 0
    }
    pub fn has_fragments(&self) -> bool {
        self.w1 & FRAGMENTS != 0
    }
}

/// The engine's reads after an overflow: 0, and the position stays at the end.
struct Lenient<'a> {
    r: BitReader<'a>,
    overflowed: bool,
}

impl Lenient<'_> {
    fn ubits(&mut self, n: u32) -> u32 {
        if self.overflowed {
            return 0;
        }
        match self.r.ubits(n) {
            Ok(v) => v,
            Err(_) => {
                self.overflowed = true;
                let end = self.r.end();
                self.r.seek(end).unwrap();
                0
            }
        }
    }
    /// `MSG_ReadLong` (default sign form over 32 bits = two's complement).
    fn long(&mut self) -> u32 {
        self.ubits(32)
    }
}

/// The header of a netchan packet, read as `Netchan_Process` reads it (lenient at the end).
/// The engine checks the cookie before anything else and drops packets under 16 bytes when the
/// connection uses one; that check belongs to the channel ([`crate::chan`]).
pub fn parse_header(d: &[u8], layout: Layout) -> Header {
    let mut l = Lenient { r: BitReader::new(d), overflowed: false };
    let cookie = layout.cookie.then(|| {
        let lo = l.ubits(32) as u64;
        let hi = l.ubits(32) as u64;
        hi << 32 | lo
    });
    let w1 = l.long();
    let w2 = l.long();
    // `MSG_ReadShort(msg) & 0xffff`.
    let qport = layout.qport.then(|| l.ubits(16) as u16);
    let frags = (w1 & FRAGMENTS != 0).then(|| {
        let mut f = [None; MAX_STREAMS];
        for slot in &mut f {
            let flag = l.ubits(8) as u8;
            if flag != 0 {
                let fragid = l.long();
                let offset = l.long() as i32;
                let length = l.long() as i32;
                *slot = Some(Frag { flag, fragid, offset, length });
            }
        }
        f
    });
    Header { cookie, w1, w2, qport, frags, bits: l.r.pos(), overflowed: l.overflowed }
}

/// The header's bytes as `Netchan_TransmitBits` writes them.
pub fn encode_header(h: &Header) -> Vec<u8> {
    let mut w = BitWriter::new(8 + 8 + 2 + MAX_STREAMS * 13);
    write_header(&mut w, h);
    w.finish()
}

pub(crate) fn write_header(w: &mut BitWriter, h: &Header) {
    if let Some(c) = h.cookie {
        w.write_long(c as u32 as i32);
        w.write_long((c >> 32) as u32 as i32);
    }
    w.write_long(h.w1 as i32);
    w.write_long(h.w2 as i32);
    if let Some(q) = h.qport {
        w.write_word(q as i32);
    }
    if let Some(f) = &h.frags {
        for slot in f {
            match slot {
                Some(fr) => {
                    w.write_byte(fr.flag as i32);
                    w.write_long(fr.fragid as i32);
                    w.write_long(fr.offset);
                    w.write_long(fr.length);
                }
                None => w.write_byte(0),
            }
        }
    }
}

/// `Netchan_Validate` (`net_chan.c:1388-1424`): the fragment headers against the packet's size.
pub fn validate(h: &Header, total_bits: usize) -> bool {
    let Some(frags) = &h.frags else { return true };
    let read = h.bits as i64;
    for f in frags.iter().flatten() {
        let (buffer, count) = (f.buffer(), f.count());
        if !(0..=NET_MAX_BUFFER_ID).contains(&buffer) || !(0..=NET_MAX_BUFFERS_COUNT).contains(&count) {
            return false;
        }
        let max = (FRAGMENT_MAX_SIZE << 3) as i64;
        if !(0..=max).contains(&(f.offset as i64)) || !(0..=max).contains(&(f.length as i64)) {
            return false;
        }
        if read + f.offset as i64 + f.length as i64 > total_bits as i64 {
            return false;
        }
    }
    // **Not in the engine (deliberate deviation, S3 task 7, found by fuzzing).** The checks above
    // look at each fragment against the whole packet, but stream 1 is cut *after* stream 0: its
    // offset is then reduced by stream 0's length (`net_chan.c:2041-2042`). The engine does not
    // check the result. A stream-1 offset below stream 0's length gives a start bit before the
    // payload, negative when the length exceeds the header; `MSG_StartReading` and
    // `MSG_StartWriting` take it unchecked (`net_buffer.h:80-84`) and the bit reads and writes
    // check only the upper bound (`net_buffer.c:563-571`), so the engine would read and write
    // before its buffer (inferred from the code, not run). A fragment past the shortened end is
    // read as zeros in chunks that depend on buffer alignment. Here such a packet is dropped like
    // any other bad fragment header. Honest senders, the engine's (`net_chan.c:1679-1692`) and
    // [`crate::chan`]'s, place stream 1 after stream 0 in whole bytes, so they never get here.
    let mut total = total_bits as i64;
    let mut cut = 0i64;
    for f in frags.iter().flatten() {
        let start = read + f.offset as i64 - cut;
        let end = start + f.length as i64;
        if start < read || end > total >> 3 << 3 {
            return false;
        }
        total -= f.length as i64;
        cut += f.length as i64;
    }
    true
}

/// A packet's fragment data and what remains after cutting it out, as `Netchan_Process` does
/// (`net_chan.c:1999-2045`). Call only on a header that passed [`validate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    /// Per stream: the fragment's bytes (`length / 8` rounded up; the last byte masked).
    pub fragments: [Option<Vec<u8>>; MAX_STREAMS],
    /// The packet after the cuts; the payload is bits `header.bits..end_bit`.
    pub rest: Vec<u8>,
    pub end_bit: usize,
}

pub fn split_fragments(d: &[u8], h: &Header) -> Split {
    let mut rest = d.to_vec();
    let mut total = d.len() * 8;
    let mut fragments: [Option<Vec<u8>>; MAX_STREAMS] = [None, None];
    if let Some(frags) = &h.frags {
        let mut offset = [0i64; MAX_STREAMS];
        for (i, f) in frags.iter().enumerate() {
            offset[i] = f.map_or(0, |f| f.offset as i64);
        }
        for i in 0..MAX_STREAMS {
            let Some(f) = frags[i] else { continue };
            let start = h.bits + offset[i] as usize;
            let len = f.length as usize;
            if f.fragid != 0 {
                // `MSG_StartReading(&temp, pData, MSG_GetMaxBytes(msg), ...)`: whole bytes only.
                let mut r = BitReader::with_bits(&rest, total >> 3 << 3);
                r.seek(start).expect("validated");
                fragments[i] = Some(r.read_bits(len).expect("validated"));
            }
            total = csrs_bitio::excise_bits(&mut rest, total, start, len);
            for o in offset.iter_mut().skip(i + 1) {
                *o -= f.length as i64;
            }
        }
    }
    Split { fragments, rest, end_bit: total }
}
