// SPDX-License-Identifier: GPL-3.0-or-later
//! The string pool a store keeps (`ALLOC_STRING`), its trait, and the escape rule allocations follow.
//!
//! The pool belongs to the entity store, not to the engine (S4 task 6b, decision D24, accepted 2026-12-13 with the
//! review's modifications): a C store's [`StrId`] is a `string_t`, an offset from `globalvars_t::pStringBase` that
//! ReGameDLL turns into text itself (`STRING(offset)` is pointer arithmetic in the game library, `dlls/qstring.h`),
//! so the pool's memory has to be where the C store says. The methods live in their own trait, [`StringStore`]
//! (modification 4), so the pool can move later without an interface change.
//!
//! **Text is bytes** (modification 3). GoldSrc strings are byte strings: names and chat in legacy code pages are
//! ordinary, so the pool stores and returns bytes losslessly ([`StringStore::string_bytes`]). [`StringStore::string`]
//! is a convenience view, lossy only for text that is not UTF-8.

use std::borrow::Cow;

use crate::types::StrId;

/// A store's string pool. Every store implements it ([`crate::EntityStore`] requires it).
pub trait StringStore {
    /// `ALLOC_STRING`: the bytes, with the escape rule of [`process_escapes`], as a new string. Never deduplicated.
    fn alloc_bytes(&mut self, s: &[u8]) -> StrId;
    /// The bytes of an id, without the terminating NUL; empty for an id the store cannot resolve (a C store also
    /// reports it). Borrowed from the store when the text is in its memory.
    fn string_bytes(&self, s: StrId) -> Cow<'_, [u8]>;
    /// Drops the map's strings (`Mem_EmptyPool( svgame.stringspool )` at deactivation, `sv_init.c:705`).
    fn clear_strings(&mut self);

    /// [`StringStore::alloc_bytes`] for UTF-8 text.
    fn alloc_string(&mut self, s: &str) -> StrId {
        self.alloc_bytes(s.as_bytes())
    }
    /// The text of an id, lossy only where it is not UTF-8 ([`lossy`]). Use [`StringStore::string_bytes`] wherever
    /// the exact bytes matter (comparisons, hashing, the network).
    fn string(&self, s: StrId) -> Cow<'_, str> {
        lossy(self.string_bytes(s))
    }
}

/// Bytes as text: borrowed when they are UTF-8, otherwise with U+FFFD for each invalid sequence.
pub fn lossy(b: Cow<'_, [u8]>) -> Cow<'_, str> {
    match b {
        Cow::Borrowed(b) => String::from_utf8_lossy(b),
        Cow::Owned(v) => match String::from_utf8(v) {
            Ok(s) => Cow::Owned(s),
            Err(e) => Cow::Owned(String::from_utf8_lossy(e.as_bytes()).into_owned()),
        },
    }
}

/// `SV_ProcessString` (`engine/server/sv_game.c:3150-3196`): the two-byte sequences `\n`, `\r` and `\t` become one
/// control byte; every other backslash is kept. The C engine applies it to every `ALLOC_STRING`. Works on bytes, so
/// text that is not UTF-8 passes through unchanged.
pub fn process_escapes(s: &[u8]) -> Cow<'_, [u8]> {
    if !s.contains(&b'\\') {
        return Cow::Borrowed(s);
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'\\' {
            let replace = match s.get(i + 1) {
                Some(b'n') => Some(b'\n'),
                Some(b'r') => Some(b'\r'),
                Some(b't') => Some(b'\t'),
                _ => None,
            };
            if let Some(r) = replace {
                out.push(r);
                i += 2;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    Cow::Owned(out)
}

/// The native pool: one owned byte string per allocation, [`StrId`] = its position; 0 is the empty string, and an
/// empty allocation returns it (engine code tests emptiness by text, never by id).
#[derive(Debug)]
pub struct StringPool {
    pool: Vec<Box<[u8]>>,
}

impl Default for StringPool {
    fn default() -> Self {
        StringPool { pool: vec![Box::default()] }
    }
}

impl StringPool {
    /// Drops every string but the empty one.
    pub fn clear(&mut self) {
        self.pool.clear();
        self.pool.push(Box::default());
    }
    /// `ALLOC_STRING`, with the engine's escape rule.
    pub fn alloc(&mut self, s: &[u8]) -> StrId {
        if s.is_empty() {
            return StrId::EMPTY;
        }
        self.pool.push(process_escapes(s).into_owned().into_boxed_slice());
        StrId::from_bits((self.pool.len() - 1) as u32)
    }
    /// The bytes, or empty for an id this pool never gave.
    pub fn get(&self, id: StrId) -> &[u8] {
        self.pool.get(id.to_bits() as usize).map_or(&[][..], |b| &b[..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_follow_the_engine() {
        assert_eq!(&*process_escapes(b"plain"), b"plain");
        assert_eq!(&*process_escapes(b"a\\nb\\tc\\rd"), b"a\nb\tc\rd");
        // Other escapes and a trailing backslash stay as written.
        assert_eq!(&*process_escapes(b"\\x\\\\n\\"), b"\\x\\\n\\");
        // Bytes that are not UTF-8 pass through.
        assert_eq!(&*process_escapes(b"\xe9t\xe9\\n"), b"\xe9t\xe9\n");
    }

    #[test]
    fn the_pool_gives_positions_and_keeps_empty_at_zero() {
        let mut p = StringPool::default();
        assert_eq!(p.alloc(b""), StrId::EMPTY);
        let a = p.alloc(b"info_player_start");
        let b = p.alloc(b"info_player_start");
        assert_ne!(a, b, "no deduplication, as in the 32-bit C engine");
        assert_eq!(p.get(a), b"info_player_start");
        assert_eq!(p.get(StrId::from_bits(999)), b"");
        p.clear();
        assert_eq!(p.get(a), b"");
    }

    #[test]
    fn text_that_is_not_utf8_is_kept() {
        let mut p = StringPool::default();
        let name = p.alloc(b"Jos\xe9");
        assert_eq!(p.get(name), b"Jos\xe9", "lossless");
        assert_eq!(lossy(Cow::Borrowed(p.get(name))), "Jos\u{fffd}", "the text view marks the invalid byte");
    }
}
