// SPDX-License-Identifier: GPL-3.0-or-later
//! `COM_ParseFileSafe` (`public/crtlib.c:743-875`): one token from a text, as the engine reads `.cfg` lines,
//! console commands, entity lumps and resource lists.
//!
//! The rules, in the engine's order:
//! 1. Skip bytes up to `' '` (all control bytes count as white space); with [`Flags::NEWLINE_AS_TOKEN`] a
//!    newline stops the skip. A zero byte, or the end of the text, gives no token.
//! 2. `//` (and `#` with [`Flags::HASH_AS_COMMENT`]) skips to the end of the line; go back to 1.
//! 3. A `"` starts a quoted token (unless [`Flags::NO_QUOTED_TOKENS`]): it ends at the next `"` or at the end of
//!    the text; `\"` inside is a quote. Nothing else is an escape.
//! 4. A single character (`{`, `}`, and by default `,`, `'`, `(`, `)`; see [`Flags`]) is a token by itself.
//! 5. Otherwise a word runs until a single character or a byte up to `' '`.
//!
//! The token buffer has `size` bytes, so at most `size - 1` bytes are kept; the rest are skipped and the token
//! is marked [`Token::overflow`] (the C function reports length -1).

/// `PFILE_*` (`public/crtlib.h:47-66`). The values are the engine's bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags(pub u32);

impl Flags {
    /// No flags: the default of `COM_ParseFile` (`crtlib.h:133`).
    pub const NONE: Flags = Flags(0);
    /// `(` and `)` are part of words. Also known as `PFILE_IGNOREBRACKET` (the console uses it, `cmd.c:611`).
    pub const NO_BRACKETS_AS_TOKEN: Flags = Flags(1 << 0);
    pub const COLON_AS_TOKEN: Flags = Flags(1 << 1);
    pub const HASH_AS_COMMENT: Flags = Flags(1 << 2);
    pub const NO_QUOTED_TOKENS: Flags = Flags(1 << 3);
    pub const NO_SINGLE_QUOTE_AS_TOKEN: Flags = Flags(1 << 4);
    pub const NO_COMMA_AS_TOKEN: Flags = Flags(1 << 5);
    pub const NEWLINE_AS_TOKEN: Flags = Flags(1 << 6);

    pub const fn has(self, f: Flags) -> bool {
        self.0 & f.0 != 0
    }
    pub const fn with(self, f: Flags) -> Flags {
        Flags(self.0 | f.0)
    }
}

/// `COM_IsSingleChar` (`crtlib.c:713-733`).
pub fn is_single_char(flags: Flags, c: u8) -> bool {
    match c {
        b'{' | b'}' => true,
        b',' => !flags.has(Flags::NO_COMMA_AS_TOKEN),
        b'\'' => !flags.has(Flags::NO_SINGLE_QUOTE_AS_TOKEN),
        b'(' | b')' => !flags.has(Flags::NO_BRACKETS_AS_TOKEN),
        b':' => flags.has(Flags::COLON_AS_TOKEN),
        b'\n' => flags.has(Flags::NEWLINE_AS_TOKEN),
        _ => false,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Token {
    /// The bytes kept (at most `size - 1`).
    pub text: Vec<u8>,
    /// The token was in quotes (the C function's `*quoted`).
    pub quoted: bool,
    /// Bytes were dropped because the buffer was full (the C function's `*len == -1`).
    pub overflow: bool,
}

/// The result of one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub token: Token,
    /// Where the next call starts; `None` where the C function returns `NULL` (no token: end of the text, or a
    /// zero `size`). The token is then empty.
    pub next: Option<usize>,
}

/// One call of `COM_ParseFileSafe(data + pos, token, size, flags, ..)`. `data` ends at its first zero byte or
/// at its end, whichever comes first.
pub fn parse_file(data: &[u8], pos: usize, size: usize, flags: Flags) -> Parsed {
    let at = |i: usize| data.get(i).copied().unwrap_or(0);
    let mut tok = Token::default();
    if size == 0 {
        return Parsed { token: tok, next: None };
    }
    let keep = |tok: &mut Token, c: u8| {
        if tok.text.len() + 1 < size {
            tok.text.push(c);
        } else {
            tok.overflow = true;
        }
    };
    let mut i = pos;
    let mut c;
    loop {
        // Skip white space.
        loop {
            c = at(i);
            if c > b' ' {
                break;
            }
            if flags.has(Flags::NEWLINE_AS_TOKEN) && c == b'\n' {
                break;
            }
            if c == 0 {
                return Parsed { token: tok, next: None };
            }
            i += 1;
        }
        // Skip a comment, then white space again.
        if (c == b'/' && at(i + 1) == b'/') || (c == b'#' && flags.has(Flags::HASH_AS_COMMENT)) {
            while at(i) != 0 && at(i) != b'\n' {
                i += 1;
            }
            continue;
        }
        break;
    }
    if c == b'"' && !flags.has(Flags::NO_QUOTED_TOKENS) {
        tok.quoted = true;
        i += 1;
        loop {
            let c = at(i);
            if c == 0 {
                // An unclosed quote: the token so far, and the next call starts at the end.
                return Parsed { token: tok, next: Some(i) };
            }
            i += 1;
            if c == b'\\' && at(i) == b'"' {
                keep(&mut tok, b'"');
                i += 1;
                continue;
            }
            if c == b'"' {
                return Parsed { token: tok, next: Some(i) };
            }
            keep(&mut tok, c);
        }
    }
    if is_single_char(flags, c) {
        if size >= 2 {
            tok.text.push(c);
            return Parsed { token: tok, next: Some(i + 1) };
        }
        // No room for the character: an empty token, and the position does not move.
        return Parsed { token: tok, next: Some(i) };
    }
    loop {
        keep(&mut tok, c);
        i += 1;
        c = at(i);
        if is_single_char(flags, c) || c <= 32 {
            break;
        }
    }
    Parsed { token: tok, next: Some(i) }
}

/// Every token of a text, calling [`parse_file`] until it returns no position (or stops moving, which only
/// a `size` below 2 can cause).
pub fn tokens(data: &[u8], size: usize, flags: Flags) -> Vec<Token> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Parsed { token, next: Some(next) } = parse_file(data, pos, size, flags) {
        out.push(token);
        if next == pos {
            break;
        }
        pos = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(data: &str, size: usize, flags: Flags) -> Vec<String> {
        tokens(data.as_bytes(), size, flags).into_iter().map(|t| String::from_utf8_lossy(&t.text).into_owned()).collect()
    }

    #[test]
    fn default_flags_split_like_the_entity_parser() {
        let ents = "{\n\"classname\" \"worldspawn\"\n\"wad\" \"\\a\\b.wad;c.wad\"\n}\n{ \"origin\" \"1 2 3\" }";
        assert_eq!(words(ents, 2048, Flags::NONE), ["{", "classname", "worldspawn", "wad", "\\a\\b.wad;c.wad", "}", "{", "origin", "1 2 3", "}"]);
        // Brackets, commas and single quotes are tokens by default; colons are not.
        assert_eq!(words("f(a,b) 'x' c:d", 64, Flags::NONE), ["f", "(", "a", ",", "b", ")", "'", "x", "'", "c:d"]);
    }

    #[test]
    fn flags_change_the_single_characters() {
        let f = Flags::NO_BRACKETS_AS_TOKEN.with(Flags::NO_COMMA_AS_TOKEN).with(Flags::NO_SINGLE_QUOTE_AS_TOKEN).with(Flags::COLON_AS_TOKEN);
        assert_eq!(words("f(a,b) 'x' c:d", 64, f), ["f(a,b)", "'x'", "c", ":", "d"]);
        assert_eq!(words("a # b\nc", 64, Flags::HASH_AS_COMMENT), ["a", "c"]);
        assert_eq!(words("a # b", 64, Flags::NONE), ["a", "#", "b"]);
        assert_eq!(words("a\n\nb", 64, Flags::NEWLINE_AS_TOKEN), ["a", "\n", "\n", "b"]);
        assert_eq!(words("\"a b\"", 64, Flags::NO_QUOTED_TOKENS), ["\"a", "b\""]);
    }

    #[test]
    fn quotes_comments_and_ends() {
        let t = tokens(b"x \"a\\\"b\\n\" // c \"d\"\n y \"open", 64, Flags::NONE);
        let text: Vec<&[u8]> = t.iter().map(|t| t.text.as_slice()).collect();
        assert_eq!(text, [b"x".as_slice(), b"a\"b\\n", b"y", b"open"]);
        assert_eq!(t.iter().map(|t| t.quoted).collect::<Vec<_>>(), [false, true, false, true]);
        // An empty quoted token is a token.
        assert_eq!(words("\"\" a", 64, Flags::NONE), ["", "a"]);
        // A zero byte ends the text.
        assert_eq!(words("a\0b", 64, Flags::NONE), ["a"]);
        // Bytes from 0x80 are not white space.
        assert_eq!(tokens(b"\x80a b", 64, Flags::NONE)[0].text, b"\x80a");
        // A comment needs two slashes; one is part of a word.
        assert_eq!(words("a/b /c //d", 64, Flags::NONE), ["a/b", "/c"]);
        assert!(tokens(b"  // only a comment", 64, Flags::NONE).is_empty());
    }

    #[test]
    fn the_buffer_size_cuts_and_flags_overflow() {
        let p = parse_file(b"abcdef g", 0, 4, Flags::NONE);
        assert_eq!((p.token.text.as_slice(), p.token.overflow, p.next), (b"abc".as_slice(), true, Some(6)));
        let p = parse_file(b"\"abcdef\" g", 0, 4, Flags::NONE);
        assert_eq!((p.token.text.as_slice(), p.token.overflow, p.next), (b"abc".as_slice(), true, Some(8)));
        let p = parse_file(b"abc", 0, 4, Flags::NONE);
        assert!(!p.token.overflow);
        // size 1: words are empty but advance; a single character cannot be stored and does not advance.
        assert_eq!(parse_file(b"ab {", 0, 1, Flags::NONE), Parsed { token: Token { overflow: true, ..Token::default() }, next: Some(2) });
        assert_eq!(parse_file(b"ab {", 2, 1, Flags::NONE), Parsed { token: Token::default(), next: Some(3) });
        assert_eq!(parse_file(b"a", 0, 0, Flags::NONE).next, None);
    }
}
