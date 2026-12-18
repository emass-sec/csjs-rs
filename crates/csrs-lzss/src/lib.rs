// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's LZSS (`engine/common/common.c:182-482`) in Rust, for stage S3.
//!
//! The netchan uses it for every remote client, in both directions (`sv_client.c:489-490`,
//! `cl_main.c:1711-1712`): fragment buffers (`net_chan.c:855-866`) and split packets
//! (`net_chan.c:679-692`) are compressed when that makes them smaller.
//!
//! **Format.**
//! - Header: `"LZSS"`, then the uncompressed size as a little-endian `u32`.
//! - Then groups of up to 8 tokens, each group led by a command byte. The command byte holds one
//!   flag per token, least significant bit first: 1 for a match, 0 for a literal byte.
//! - A match is two bytes: the high 8 bits of `distance - 1`, then its low 4 bits over `length - 1`.
//!   - Distance is 1..=4096 back from the current output position, and may overlap the output.
//!   - Length is 3..=16.
//! - A match token whose length nibble is 0 (length 1) ends the stream. The compressor writes it
//!   as two zero bytes, with its flag in the last command byte.
//!
//! This is not the Okumura format of the `lzss` crate, whose flag 1 means a literal, whose offsets
//! are absolute ring positions, and which has no header or terminator (`docs/s3-results.md`).
//!
//! **The compressor reproduces the engine's bytes.** For each position the engine walks a
//! per-first-byte chain of the last 4096 positions, newest first. It keeps the first strictly
//! longest match and stops early at a full 16-byte match. A match shorter than 3 becomes a
//! literal. It gives up (returns `None`) once the output reaches `input length - 16` bytes, and
//! does not compress inputs of 16 bytes or fewer. The callers also drop a result that is not
//! smaller than the input.
//!
//! The engine's chain nodes are indexed by the source *address* modulo 4096. Positions are
//! inserted in order, so the node a new position replaces is always the one 4096 positions back,
//! whatever the buffer's alignment. Here the chains hold positions, with the same eviction.

#![forbid(unsafe_code)]
use std::collections::VecDeque;

pub const MAGIC: &[u8; 4] = b"LZSS";
pub const HEADER: usize = 8;
pub const WINDOW: usize = 4096;
pub const LOOKAHEAD: usize = 16;
pub const MIN_MATCH: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Shorter than a header plus one byte, or no `"LZSS"` id (`LZSS_IsCompressed` is false).
    NotCompressed,
    /// The header's size is 0 or more than the caller allows.
    BadSize { size: u32, max: usize },
    /// The input ended inside a token. The engine reads one byte past the end in one of these
    /// cases (a match token starting on the last byte); this reader stops instead.
    Truncated { at: usize },
    /// A match reaching before the start of the output.
    BadDistance { at: usize, distance: usize, produced: usize },
    /// More output than the header's size.
    Overrun { at: usize },
    /// The terminator came before the header's size was reached.
    Short { produced: usize, size: u32 },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

/// `LZSS_IsCompressed`.
pub fn is_compressed(input: &[u8]) -> bool {
    input.len() > HEADER && &input[..4] == MAGIC
}

/// `LZSS_GetActualSize`: the header's size, if the input is compressed.
pub fn actual_size(input: &[u8]) -> Option<u32> {
    is_compressed(input).then(|| u32::from_le_bytes(input[4..8].try_into().unwrap()))
}

/// The result of [`decompress`]: the data, and where the terminator ended. Bytes after `end` are
/// ignored by the engine; a re-encoder must know about them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub data: Vec<u8>,
    pub end: usize,
}

/// `LZSS_Decompress`, with `max_out` as the engine's output buffer size.
pub fn decompress(input: &[u8], max_out: usize) -> Result<Decoded, Error> {
    let size = actual_size(input).ok_or(Error::NotCompressed)?;
    if size == 0 || size as usize > max_out {
        return Err(Error::BadSize { size, max: max_out });
    }
    let size_us = size as usize;
    let mut out = Vec::with_capacity(size_us);
    let mut at = HEADER;
    let mut cmd = 0u8;
    let mut n = 0u32;
    loop {
        if n == 0 {
            cmd = *input.get(at).ok_or(Error::Truncated { at })?;
            at += 1;
        }
        n = (n + 1) & 7;
        if cmd & 1 != 0 {
            let (hi, lo) = match input.get(at..at + 2) {
                Some(b) => (b[0] as usize, b[1] as usize),
                None => return Err(Error::Truncated { at }),
            };
            let distance = ((hi << 4) | (lo >> 4)) + 1;
            let count = (lo & 0x0f) + 1;
            if count == 1 {
                at += 2;
                break;
            }
            if out.len() + count > size_us {
                return Err(Error::Overrun { at });
            }
            if distance > out.len() {
                return Err(Error::BadDistance { at, distance, produced: out.len() });
            }
            let from = out.len() - distance;
            for i in 0..count {
                out.push(out[from + i]);
            }
            at += 2;
        } else {
            if out.len() + 1 > size_us {
                return Err(Error::Overrun { at });
            }
            out.push(*input.get(at).ok_or(Error::Truncated { at })?);
            at += 1;
        }
        cmd >>= 1;
    }
    if out.len() != size_us {
        return Err(Error::Short { produced: out.len(), size });
    }
    Ok(Decoded { data: out, end: at })
}

/// `LZSS_Compress`: the engine's exact output, or `None` where the engine returns NULL (input of
/// 16 bytes or fewer, or the output reached `input.len() - 16` bytes).
pub fn compress(input: &[u8]) -> Option<Vec<u8>> {
    let n = input.len();
    if n <= HEADER + 8 {
        return None;
    }
    let limit = n - HEADER - 8;
    let mut out = Vec::with_capacity(n);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(n as u32).to_le_bytes());
    // chains[b]: positions whose byte is b, newest first; at most the last WINDOW positions overall.
    let mut chains: Vec<VecDeque<usize>> = vec![VecDeque::new(); 256];
    let mut p = 0usize;
    let mut cmd_at = 0usize;
    let mut put = 0u32;
    while p < n {
        let look = (n - p).min(LOOKAHEAD);
        let (mut best_len, mut best_pos) = (0usize, 0usize);
        for &q in &chains[input[p] as usize] {
            let mut m = 0;
            while m < look && input[q + m] == input[p + m] {
                m += 1;
            }
            if m > best_len {
                best_len = m;
                best_pos = q;
            }
            if m == look {
                break;
            }
        }
        if put == 0 {
            cmd_at = out.len();
            out.push(0);
        }
        put = (put + 1) & 7;
        let len = if best_len >= MIN_MATCH {
            out[cmd_at] = (out[cmd_at] >> 1) | 0x80;
            let d = p - best_pos - 1;
            out.push((d >> 4) as u8);
            out.push(((d << 4) as u8) | (best_len - 1) as u8);
            best_len
        } else {
            out[cmd_at] >>= 1;
            out.push(input[p]);
            1
        };
        for _ in 0..len {
            if p >= WINDOW {
                let old = p - WINDOW;
                let evicted = chains[input[old] as usize].pop_back();
                debug_assert_eq!(evicted, Some(old));
            }
            chains[input[p] as usize].push_front(p);
            p += 1;
        }
        if out.len() >= limit {
            return None;
        }
    }
    if put == 0 {
        out.push(0x01);
    } else {
        out[cmd_at] = ((out[cmd_at] >> 1) | 0x80) >> (7 - put);
    }
    out.extend_from_slice(&[0, 0]);
    Some(out)
}
