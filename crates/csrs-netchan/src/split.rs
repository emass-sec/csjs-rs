// SPDX-License-Identifier: GPL-3.0-or-later
//! Split datagrams (`-2`), protocol 49 form (`engine/common/net_ws.c`).
//!
//! A server datagram longer than the client's split size is sent in pieces (`NET_SendLong`,
//! `net_ws.c:1550-1595`). Each piece has a packed 10-byte header:
//! - `net_id` = -2;
//! - a sequence number shared by the pieces, counting up per split datagram and never <= 0;
//! - `packet_id` = `number << 8 | count`.
//!
//! Then come up to `splitsize - 10` bytes of the datagram.
//!
//! The browser client reassembles them (`NET_GetLong`, `net_ws.c:1262-1360`, used from the
//! Emscripten receive path at `:1404-1415`):
//! - a new sequence number restarts the reassembly;
//! - a duplicate piece is copied again but not counted;
//! - the last piece fixes the total size.
//!
//! Only the server splits, and only toward UDP peers. Toward a WebSocket peer it calls
//! `NET_WebSocketSend` with the whole datagram (`net_ws.c:1622-1628`), so the browser client on the
//! native WebSocket listener never receives `-2` packets. Neither capture has any.

pub const HEADER: usize = 10;
/// `NET_MAX_FRAGMENTS` = `NET_MAX_FRAGMENT / (SPLITPACKET_MIN_SIZE - sizeof(SPLITPACKET))`.
pub const MAX_SPLITS: usize = 65535 / (508 - HEADER);
/// `sizeof( net.split.buffer )` = `NET_MAX_FRAGMENT`.
pub const BUFFER: usize = 65535;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitHeader {
    pub sequence: i32,
    pub number: u8,
    pub count: u8,
}

pub fn parse(d: &[u8]) -> Option<(SplitHeader, &[u8])> {
    if d.len() < HEADER || i32::from_le_bytes(d[..4].try_into().unwrap()) != crate::packet::SPLIT {
        return None;
    }
    let sequence = i32::from_le_bytes(d[4..8].try_into().unwrap());
    let id = u16::from_le_bytes(d[8..10].try_into().unwrap());
    Some((SplitHeader { sequence, number: (id >> 8) as u8, count: id as u8 }, &d[HEADER..]))
}

/// The sender's sequence counter (`net.sequence_number`, one per process).
#[derive(Clone, Debug, Default)]
pub struct Splitter {
    pub sequence: i32,
}

impl Splitter {
    /// `NET_SendLong`: the pieces for one datagram, or the datagram itself when no split is needed
    /// (`splitsize <= 10` or the datagram fits).
    pub fn split(&mut self, d: &[u8], splitsize: usize) -> Vec<Vec<u8>> {
        if splitsize <= HEADER || d.len() <= splitsize {
            return vec![d.to_vec()];
        }
        let body = splitsize - HEADER;
        self.sequence = self.sequence.wrapping_add(1);
        if self.sequence <= 0 {
            self.sequence = 1;
        }
        let count = d.len().div_ceil(body);
        d.chunks(body)
            .enumerate()
            .map(|(n, chunk)| {
                // `(packet_number << 8) + packet_count` into an unsigned short: wraps past 255 pieces.
                let id = ((n << 8) + count) as u16;
                let mut p = Vec::with_capacity(HEADER + chunk.len());
                p.extend_from_slice(&crate::packet::SPLIT.to_le_bytes());
                p.extend_from_slice(&self.sequence.to_le_bytes());
                p.extend_from_slice(&id.to_le_bytes());
                p.extend_from_slice(chunk);
                p
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitError {
    Short,
    Malformed { number: u8, count: u8 },
    Overflow,
    TooLarge(usize),
}

/// The client's reassembly state (`net.split`, `net.split_flags`).
#[derive(Clone, Debug)]
pub struct Reassembler {
    current: i32,
    count: i32,
    total: usize,
    flags: Vec<i32>,
    buffer: Vec<u8>,
}

impl Default for Reassembler {
    fn default() -> Self {
        Reassembler { current: -1, count: 0, total: 0, flags: vec![-1; MAX_SPLITS], buffer: vec![0; BUFFER] }
    }
}

impl Reassembler {
    /// `NET_GetLong` for protocol 49 with the client's split size: `Ok(Some(datagram))` when the
    /// last missing piece arrives.
    pub fn push(&mut self, d: &[u8], splitsize: usize) -> Result<Option<Vec<u8>>, SplitError> {
        if splitsize < HEADER || d.len() < HEADER {
            return Err(SplitError::Short);
        }
        let (h, body) = parse(d).ok_or(SplitError::Short)?;
        let (number, count) = (h.number as usize, h.count as usize);
        if count == 0 || number >= MAX_SPLITS || count > MAX_SPLITS || number >= count {
            return Err(SplitError::Malformed { number: h.number, count: h.count });
        }
        if self.current == -1 || h.sequence != self.current {
            self.current = h.sequence;
            self.count = count as i32;
            self.total = 0;
            self.flags.fill(-1);
        }
        let body_size = splitsize - HEADER;
        let offset = number * body_size;
        if offset + body.len() > self.buffer.len() {
            return Err(SplitError::Overflow);
        }
        if self.flags[number] != h.sequence {
            if number == count - 1 {
                self.total = body.len() + body_size * (count - 1);
            }
            self.count -= 1;
            self.flags[number] = h.sequence;
        }
        self.buffer[offset..offset + body.len()].copy_from_slice(body);
        if self.count <= 0 {
            self.current = -1;
            if self.total > self.buffer.len() {
                return Err(SplitError::TooLarge(self.total));
            }
            return Ok(Some(self.buffer[..self.total].to_vec()));
        }
        Ok(None)
    }
}
