// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's bit buffer (`engine/common/net_buffer.c`, `net_buffer.h`) in Rust, for stage S3.
//!
//! **Bit order.** Bit `i` of a buffer is bit `i % 8` of byte `i / 8`, least significant first.
//! The engine writes through little-endian 32-bit words, which gives the same order.
//!
//! **The writer reproduces the engine's bytes, including bits past the end.** Three details decide
//! the bytes on the wire beyond the values themselves:
//! - `MSG_WriteUBitLong` clears only the field's bits, then ORs the value in *without masking it to
//!   the field width*. A value wider than the field spills ones into the following bits of the same
//!   (and next) 32-bit word. Later writes clear their own bits, so the spill survives only past the
//!   last written bit, in the final byte. The default signed form writes `0x80000000 + v` for a
//!   negative `v`, so every negative `MSG_WriteShort` spills. Example: the engine's self-test
//!   vector ends in `0x7a`, whose top nibble is such a spill (`tests/bitio.rs`).
//! - `MSG_EndBitWriting` pads to a byte boundary by *seeking*, not writing, and `MSG_Clear` does not
//!   zero the buffer. Pad bits are therefore whatever the buffer held, possibly a previous packet.
//!   [`BitWriter::with_background`] models a reused buffer.
//! - The signed writers (`WriteChar/Short/Long`) follow the buffer's sign mode (`iAlternateSign`,
//!   set between `MSG_StartBitWriting` and `MSG_EndBitWriting`). The signed readers
//!   (`ReadChar/Short/Long`) always use the default form. The two are not symmetric inside a
//!   bit-writing section.
//!
//! So a decoder that wants to re-encode byte for byte must keep the bits it does not interpret (pad
//! and spill bits), not only the values.
//!
//! **Signed forms.** Default (GoldSrc): `n-1` magnitude bits (two's-complement low bits), then a
//! sign bit; a set sign means `-(2^(n-1) - low)`. Alternate: a sign bit first, then `|v|` in `n-1` bits.
//!
//! **Differences from the C, on purpose.** The reader returns an [`Overflow`] error instead of
//! returning 0 and setting a flag. It also does not reproduce `MSG_ReadUBitLong(8)`'s "end of
//! message" case (0 without an overflow when fewer than 8 bits are left). Callers check
//! [`BitReader::bits_left`] where the C relies on that.

#![forbid(unsafe_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow {
    /// Bit position of the failed read.
    pub at: usize,
    /// Bits requested.
    pub want: usize,
    /// End of the readable bits.
    pub end: usize,
}

impl std::fmt::Display for Overflow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "read of {} bits at bit {} past the end ({})", self.want, self.at, self.end)
    }
}

impl std::error::Error for Overflow {}

pub type Result<T> = core::result::Result<T, Overflow>;

/// `MSG_ReadString` stops after this many characters and leaves the rest unread.
pub const MAX_STRING: usize = 4095;

#[derive(Clone, Debug)]
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0, end: data.len() * 8 }
    }
    /// Only the first `bits` bits are readable (`MSG_StartReading` with a bit count).
    pub fn with_bits(data: &'a [u8], bits: usize) -> Self {
        BitReader { data, pos: 0, end: bits.min(data.len() * 8) }
    }
    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn end(&self) -> usize {
        self.end
    }
    pub fn bits_left(&self) -> usize {
        self.end - self.pos
    }
    pub fn data(&self) -> &'a [u8] {
        self.data
    }
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        if pos > self.end {
            return Err(Overflow { at: pos, want: 0, end: self.end });
        }
        self.pos = pos;
        Ok(())
    }
    fn need(&self, n: usize) -> Result<()> {
        if self.pos + n > self.end {
            Err(Overflow { at: self.pos, want: n, end: self.end })
        } else {
            Ok(())
        }
    }
    pub fn bit(&mut self) -> Result<bool> {
        self.need(1)?;
        let b = self.data[self.pos >> 3] >> (self.pos & 7) & 1 != 0;
        self.pos += 1;
        Ok(b)
    }
    /// `MSG_ReadUBitLong`: `n` (1..=32) bits as an unsigned value.
    pub fn ubits(&mut self, n: u32) -> Result<u32> {
        assert!((1..=32).contains(&n), "bit count {n}");
        self.need(n as usize)?;
        let mut v = 0u64;
        for i in 0..n as usize {
            let p = self.pos + i;
            v |= ((self.data[p >> 3] >> (p & 7) & 1) as u64) << i;
        }
        self.pos += n as usize;
        Ok(v as u32)
    }
    /// `MSG_ReadSBitLong` in the default form.
    pub fn sbits(&mut self, n: u32) -> Result<i32> {
        let start = self.pos;
        let low = if n > 1 { self.ubits(n - 1)? as i64 } else { 0 };
        let neg = self.bit().inspect_err(|_| self.pos = start)?;
        Ok(if neg { -((1i64 << (n - 1)) - low) } else { low } as i32)
    }
    /// `MSG_ReadSBitLong` in the alternate form (sign first).
    pub fn sbits_alt(&mut self, n: u32) -> Result<i32> {
        let start = self.pos;
        let neg = self.bit()?;
        let m = if n > 1 { self.ubits(n - 1).inspect_err(|_| self.pos = start)? as i32 } else { 0 };
        Ok(if neg { m.wrapping_neg() } else { m })
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.ubits(8)? as u8)
    }
    pub fn char(&mut self) -> Result<i8> {
        Ok(self.sbits(8)? as i8)
    }
    pub fn word(&mut self) -> Result<u16> {
        Ok(self.ubits(16)? as u16)
    }
    pub fn short(&mut self) -> Result<i16> {
        Ok(self.sbits(16)? as i16)
    }
    pub fn dword(&mut self) -> Result<u32> {
        self.ubits(32)
    }
    pub fn long(&mut self) -> Result<i32> {
        self.sbits(32)
    }
    pub fn float(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.ubits(32)?))
    }
    pub fn bytes(&mut self, n: usize) -> Result<Vec<u8>> {
        self.need(n * 8)?;
        (0..n).map(|_| self.byte()).collect()
    }
    /// `MSG_ReadBits`: `n` bits into `n.div_ceil(8)` bytes. Whole bytes first; a final partial byte
    /// holds only the remaining bits (the read masks them), so its high bits are zero.
    pub fn read_bits(&mut self, n: usize) -> Result<Vec<u8>> {
        self.need(n)?;
        let mut out = Vec::with_capacity(n.div_ceil(8));
        for _ in 0..n / 8 {
            out.push(self.ubits(8)? as u8);
        }
        if n % 8 != 0 {
            out.push(self.ubits((n % 8) as u32)? as u8);
        }
        Ok(out)
    }
    /// `MSG_ReadString`, as raw bytes without the NUL. The C also turns `%` into `.` in its copy;
    /// that is a display concern and is not done here.
    pub fn string(&mut self) -> Result<Vec<u8>> {
        let mut s = Vec::new();
        while s.len() < MAX_STRING {
            match self.byte()? {
                0 => break,
                c => s.push(c),
            }
        }
        Ok(s)
    }
    /// `MSG_ReadBitAngle`: folded into -180..=180.
    pub fn bit_angle(&mut self, n: u32) -> Result<f32> {
        let shift = (1u32 << n) as f32;
        let v = self.ubits(n)? as f32 * (360.0f32 / shift);
        Ok(if v < -180.0 {
            v + 360.0
        } else if v > 180.0 {
            v - 360.0
        } else {
            v
        })
    }
    /// `MSG_ReadCoord` without `ENGINE_WRITE_LARGE_COORD`: a short in eighths of a unit.
    pub fn coord(&mut self) -> Result<f32> {
        Ok(self.short()? as f32 * (1.0f32 / 8.0))
    }
}

/// A writer with the engine's exact semantics, over a buffer of fixed capacity.
#[derive(Clone, Debug)]
pub struct BitWriter {
    /// Capacity plus 4 spare bytes: the C reads and writes whole 32-bit words, and the spill of a
    /// write near the end reaches into the next word.
    buf: Vec<u8>,
    cap_bits: usize,
    pos: usize,
    overflow: bool,
    alternate_sign: u32,
}

impl BitWriter {
    /// A zero-filled buffer of `bytes` capacity.
    pub fn new(bytes: usize) -> Self {
        Self::with_background(vec![0; bytes])
    }
    /// A buffer that already holds `background` (a reused engine buffer); its length is the capacity.
    pub fn with_background(background: Vec<u8>) -> Self {
        let cap_bits = background.len() * 8;
        let mut buf = background;
        buf.resize(buf.len().div_ceil(4) * 4 + 4, 0);
        BitWriter { buf, cap_bits, pos: 0, overflow: false, alternate_sign: 0 }
    }
    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn overflowed(&self) -> bool {
        self.overflow
    }
    /// The whole buffer, including bits past the write position.
    pub fn data(&self) -> &[u8] {
        &self.buf[..self.cap_bits / 8]
    }
    /// `MSG_GetNumBytesWritten`: the write position in whole bytes, rounded up.
    pub fn bytes_written(&self) -> usize {
        self.pos.div_ceil(8)
    }
    /// The capacity in bits (`nDataBits`).
    pub fn capacity_bits(&self) -> usize {
        self.cap_bits
    }
    /// `MSG_Clear`: back to the start and no overflow. The contents stay, as in the C.
    pub fn clear(&mut self) {
        self.pos = 0;
        self.overflow = false;
    }
    /// The whole buffer back (capacity bytes), for a caller that keeps it between uses.
    pub fn into_data(mut self) -> Vec<u8> {
        self.buf.truncate(self.cap_bits / 8);
        self.buf
    }
    /// The bytes the engine would send: `MSG_GetNumBytesWritten`, rounded up to whole bytes.
    pub fn finish(mut self) -> Vec<u8> {
        self.buf.truncate(self.pos.div_ceil(8));
        self.buf
    }
    fn check(&mut self, n: usize) -> bool {
        if self.pos + n > self.cap_bits {
            self.overflow = true;
        }
        !self.overflow
    }
    fn word(&self, i: usize) -> u32 {
        u32::from_le_bytes(self.buf[i * 4..i * 4 + 4].try_into().unwrap())
    }
    fn set_word(&mut self, i: usize, v: u32) {
        self.buf[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    /// `MSG_WriteUBitLong`: `n` (1..=32) bits of `data`, *not masked* to `n` bits (see the crate docs).
    pub fn write_ubits(&mut self, data: u32, n: u32) {
        assert!((1..=32).contains(&n), "bit count {n}");
        if !self.check(n as usize) {
            self.pos = self.cap_bits;
            return;
        }
        // Mask that clears bits [shift, shift + n) of a word (BitWriteMasks in the C).
        let clear = |shift: u32, n: u32| -> u32 {
            let field = if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
            !(field.checked_shl(shift).unwrap_or(0))
        };
        let i = self.pos >> 5;
        let shift = (self.pos & 31) as u32;
        let w = self.word(i) & clear(shift, n) | data.checked_shl(shift).unwrap_or(0);
        self.set_word(i, w);
        let written = 32 - shift;
        if written < n {
            let left = n - written;
            let rest = data >> written;
            let w2 = self.word(i + 1) & clear(0, left) | rest;
            self.set_word(i + 1, w2);
        }
        self.pos += n as usize;
    }
    /// `MSG_WriteOneBit`: sets or clears exactly one bit.
    pub fn write_bit(&mut self, b: bool) {
        if !self.check(1) {
            return;
        }
        let (byte, bit) = (self.pos >> 3, self.pos & 7);
        if b {
            self.buf[byte] |= 1 << bit;
        } else {
            self.buf[byte] &= !(1 << bit);
        }
        self.pos += 1;
    }
    /// `MSG_WriteSBitLong` in the buffer's current sign mode.
    ///
    /// **Deliberate deviation (S3 task 7, found by fuzzing):** for `n == 1` the engine calls
    /// `MSG_WriteUBitLong` with 0 bits, which is undefined behaviour in a release build (the
    /// `Assert` at `net_buffer.c:312` is compiled out, and `BitWriteMasks[..][nBitsLeft - 1]`
    /// indexes `[-1]`, `:323`). Here no magnitude bits are written, which is what
    /// [`BitReader::sbits`] reads back. Only a signed 1-bit delta field gets here; the server's
    /// `delta.lst` has none (its signed fields are 8 to 21 bits wide).
    pub fn write_sbits(&mut self, v: i32, n: u32) {
        let magnitude = |w: &mut Self, m: u32| {
            if n > 1 {
                w.write_ubits(m, n - 1);
            }
        };
        if self.alternate_sign > 0 {
            self.write_bit(v < 0);
            magnitude(self, v.unsigned_abs());
        } else if v < 0 {
            magnitude(self, 0x8000_0000u32.wrapping_add(v as u32));
            self.write_bit(true);
        } else {
            magnitude(self, v as u32);
            self.write_bit(false);
        }
    }
    /// `MSG_StartBitWriting`: signed values use the alternate form until the matching end.
    pub fn start_bit_writing(&mut self) {
        self.alternate_sign += 1;
    }
    /// `MSG_EndBitWriting`: leaves the sign mode and skips (does not write) to the next byte.
    pub fn end_bit_writing(&mut self) {
        self.alternate_sign = self.alternate_sign.saturating_sub(1);
        if self.pos & 7 != 0 {
            let to = (self.pos | 7) + 1;
            if to <= self.cap_bits {
                self.pos = to;
            }
        }
    }
    /// The C functions take an `int`: out-of-range values spill exactly as in the engine.
    pub fn write_char(&mut self, v: i32) {
        self.write_sbits(v, 8)
    }
    pub fn write_byte(&mut self, v: i32) {
        self.write_ubits(v as u32, 8)
    }
    pub fn write_short(&mut self, v: i32) {
        self.write_sbits(v, 16)
    }
    pub fn write_word(&mut self, v: i32) {
        self.write_ubits(v as u32, 16)
    }
    pub fn write_long(&mut self, v: i32) {
        self.write_sbits(v, 32)
    }
    pub fn write_dword(&mut self, v: u32) {
        self.write_ubits(v, 32)
    }
    pub fn write_float(&mut self, v: f32) {
        self.write_ubits(v.to_bits(), 32)
    }
    /// Moves the write position, like `MSG_StartWriting` with a start bit or `MSG_SeekToBit`
    /// (`SEEK_SET`). Positions past the capacity are refused.
    pub fn seek(&mut self, pos: usize) -> bool {
        if pos > self.cap_bits {
            return false;
        }
        self.pos = pos;
        true
    }
    /// `MSG_WriteBits`: the first `n` bits of `src`. Whole bytes are written as values; a final
    /// partial byte is written *unmasked*, as the C does, so its bits above `n % 8` spill past the
    /// write position (they survive only if nothing is written after them).
    pub fn write_bits(&mut self, src: &[u8], n: usize) {
        assert!(n <= src.len() * 8, "{n} bits from {} bytes", src.len());
        for &b in &src[..n / 8] {
            self.write_ubits(b as u32, 8);
        }
        if n % 8 != 0 {
            self.write_ubits(src[n / 8] as u32, (n % 8) as u32);
        }
    }
    /// `MSG_WriteBytes`. The C goes byte by byte, then by words; the bits are the same.
    pub fn write_bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.write_ubits(x as u32, 8);
        }
    }
    /// `MSG_WriteString`: the bytes and a NUL (a single NUL for an empty string).
    pub fn write_string(&mut self, s: &[u8]) {
        self.write_bytes(s);
        self.write_ubits(0, 8);
    }
    /// `MSG_WriteBitAngle`: `fmod` in double, then float arithmetic, truncation, masking.
    pub fn write_bit_angle(&mut self, angle: f32, n: u32) {
        let shift = 1u32 << n;
        let mut a = (angle as f64 % 360.0) as f32;
        if a < 0.0 {
            a += 360.0;
        }
        let d = ((a * shift as f32) / 360.0f32) as i32 & (shift - 1) as i32;
        self.write_ubits(d as u32, n);
    }
    /// `MSG_WriteCoord` without `ENGINE_WRITE_LARGE_COORD`: `(int)(v * 8)` as a short.
    pub fn write_coord(&mut self, v: f32) {
        self.write_short((v * 8.0f32) as i32)
    }
}

/// `MSG_ExciseBits` on a buffer holding `total` meaningful bits: removes `count` bits at `start` by
/// moving the tail down one bit at a time, and returns the new bit count (`total - count`).
/// As in the C, the bits after the new end keep their old values.
pub fn excise_bits(data: &mut [u8], total: usize, start: usize, count: usize) -> usize {
    assert!(start + count <= total && total <= data.len() * 8, "excise {start}+{count} of {total}");
    for i in 0..total - start - count {
        let from = start + count + i;
        let to = start + i;
        let bit = data[from >> 3] >> (from & 7) & 1;
        if bit != 0 {
            data[to >> 3] |= 1 << (to & 7);
        } else {
            data[to >> 3] &= !(1 << (to & 7));
        }
    }
    total - count
}
