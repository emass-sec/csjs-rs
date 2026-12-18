// SPDX-License-Identifier: GPL-3.0-or-later
//! The entity lump at map load: `SV_LoadFromFile` and `SV_ParseEdict` (`sv_game.c:4860-5100`).
//!
//! Per entity, in the engine's order: a slot (`SV_AllocEdict`; the world uses slot 0), the key/value pairs parsed
//! (empty keys or values and `wad` skipped, trailing spaces cut from keys after `classname`), the class (the C
//! engine's `KeyValue(classname)` and `dlsym`, natively [`Game::create`]), each remaining pair (`angle` rewritten as
//! `angles`), then `Spawn`. A rejected spawn frees the slot unless it is already marked `FL_KILLME`.

use csrs_game::{EntFlags, EntityStore, Game, Record, Spawned};
use csrs_text::parse::{parse_file, Flags};

use crate::{Cx, Engine, LoadError};

/// `MAX_STRING` (the key buffer) and the value and token buffers of `SV_ParseEdict` and `SV_LoadFromFile`.
const KEY_SIZE: usize = 256;
const VALUE_SIZE: usize = 2048;
const TOKEN_SIZE: usize = 2048;

fn token(data: &[u8], pos: usize, size: usize) -> Option<(Vec<u8>, usize)> {
    let p = parse_file(data, pos, size, Flags::NONE);
    p.next.map(|n| (p.token.text, n))
}

fn text(b: &[u8]) -> String {
    // Map text is bytes; the game sees it as text. Bytes outside UTF-8 are kept as Latin-1 code points.
    b.iter().map(|&c| c as char).collect()
}

/// A key of the first entity (the worldspawn), case-insensitively (`Mod_LoadEntities` reads `wad` this way).
pub(crate) fn worldspawn_value(text: &str, key: &str) -> Option<String> {
    let data = text.as_bytes();
    let (open, mut pos) = token(data, 0, TOKEN_SIZE)?;
    if open != b"{" {
        return None;
    }
    loop {
        let (k, n) = token(data, pos, KEY_SIZE)?;
        if k.first() == Some(&b'}') {
            return None;
        }
        let (v, n) = token(data, n, VALUE_SIZE)?;
        pos = n;
        if k.eq_ignore_ascii_case(key.as_bytes()) {
            return Some(String::from_utf8_lossy(&v).into_owned());
        }
    }
}

/// C's `printf("%g", v)` for a float promoted to double: 6 significant digits, trailing zeros removed, exponent
/// form below 1e-4 or from 1e6.
pub(crate) fn fmt_g(v: f32) -> String {
    let v = f64::from(v);
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    if !v.is_finite() {
        return if v.is_nan() { "nan".into() } else if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let e = format!("{v:.5e}");
    let (mant, exp) = e.split_once('e').expect("exponent form");
    let exp: i32 = exp.parse().expect("exponent");
    let strip = |s: String| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s
        }
    };
    if (-4..6).contains(&exp) {
        let decimals = (5 - exp).max(0) as usize;
        strip(format!("{v:.decimals$}"))
    } else {
        let m = strip(mant.to_owned());
        format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

pub(crate) fn load_entities<S, G>(e: &mut Engine<S>, game: &mut G, lump: &[u8]) -> Result<(), LoadError>
where
    S: EntityStore,
    G: for<'a> Game<Cx<'a, S>>,
{
    let mut pos = 0;
    let mut first = true;
    let mut inhibited = 0;
    while let Some((tok, next)) = token(lump, pos, TOKEN_SIZE) {
        pos = next;
        if tok != b"{" {
            return Err(LoadError::Lump(format!("found {} when expecting {{", text(&tok))));
        }
        let i = if first {
            first = false;
            0
        } else {
            e.alloc_edict().ok_or(LoadError::Full)?
        };
        // The pairs, in order.
        let mut classname: Option<String> = None;
        let mut pairs: Vec<(String, String)> = Vec::new();
        loop {
            let (key, n) = token(lump, pos, KEY_SIZE).ok_or_else(|| LoadError::Lump("EOF without closing brace".into()))?;
            pos = n;
            if key.first() == Some(&b'}') {
                break;
            }
            let (value, n) = token(lump, pos, VALUE_SIZE).ok_or_else(|| LoadError::Lump("EOF without closing brace".into()))?;
            pos = n;
            if value.first() == Some(&b'}') {
                return Err(LoadError::Lump("closing brace without data".into()));
            }
            if key.is_empty() || value.is_empty() || key == b"wad" {
                continue;
            }
            if key == b"classname" {
                if classname.is_none() {
                    classname = Some(text(&value));
                }
                continue;
            }
            let mut key = key;
            while key.last() == Some(&b' ') {
                key.pop();
            }
            if pairs.len() >= 256 {
                e.messages.push("too many keyvalue pairs".into());
                break;
            }
            pairs.push((text(&key), text(&value)));
        }
        let Some(classname) = classname else {
            // No class: the slot stays allocated and empty, as in C (`SV_ParseEdict` returns false).
            continue;
        };
        let cls = e.store.alloc_string(&classname);
        e.rec_mut(i).set_classname(cls);
        let known = e.event(game, "dll.create", Some(i), |g, cx| {
            let id = cx.e.id_of(i);
            g.create(cx, id, &classname)
        });
        if !known || !e.in_use(i) || e.rec(i).flags().contains(EntFlags::KILLME) {
            if e.in_use(i) && i != 0 {
                e.free_edict(i, false);
            }
            continue;
        }
        for (k, v) in pairs {
            let (k, v) = if k == "angle" {
                let yaw = csrs_text::num::atof(v.as_bytes());
                let a = e.rec(i).angles();
                let v = if yaw >= 0.0 {
                    format!("{} {} {}", fmt_g(a[0]), fmt_g(yaw), fmt_g(a[2]))
                } else if yaw == -1.0 {
                    "-90 0 0".to_owned()
                } else if yaw == -2.0 {
                    "90 0 0".to_owned()
                } else {
                    "0 0 0".to_owned()
                };
                ("angles".to_owned(), v)
            } else {
                (k, v)
            };
            e.event(game, "dll.KeyValue", Some(i), |g, cx| {
                let id = cx.e.id_of(i);
                g.key_value(cx, id, &k, &v)
            });
            if !e.in_use(i) {
                break;
            }
        }
        if !e.in_use(i) {
            continue;
        }
        let spawned = e.event(game, "dll.Spawn", Some(i), |g, cx| {
            let id = cx.e.id_of(i);
            g.spawn(cx, id)
        });
        if spawned == Spawned::Reject && e.in_use(i) && !e.rec(i).flags().contains(EntFlags::KILLME) && i != 0 {
            e.free_edict(i, false);
            inhibited += 1;
        }
    }
    e.messages.push(format!("{inhibited} entities inhibited"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::fmt_g;

    #[test]
    fn percent_g_matches_c() {
        for (v, s) in [(0.0, "0"), (90.0, "90"), (-90.0, "-90"), (270.5, "270.5"), (1.0e6, "1e+06"), (123456.0, "123456"), (0.0001, "0.0001"), (0.00001, "1e-05"), (1.0 / 3.0, "0.333333"), (359.99997, "360")] {
            assert_eq!(fmt_g(v), s, "{v}");
        }
    }
}
