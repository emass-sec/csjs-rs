// SPDX-License-Identifier: GPL-3.0-or-later
//! One field: compare, encode, read, copy (`net_encode.c:995-1454`).
//!
//! The four engine functions test the type flags in different orders, and each keeps its own
//! arithmetic. They are reproduced one by one rather than unified, because the differences are
//! observable:
//! - **Compare** (`Delta_CompareField`) decides "changed". Integers are compared *after* the
//!   multiplier and clamping, so two values that encode alike compare equal. Floats and angles are
//!   compared by their raw bits, so `0.0` and `-0.0` differ, and a change smaller than the field's
//!   resolution is still sent. `DT_TIMEWINDOW_8` rounds `value * 100.0` in double;
//!   `DT_TIMEWINDOW_BIG` rounds `value * multiplier` in *float*.
//! - **Encode** (`Delta_WriteField_`) turns the value into the integer the bit writer gets
//!   ([`Raw`]). Unsigned fields are clamped only from above, so a negative value reaches
//!   `MSG_WriteUBitLong` unmasked and its high bits spill (csrs-bitio); the spill is overwritten
//!   by whatever is written next.
//! - **Read** (`Delta_ReadField_`) divides by the multiplier and multiplies by the post-multiplier.
//!   For integer fields both happen in float through an *unsigned* integer, so a negative value with a
//!   multiplier does not come back negative (see [`crate::num`]). Strings go through
//!   `MSG_ReadString`, which turns `%` into `.`, then `Q_strncpy`, which leaves the bytes after the
//!   terminator untouched.
//! - **Copy** (`Delta_CopyField`) copies an unchanged field at the width its flags name.
//!
//! A field with no type flag at all compares equal, so it is never sent, and is not copied.

use crate::num::{f32_to_i32, f32_to_u32, f64_to_i32, q_equal_1_f64, q_equal_f32, q_rint_f32, q_rint_f64};
use crate::table::*;
use csrs_bitio::{BitReader, BitWriter, Overflow};

/// The integer (or string) the engine hands the bit writer for a field, or reads back: what the
/// wire carries, before any multiplier is undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Raw {
    /// `MSG_WriteUBitLong` / `MSG_ReadUBitLong` (also angles).
    U(u32),
    /// `MSG_WriteSBitLong` / `MSG_ReadSBitLong`.
    S(i32),
    /// `MSG_WriteString` / `MSG_ReadString`: the bytes on the wire (before `%` becomes `.`), and
    /// whether a terminator was read (the reader stops after 4095 bytes without one).
    Str { bytes: Vec<u8>, terminated: bool },
    /// A field without a type flag: nothing is written.
    Nothing,
}

impl Raw {
    /// The value as the reader would see it: integers masked to the field width.
    pub fn as_read(&self, bits: u32) -> Raw {
        match *self {
            Raw::U(v) => Raw::U(if bits >= 32 { v } else { v & ((1u32 << bits) - 1) }),
            Raw::S(v) => {
                // The default signed form keeps the low `bits-1` bits and a sign.
                let mut w = BitWriter::new(8);
                w.write_sbits(v, bits);
                Raw::S(BitReader::new(w.data()).sbits(bits).unwrap())
            }
            ref r => r.clone(),
        }
    }
}

fn get_u32(b: &[u8], o: usize, n: usize) -> u32 {
    let mut v = [0u8; 4];
    v[..n].copy_from_slice(&b[o..o + n]);
    u32::from_le_bytes(v)
}

fn put(b: &mut [u8], o: usize, n: usize, v: u32) {
    b[o..o + n].copy_from_slice(&v.to_le_bytes()[..n]);
}

/// A field read as the C reads `*(int8_t *)` and friends: `n` bytes, sign- or zero-extended.
fn load(b: &[u8], o: usize, n: usize, signed: bool) -> u32 {
    let v = get_u32(b, o, n);
    match (n, signed) {
        (1, true) => v as u8 as i8 as i32 as u32,
        (2, true) => v as u16 as i16 as i32 as u32,
        _ => v,
    }
}

/// A C string starting at `o`, up to its terminator. The C does not stop at the field's end; this
/// stops at the end of the struct.
pub(crate) fn cstr(b: &[u8], o: usize) -> &[u8] {
    let s = &b[o..];
    &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]
}

/// `Q_strncpy( dst, src, size )`: at most `size - 1` bytes and a terminator; the rest of the
/// destination is left as it was.
fn strncpy(b: &mut [u8], o: usize, src: &[u8], size: usize) {
    if size == 0 {
        return;
    }
    let n = src.len().min(size - 1);
    b[o..o + n].copy_from_slice(&src[..n]);
    b[o + n] = 0;
}

/// `Delta_ClampIntegerField`.
pub fn clamp(v: i32, signbit: bool, bits: u32) -> i32 {
    if bits < 32 {
        let signbits = bits - signbit as u32;
        let maxnum = ((1i64 << signbits) - 1) as i32;
        if v > maxnum {
            return maxnum;
        }
        if signbit && (v as i64) < -(maxnum as i64) - 1 {
            return (-(maxnum as i64) - 1) as i32;
        }
    }
    v
}

fn int_width(flags: u32) -> Option<usize> {
    if flags & DT_BYTE != 0 {
        Some(1)
    } else if flags & DT_SHORT != 0 {
        Some(2)
    } else if flags & DT_INTEGER != 0 {
        Some(4)
    } else {
        None
    }
}

/// `Delta_CompareField` for an active field: true when the field counts as unchanged.
pub fn equal(f: &Field, from: &[u8], to: &[u8]) -> bool {
    let signed = f.flags & DT_SIGNED != 0;
    let o = f.offset;
    if let Some(n) = int_width(f.flags) {
        let mut a = load(from, o, n, signed) as i32;
        let mut b = load(to, o, n, signed) as i32;
        if !q_equal_f32(f.mul, 1.0) {
            a = f32_to_i32(a as f32 * f.mul);
            b = f32_to_i32(b as f32 * f.mul);
        }
        return clamp(a, signed, f.bits) == clamp(b, signed, f.bits);
    }
    let fl = |b: &[u8]| f32::from_bits(get_u32(b, o, 4));
    if f.flags & (DT_ANGLE | DT_FLOAT) != 0 {
        get_u32(from, o, 4) == get_u32(to, o, 4)
    } else if f.flags & DT_TIMEWINDOW_8 != 0 {
        q_rint_f64(fl(from) as f64 * 100.0) == q_rint_f64(fl(to) as f64 * 100.0)
    } else if f.flags & DT_TIMEWINDOW_BIG != 0 {
        q_rint_f32(fl(from) * f.mul) == q_rint_f32(fl(to) * f.mul)
    } else if f.flags & DT_STRING != 0 {
        cstr(from, o) == cstr(to, o)
    } else {
        true
    }
}

/// `MSG_WriteBitAngle`'s integer: `fmod` in double, float scaling, truncation, masking.
fn angle_raw(angle: f32, bits: u32) -> u32 {
    let shift = 1u32.wrapping_shl(bits);
    let mut a = (angle as f64 % 360.0) as f32;
    if a < 0.0 {
        a += 360.0;
    }
    (f32_to_i32((a * shift as f32) / 360.0) as u32) & shift.wrapping_sub(1)
}

/// `Delta_WriteField_` up to the bit writer: the value the engine would write for `to`.
pub fn encode(f: &Field, to: &[u8], timebase: f64) -> Raw {
    let signed = f.flags & DT_SIGNED != 0;
    let o = f.offset;
    let fl = f32::from_bits(get_u32(to, o, 4.min(to.len() - o)));
    let out = |v: u32| if signed { Raw::S(v as i32) } else { Raw::U(v) };
    if let Some(n) = int_width(f.flags) {
        let mut v = load(to, o, n, signed);
        if !q_equal_1_f64(f.mul) {
            v = f32_to_u32(v as f32 * f.mul);
        }
        out(clamp(v as i32, signed, f.bits) as u32)
    } else if f.flags & DT_FLOAT != 0 {
        let v = f64_to_i32(fl as f64 * f.mul as f64);
        out(clamp(v, signed, f.bits) as u32)
    } else if f.flags & DT_ANGLE != 0 {
        Raw::U(angle_raw(fl, f.bits))
    } else if f.flags & DT_TIMEWINDOW_8 != 0 {
        Raw::S(clamp(q_rint_f64((timebase - fl as f64) * 100.0), true, f.bits))
    } else if f.flags & DT_TIMEWINDOW_BIG != 0 {
        Raw::S(clamp(q_rint_f64((timebase - fl as f64) * f.mul as f64), true, f.bits))
    } else if f.flags & DT_STRING != 0 {
        Raw::Str { bytes: cstr(to, o).to_vec(), terminated: true }
    } else {
        Raw::Nothing
    }
}

/// The bit writer call for a [`Raw`] value, exactly as the engine makes it.
pub fn write_raw(w: &mut BitWriter, f: &Field, raw: &Raw) {
    match raw {
        Raw::U(v) => w.write_ubits(*v, f.bits),
        Raw::S(v) => w.write_sbits(*v, f.bits),
        Raw::Str { bytes, terminated } => {
            w.write_bytes(bytes);
            if *terminated {
                w.write_ubits(0, 8);
            }
        }
        Raw::Nothing => {}
    }
}

/// `MSG_ReadString` on the raw bytes: up to 4095 bytes or a terminator.
fn read_string(r: &mut BitReader) -> Result<(Vec<u8>, bool), Overflow> {
    let mut s = Vec::new();
    while s.len() < csrs_bitio::MAX_STRING {
        match r.byte()? {
            0 => return Ok((s, true)),
            c => s.push(c),
        }
    }
    Ok((s, false))
}

/// `Delta_ReadField_`: reads one changed field into `to` and returns the raw value.
pub fn read(r: &mut BitReader, f: &Field, to: &mut [u8], timebase: f64) -> Result<Raw, Overflow> {
    let signed = f.flags & DT_SIGNED != 0;
    let o = f.offset;
    let read_int = |r: &mut BitReader| -> Result<(u32, Raw), Overflow> {
        Ok(if signed {
            let v = r.sbits(f.bits)?;
            (v as u32, Raw::S(v))
        } else {
            let v = r.ubits(f.bits)?;
            (v, Raw::U(v))
        })
    };
    if let Some(n) = int_width(f.flags) {
        let (mut v, raw) = read_int(r)?;
        if !q_equal_1_f64(f.mul) {
            v = f32_to_u32(v as f32 / f.mul);
        }
        if !q_equal_1_f64(f.post_mul) {
            v = f32_to_u32(v as f32 * f.post_mul);
        }
        put(to, o, n, v);
        Ok(raw)
    } else if f.flags & DT_FLOAT != 0 {
        let (v, raw) = read_int(r)?;
        let mut x = if signed { v as i32 as f32 } else { v as f32 };
        if !q_equal_1_f64(f.mul) {
            x /= f.mul;
        }
        if !q_equal_1_f64(f.post_mul) {
            x *= f.post_mul;
        }
        put(to, o, 4, x.to_bits());
        Ok(raw)
    } else if f.flags & DT_ANGLE != 0 {
        // MSG_ReadBitAngle: `(float)( 1 << numbits )` and `(float)i` with an int i.
        let v = r.ubits(f.bits)?;
        let shift = 1i32.wrapping_shl(f.bits) as f32;
        let mut a = v as i32 as f32 * (360.0f32 / shift);
        if a < -180.0 {
            a += 360.0;
        } else if a > 180.0 {
            a -= 360.0;
        }
        put(to, o, 4, a.to_bits());
        Ok(Raw::U(v))
    } else if f.flags & (DT_TIMEWINDOW_8 | DT_TIMEWINDOW_BIG) != 0 {
        let v = r.sbits(f.bits)?;
        let m = if f.flags & DT_TIMEWINDOW_8 != 0 { 100.0 } else { f.mul as f64 };
        let t = ((timebase * m - v as f64) / m) as f32;
        put(to, o, 4, t.to_bits());
        Ok(Raw::S(v))
    } else if f.flags & DT_STRING != 0 {
        let (bytes, terminated) = read_string(r)?;
        let shown: Vec<u8> = bytes.iter().map(|&c| if c == b'%' { b'.' } else { c }).collect();
        strncpy(to, o, &shown, f.size);
        Ok(Raw::Str { bytes, terminated })
    } else {
        Ok(Raw::Nothing)
    }
}

/// `Delta_CopyField`: an unchanged field from `from` into `to`.
pub fn copy(f: &Field, from: &[u8], to: &mut [u8]) {
    let o = f.offset;
    if let Some(n) = int_width(f.flags) {
        to[o..o + n].copy_from_slice(&from[o..o + n]);
    } else if f.flags & (DT_FLOAT | DT_ANGLE | DT_TIMEWINDOW_8 | DT_TIMEWINDOW_BIG) != 0 {
        to[o..o + 4].copy_from_slice(&from[o..o + 4]);
    } else if f.flags & DT_STRING != 0 {
        let src = cstr(from, o).to_vec();
        strncpy(to, o, &src, f.size);
    }
}
