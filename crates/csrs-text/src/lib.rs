// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S4 (task 3b): the engine's text routines, reproduced exactly, so that console commands (`csrs-signon`),
//! the entity lump (`csrs-bsp`) and later the engine's own entity parser read text the way Xash3D does.
//!
//! - [`parse`]: the tokenizer `COM_ParseFileSafe` (`public/crtlib.c:743-875`) with its flags
//!   (`public/crtlib.h:47-66`);
//! - [`num`]: `Q_atoi`, `Q_atof`, `Q_atov` (`public/crtlib.c:53-200`), including their quirks;
//! - [`eq_ignore_case`]: `Q_stricmp(a, b) == 0`.
//!
//! Text is bytes, not UTF-8: the engine compares and copies bytes. As in C, a zero byte ends the text, and so
//! does the end of the slice.
#![forbid(unsafe_code)]

pub mod num;
pub mod parse;

/// `Q_stricmp(a, b) == 0`. `Q_stricmp` is `strncasecmp` (`crtlib.h:301-312`, the build defines
/// `HAVE_STRCASECMP`), and the engine never changes the C locale, so only `A`-`Z` fold [inferred: glibc's C
/// locale]. Each side ends at its first zero byte.
pub fn eq_ignore_case(a: &[u8], b: &[u8]) -> bool {
    cstr(a).eq_ignore_ascii_case(cstr(b))
}

/// The bytes before the first zero byte: what C sees of a buffer.
pub fn cstr(s: &[u8]) -> &[u8] {
    s.iter().position(|&b| b == 0).map_or(s, |n| &s[..n])
}

/// `Q_strncpy(dst, src, size)` into a buffer of `size` bytes: at most `size - 1` bytes survive.
pub fn truncate(s: &[u8], size: usize) -> &[u8] {
    let s = cstr(s);
    &s[..s.len().min(size.saturating_sub(1))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_and_c_strings() {
        assert!(eq_ignore_case(b"Origin", b"origin"));
        assert!(eq_ignore_case(b"model\0junk", b"MODEL"));
        // Only ASCII letters fold.
        assert!(!eq_ignore_case("\u{c9}".as_bytes(), "\u{e9}".as_bytes()));
        assert_eq!(truncate(b"abcdef", 4), b"abc");
        assert_eq!(truncate(b"ab\0cd", 8), b"ab");
        assert_eq!(truncate(b"ab", 0), b"");
    }
}
