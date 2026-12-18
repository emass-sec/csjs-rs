// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading `delta.lst` the way the engine does.
//!
//! - [`Tokens`]: `COM_ParseFile` with no flags (`public/crtlib.c:743-850`). Whitespace is any byte
//!   up to `' '`; `//` starts a comment to the end of the line; `"..."` is one token (`\"` escapes a
//!   quote); `{ } ( ) , '` are tokens of their own; anything else runs to whitespace or one of those
//!   characters. Tokens are cut at 255 bytes (`string` is 256 bytes). `|` is *not* a separator, so
//!   `DT_SIGNED|DT_FLOAT` written without spaces is one unknown token, which the field parser
//!   ignores: the field silently loses both flags.
//! - [`q_atoi`], [`q_atof`]: the engine's own conversions (`crtlib.c:57-170`): leading spaces, a
//!   `-` (no `+`), `0x` hex, `'c'` for a character code, otherwise digits with an optional point.
//!   No exponent. `q_atof` accumulates digits in a double, divides by ten once per decimal, and
//!   returns a float.

/// The `COM_ParseFile` tokenizer over a byte script.
#[derive(Clone, Debug)]
pub struct Tokens<'a> {
    data: &'a [u8],
    pos: usize,
}

const MAX_TOKEN: usize = 255;

fn single(c: u8) -> bool {
    matches!(c, b'{' | b'}' | b'(' | b')' | b',' | b'\'')
}

impl<'a> Tokens<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Tokens { data, pos: 0 }
    }
    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn set_pos(&mut self, pos: usize) {
        self.pos = pos;
    }
    fn at(&self, i: usize) -> u8 {
        // The C works on a NUL-terminated copy of the file.
        self.data.get(i).copied().unwrap_or(0)
    }
    /// The next token, or `None` at the end of the script (`COM_ParseFile` returning NULL; the
    /// token is then empty, which callers see as `""`).
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<Vec<u8>> {
        let mut tok = Vec::new();
        let push = |tok: &mut Vec<u8>, c: u8| {
            if tok.len() < MAX_TOKEN {
                tok.push(c);
            }
        };
        loop {
            // Skip whitespace; a NUL ends the script.
            loop {
                let c = self.at(self.pos);
                if c > b' ' {
                    break;
                }
                if c == 0 {
                    return None;
                }
                self.pos += 1;
            }
            if self.at(self.pos) == b'/' && self.at(self.pos + 1) == b'/' {
                while self.at(self.pos) != 0 && self.at(self.pos) != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
        let c = self.at(self.pos);
        if c == b'"' {
            self.pos += 1;
            loop {
                let c = self.at(self.pos);
                if c == 0 {
                    return Some(tok);
                }
                self.pos += 1;
                if c == b'\\' && self.at(self.pos) == b'"' {
                    push(&mut tok, b'"');
                    self.pos += 1;
                    continue;
                }
                if c == b'"' {
                    return Some(tok);
                }
                push(&mut tok, c);
            }
        }
        if single(c) {
            self.pos += 1;
            return Some(vec![c]);
        }
        loop {
            push(&mut tok, self.at(self.pos));
            self.pos += 1;
            let c = self.at(self.pos);
            if single(c) || c <= 32 {
                break;
            }
        }
        Some(tok)
    }
}

fn strip(s: &[u8]) -> &[u8] {
    let n = s.iter().take_while(|&&c| c == b' ').count();
    &s[n..]
}

fn hex(sign: i32, s: &[u8]) -> i32 {
    let s = if s.len() >= 2 && s[0] == b'0' && (s[1] | 0x20) == b'x' { &s[2..] } else { s };
    let mut v: i32 = 0;
    for &c in s {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => break,
        };
        v = (v << 4).wrapping_add(d as i32);
    }
    v.wrapping_mul(sign)
}

fn sign_and_rest(s: &[u8]) -> Option<(i32, &[u8])> {
    let s = strip(s);
    if s.is_empty() {
        return None;
    }
    Some(if s[0] == b'-' { (-1, &s[1..]) } else { (1, s) })
}

/// `Q_atoi`.
pub fn q_atoi(s: &[u8]) -> i32 {
    let Some((sign, s)) = sign_and_rest(s) else { return 0 };
    if s.len() >= 2 && s[0] == b'0' && (s[1] | 0x20) == b'x' {
        return hex(sign, s);
    }
    if s.first() == Some(&b'\'') {
        return sign * s.get(1).map_or(0, |&c| c as i8 as i32);
    }
    let mut v: i32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            break;
        }
        v = v.wrapping_mul(10).wrapping_add((c - b'0') as i32);
    }
    v.wrapping_mul(sign)
}

/// `Q_atof`.
pub fn q_atof(s: &[u8]) -> f32 {
    let Some((sign, s)) = sign_and_rest(s) else { return 0.0 };
    if s.len() >= 2 && s[0] == b'0' && (s[1] | 0x20) == b'x' {
        return hex(sign, s) as f32;
    }
    if s.first() == Some(&b'\'') {
        return (sign * s.get(1).map_or(0, |&c| c as i8 as i32)) as f32;
    }
    let (mut val, mut decimal, mut total) = (0f64, None, 0i32);
    for &c in s {
        if c == b'.' {
            decimal = Some(total);
            continue;
        }
        if !c.is_ascii_digit() {
            break;
        }
        val = val * 10.0 + (c - b'0') as f64;
        total += 1;
    }
    if let Some(d) = decimal {
        while total > d {
            val /= 10.0;
            total -= 1;
        }
    }
    (val * sign as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(s: &str) -> Vec<String> {
        let mut t = Tokens::new(s.as_bytes());
        std::iter::from_fn(|| t.next()).map(|v| String::from_utf8(v).unwrap()).collect()
    }

    #[test]
    fn tokenizer_matches_com_parsefile() {
        assert_eq!(
            all("DEFINE_DELTA( origin[0], DT_SIGNED | DT_FLOAT, 21, 128.0 ), // x\n}"),
            ["DEFINE_DELTA", "(", "origin[0]", ",", "DT_SIGNED", "|", "DT_FLOAT", ",", "21", ",", "128.0", ")", ",", "}"]
        );
        assert_eq!(all("DT_SIGNED|DT_FLOAT,1"), ["DT_SIGNED|DT_FLOAT", ",", "1"]);
        assert_eq!(all("\"a b\\\"c\" 'x"), ["a b\"c", "'", "x"]);
        // "//" starts a comment only where a token would start.
        assert_eq!(all("a//b\nc"), ["a//b", "c"]);
        assert_eq!(all("a //b\nc"), ["a", "c"]);
        assert_eq!(all("  \n\t"), Vec::<String>::new());
        let long = "x".repeat(300);
        assert_eq!(all(&long)[0].len(), 255);
        assert_eq!(all("\"open"), ["open"]);
    }

    #[test]
    fn numbers_match_the_engine() {
        assert_eq!((q_atoi(b"21"), q_atoi(b" -8"), q_atoi(b"0x1f"), q_atoi(b"'A"), q_atoi(b"12.5")), (21, -8, 31, 65, 12));
        assert_eq!((q_atoi(b""), q_atoi(b"+3"), q_atoi(b"x")), (0, 0, 0));
        assert_eq!((q_atof(b"128.0"), q_atof(b"0.125"), q_atof(b"-1.5"), q_atof(b"1e3")), (128.0, 0.125, -1.5, 1.0));
        assert_eq!((q_atof(b"0.001"), q_atof(b"100"), q_atof(b".5")), (0.001, 100.0, 0.5));
    }
}
