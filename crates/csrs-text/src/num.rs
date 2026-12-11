// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's number parsers (`public/crtlib.c:53-200`), which differ from C's `atoi`/`atof`:
//! - only spaces are skipped first (not tabs);
//! - one `-` sign, no `+`;
//! - `0x`/`0X` reads hexadecimal and `'c` reads a character code, in both [`atoi`] and [`atof`];
//! - [`atof`] has no exponent: it accumulates digits in a double, remembers the last `.`, then divides by ten
//!   once per digit after it, and rounds to `float` at the end;
//! - overflow wraps (two's complement, as the reference build behaves).
//!
//! A zero byte or the end of the slice ends the text.

fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Skip spaces, read the sign. `None` for an empty text (the engine returns 0).
fn start(s: &[u8]) -> Option<(i32, &[u8])> {
    let n = s.iter().take_while(|&&b| b == b' ').count();
    let s = &s[n..];
    match at(s, 0) {
        0 => None,
        b'-' => Some((-1, &s[1..])),
        _ => Some((1, s)),
    }
}

/// `Q_atoi_hex` (`crtlib.c:54-68`): skips `0x` if present.
fn hex(sign: i32, s: &[u8]) -> i32 {
    let mut i = if at(s, 0) == b'0' && matches!(at(s, 1), b'x' | b'X') { 2 } else { 0 };
    let mut val: i32 = 0;
    loop {
        let c = at(s, i);
        i += 1;
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => return val.wrapping_mul(sign),
        };
        val = (val << 4).wrapping_add(i32::from(d));
    }
}

/// `Q_atoi_character` (`crtlib.c:70-73`): the byte after the quote, read as a signed `char` (i386).
fn character(sign: i32, s: &[u8]) -> i32 {
    sign.wrapping_mul(i32::from(at(s, 1) as i8))
}

fn is_hex(s: &[u8]) -> bool {
    at(s, 0) == b'0' && matches!(at(s, 1), b'x' | b'X')
}

/// `Q_atoi` (`crtlib.c:87-123`).
pub fn atoi(s: &[u8]) -> i32 {
    let Some((sign, s)) = start(s) else { return 0 };
    if is_hex(s) {
        return hex(sign, s);
    }
    if at(s, 0) == b'\'' {
        return character(sign, s);
    }
    let mut val: i32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            break;
        }
        val = val.wrapping_mul(10).wrapping_add(i32::from(c)).wrapping_sub(i32::from(b'0'));
    }
    val.wrapping_mul(sign)
}

/// `Q_atof` (`crtlib.c:125-181`).
pub fn atof(s: &[u8]) -> f32 {
    let Some((sign, s)) = start(s) else { return 0.0 };
    if is_hex(s) {
        return hex(sign, s) as f32;
    }
    if at(s, 0) == b'\'' {
        return character(sign, s) as f32;
    }
    let mut val: f64 = 0.0;
    let mut decimal: i32 = -1;
    let mut total: i32 = 0;
    for &c in s {
        if c == b'.' {
            decimal = total;
            continue;
        }
        if !c.is_ascii_digit() {
            break;
        }
        // `val * 10 + c - '0'`: C evaluates left to right in double.
        val = val * 10.0 + f64::from(c) - f64::from(b'0');
        total += 1;
    }
    if decimal != -1 {
        while total > decimal {
            val /= 10.0;
            total -= 1;
        }
    }
    (val * f64::from(sign)) as f32
}

/// `Q_atov` (`crtlib.c:183-200`): up to `N` numbers separated by single spaces. Each number is read with
/// [`atof`] from just after the previous space, so two spaces in a row make the next number repeat
/// (`"1  2 3"` reads 1, 2, 2). Missing numbers are 0.
pub fn atov<const N: usize>(s: &[u8]) -> [f32; N] {
    let s = crate::cstr(s);
    let mut v = [0.0; N];
    let (mut pstr, mut pfront) = (0, 0);
    for x in v.iter_mut() {
        *x = atof(&s[pfront..]);
        while pstr < s.len() && s[pstr] != b' ' {
            pstr += 1;
        }
        if pstr >= s.len() {
            break;
        }
        pstr += 1;
        pfront = pstr;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers() {
        assert_eq!(atoi(b"42"), 42);
        assert_eq!(atoi(b"  -17x"), -17);
        assert_eq!(atoi(b"\t5"), 0, "only spaces are skipped");
        assert_eq!(atoi(b"+5"), 0, "no plus sign");
        assert_eq!(atoi(b"0x1F"), 31);
        assert_eq!(atoi(b"-0Xff"), -255);
        assert_eq!(atoi(b"'A"), 65);
        assert_eq!(atoi(b"-'A"), -65);
        assert_eq!(atoi(b"'\xe9"), -23, "the character is a signed char");
        assert_eq!(atoi(b"4294967297"), 1, "wraps");
        assert_eq!(atoi(b""), 0);
        assert_eq!(atoi(b"   "), 0);
        assert_eq!(atoi(b"7\x0099"), 7);
    }

    #[test]
    fn floats() {
        assert_eq!(atof(b"1.5"), 1.5);
        assert_eq!(atof(b"-.25"), -0.25);
        assert_eq!(atof(b"1e5"), 1.0, "no exponent");
        assert_eq!(atof(b"1.2.5"), 12.5, "the last dot counts");
        assert_eq!(atof(b"0x10"), 16.0);
        assert_eq!(atof(b"-"), 0.0);
        assert_eq!(atof(b"-0").to_bits(), (-0.0f32).to_bits());
        // Repeated division, not one division by a power of ten: 0.3 accumulates as 3 / 10 here, but longer
        // fractions can differ in the last bit from a correctly rounded parse.
        assert_eq!(atof(b"0.3"), (3.0f64 / 10.0) as f32);
        assert_eq!(atof(b"123.456"), (((123456.0f64 / 10.0) / 10.0) / 10.0) as f32);
    }

    #[test]
    fn vectors() {
        assert_eq!(atov::<3>(b"1 2 3"), [1.0, 2.0, 3.0]);
        assert_eq!(atov::<3>(b"-1.5 0 64"), [-1.5, 0.0, 64.0]);
        assert_eq!(atov::<3>(b"1  2 3"), [1.0, 2.0, 2.0], "a double space repeats the next number");
        assert_eq!(atov::<3>(b"7"), [7.0, 0.0, 0.0]);
        assert_eq!(atov::<3>(b"1 2 3 4"), [1.0, 2.0, 3.0]);
        assert_eq!(atov::<3>(b""), [0.0; 3]);
        assert_eq!(atov::<3>(b"1,2,3"), [1.0, 0.0, 0.0]);
    }
}
