// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's string pool (`ALLOC_STRING`) and the escape rule its allocations follow.
//!
//! The pool belongs to the entity store, not to the engine (S4 task 6b, decision D24): a C store's [`StrId`] is a
//! `string_t`, an offset from `globalvars_t::pStringBase` that ReGameDLL turns into text itself (`STRING(offset)` is
//! pointer arithmetic in the game library, `dlls/qstring.h`), so the pool's memory has to be where the C store says.
//! A native store keeps the [`StringPool`] below; `csrs-gamedll` keeps a fixed arena C can address.

use std::borrow::Cow;

use crate::types::StrId;

/// `SV_ProcessString` (`engine/server/sv_game.c:3150-3196`): the two-character sequences `\n`, `\r` and `\t` become
/// one control character; every other backslash is kept. The C engine applies it to every `ALLOC_STRING`.
pub fn process_escapes(s: &str) -> Cow<'_, str> {
    if !s.contains('\\') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            let replace = match it.peek() {
                Some('n') => Some('\n'),
                Some('r') => Some('\r'),
                Some('t') => Some('\t'),
                _ => None,
            };
            if let Some(r) = replace {
                out.push(r);
                it.next();
                continue;
            }
        }
        out.push(c);
    }
    Cow::Owned(out)
}

/// The native pool: one owned string per allocation, [`StrId`] = its position; 0 is the empty string, and an empty
/// allocation returns it (a native game never compares a `StrId` with a C pointer difference).
#[derive(Debug)]
pub struct StringPool {
    pool: Vec<String>,
}

impl Default for StringPool {
    fn default() -> Self {
        StringPool { pool: vec![String::new()] }
    }
}

impl StringPool {
    /// Drops every string but the empty one.
    pub fn clear(&mut self) {
        self.pool.clear();
        self.pool.push(String::new());
    }
    /// `ALLOC_STRING`, with the engine's escape rule.
    pub fn alloc(&mut self, s: &str) -> StrId {
        if s.is_empty() {
            return StrId::EMPTY;
        }
        self.pool.push(process_escapes(s).into_owned());
        StrId((self.pool.len() - 1) as u32)
    }
    /// The text, or empty for an id this pool never gave.
    pub fn get(&self, id: StrId) -> &str {
        self.pool.get(id.0 as usize).map_or("", String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_follow_the_engine() {
        assert_eq!(process_escapes("plain"), "plain");
        assert_eq!(process_escapes("a\\nb\\tc\\rd"), "a\nb\tc\rd");
        // Other escapes and a trailing backslash stay as written.
        assert_eq!(process_escapes("\\x\\\\n\\"), "\\x\\\n\\");
    }

    #[test]
    fn the_pool_gives_positions_and_keeps_empty_at_zero() {
        let mut p = StringPool::default();
        assert_eq!(p.alloc(""), StrId::EMPTY);
        let a = p.alloc("info_player_start");
        let b = p.alloc("info_player_start");
        assert_ne!(a, b, "no deduplication, as in the 32-bit C engine");
        assert_eq!(p.get(a), "info_player_start");
        assert_eq!(p.get(StrId(999)), "");
        p.clear();
        assert_eq!(p.get(a), "");
    }
}
