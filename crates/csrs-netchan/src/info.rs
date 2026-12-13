// SPDX-License-Identifier: GPL-3.0-or-later
//! The few string helpers the connection handshake needs, with the engine's semantics.

/// `Q_atoi` (`public/crtlib.c:57-122`): leading spaces, a sign, then `0x` hex, a `'c'` character
/// or decimal digits up to the first non-digit. Overflow wraps, as `int` arithmetic does in practice.
pub fn q_atoi(s: &str) -> i32 {
    let b = s.trim_start_matches(' ').as_bytes();
    if b.is_empty() {
        return 0;
    }
    let (sign, b) = match b[0] {
        b'-' => (-1i32, &b[1..]),
        _ => (1, b),
    };
    if b.len() >= 2 && b[0] == b'0' && (b[1] == b'x' || b[1] == b'X') {
        let mut v = 0i32;
        for &c in &b[2..] {
            let d = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => break,
            };
            v = (v << 4).wrapping_add(d as i32);
        }
        return v.wrapping_mul(sign);
    }
    if b.first() == Some(&b'\'') {
        return sign.wrapping_mul(b.get(1).copied().unwrap_or(0) as i8 as i32);
    }
    let mut v = 0i32;
    for &c in b {
        if !c.is_ascii_digit() {
            break;
        }
        v = v.wrapping_mul(10).wrapping_add((c - b'0') as i32);
    }
    v.wrapping_mul(sign)
}

/// `Info_ValueForKey` for the simple info strings of the handshake (`\key\value\key\value`):
/// the value of the first matching key, or `""`.
pub fn value_for_key<'a>(info: &'a str, key: &str) -> &'a str {
    let s = info.strip_prefix('\\').unwrap_or(info);
    let mut it = s.split('\\');
    while let Some(k) = it.next() {
        let v = it.next().unwrap_or("");
        if k == key {
            return v;
        }
    }
    ""
}

/// `Info_SetValueForKey` (`common/infostring.c:410-484`) for building a string key by key: a key or value with a
/// backslash, a quote or `..`, or longer than 127 bytes, is refused (`false`); an empty value removes nothing here and
/// adds nothing; a pair that would pass `maxsize` is left out (C drops it unless the key is "important", which none
/// of a server's own info keys is). Characters up to 13 are dropped, as C copies only those above; the `team` key's
/// value is lowercased. The caller adds each key once (C removes an existing key first).
pub fn append_value_for_key(s: &mut String, key: &str, value: &str, maxsize: usize) -> bool {
    const MAX_KV_SIZE: usize = 128;
    let bad = |t: &str| t.contains('\\') || t.contains('"') || t.contains("..") || t.len() > MAX_KV_SIZE - 1;
    if key.starts_with('*') || bad(key) || bad(value) {
        return false;
    }
    if value.is_empty() {
        return true;
    }
    let pair = format!("\\{key}\\{value}");
    if pair.len() + s.len() > maxsize {
        return true;
    }
    let team = key.eq_ignore_ascii_case("team");
    s.extend(pair.chars().filter(|&c| c as u32 > 13).map(|c| if team { c.to_ascii_lowercase() } else { c }));
    true
}

/// `COM_Nibble` (`common.c:550-568`): note that a non-hex character gives the *character* `'0'`
/// (0x30), not 0.
pub fn com_nibble(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'A'..=b'F' => c - b'A' + 10,
        b'a'..=b'f' => c - b'a' + 10,
        _ => b'0',
    }
}

/// `COM_HexConvert` of 16 characters, then the big-endian assembly used for the cookie
/// (`sv_client.c:385-389`, `cl_main.c:2671-2676`). Each byte is `nibble << 4 | nibble`, truncated:
/// a bad high digit contributes nothing (0x300 truncates to 0), a bad low digit ORs in 0x30.
pub fn hex16_to_u64(s: &[u8; 16]) -> u64 {
    let mut v = 0u64;
    for pair in s.chunks(2) {
        let byte = ((com_nibble(pair[0]) as u32) << 4 | com_nibble(pair[1]) as u32) as u8;
        v = (v << 8) | byte as u64;
    }
    v
}

#[cfg(test)]
mod append_tests {
    use super::append_value_for_key;

    #[test]
    fn appends_as_info_set_value_for_key() {
        let mut s = String::new();
        assert!(append_value_for_key(&mut s, "p", "49", 512));
        assert!(append_value_for_key(&mut s, "team", "AB", 512));
        assert!(append_value_for_key(&mut s, "empty", "", 512));
        assert_eq!(s, "\\p\\49\\team\\ab");
        assert!(!append_value_for_key(&mut s, "host", "a\\b", 512), "a backslash is refused");
        assert!(!append_value_for_key(&mut s, "*star", "1", 512), "star keys are refused");
        let max = s.len() + 3;
        assert!(append_value_for_key(&mut s, "long", "x", max), "left out, not refused");
        assert_eq!(s, "\\p\\49\\team\\ab");
    }
}
