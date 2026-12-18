// SPDX-License-Identifier: GPL-3.0-or-later
//! Info strings (`\key\value\key\value`), the parts the server writes: `Info_SetValueForKey`,
//! `Info_RemoveKey` and `Info_RemovePrefixedKeys` (`engine/common/infostring.c:240-460`). Reading a value is
//! `csrs_netchan::info::value_for_key` (S3), reused here.

pub use csrs_netchan::info::{q_atoi, value_for_key};

/// `MAX_KV_SIZE`: keys and values longer than 127 bytes are refused.
const MAX_KV_SIZE: usize = 128;
/// `MAX_INFO_STRING`.
pub const MAX_INFO_STRING: usize = 256;

fn pairs(s: &str) -> Vec<(&str, &str)> {
    let s = s.strip_prefix('\\').unwrap_or(s);
    let mut out = Vec::new();
    let mut it = s.split('\\');
    while let Some(k) = it.next() {
        if k.is_empty() {
            break;
        }
        out.push((k, it.next().unwrap_or("")));
    }
    out
}

fn join(p: &[(&str, &str)]) -> String {
    let mut s = String::new();
    for (k, v) in p {
        s.push('\\');
        s.push_str(k);
        s.push('\\');
        s.push_str(v);
    }
    s
}

/// `Info_RemoveKey`.
pub fn remove_key(s: &str, key: &str) -> String {
    join(&pairs(s).into_iter().filter(|(k, _)| *k != key).collect::<Vec<_>>())
}

/// `Info_SetValueForStarKey` within `maxsize`: refuses `\`, `"` and `..` in a key or value and over-long ones
/// (returns `None`, the string unchanged); removes the key, then appends it at the end unless the value is empty.
/// When the result would not fit, the change is dropped (the C engine's "important key" eviction is not needed by
/// any key this server sets). As C copies the pair (`infostring.c:469-479`): bytes up to 13 are dropped, and the
/// whole pair is lowercased for the key `team` (compared without case).
pub fn set_value_for_key(s: &str, key: &str, value: &str, maxsize: usize) -> Option<String> {
    let bad = |x: &str| x.contains('\\') || x.contains('"') || x.contains("..") || x.len() > MAX_KV_SIZE - 1;
    if bad(key) || bad(value) {
        return None;
    }
    let mut out = remove_key(s, key);
    if value.is_empty() {
        return Some(out);
    }
    let add = format!("\\{key}\\{value}");
    if add.len() + out.len() > maxsize {
        return Some(out);
    }
    let team = key.eq_ignore_ascii_case("team");
    out.extend(add.chars().filter(|&c| c as u32 > 13).map(|c| if team { c.to_ascii_lowercase() } else { c }));
    Some(out)
}

/// `Info_RemovePrefixedKeys`: every key that starts with `prefix` (the server strips `_` keys, which hold
/// passwords and the like, before sending a userinfo to other clients).
pub fn remove_prefixed_keys(s: &str, prefix: char) -> String {
    join(&pairs(s).into_iter().filter(|(k, _)| !k.starts_with(prefix)).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_remove_and_strip() {
        let s = "\\name\\bob\\_pw\\x\\rate\\25000";
        assert_eq!(set_value_for_key(s, "name", "alice", 256).unwrap(), "\\_pw\\x\\rate\\25000\\name\\alice");
        assert_eq!(set_value_for_key(s, "rate", "", 256).unwrap(), "\\name\\bob\\_pw\\x");
        assert!(set_value_for_key(s, "a\\b", "1", 256).is_none());
        assert!(set_value_for_key(s, "a", "x\"y", 256).is_none());
        assert_eq!(remove_prefixed_keys(s, '_'), "\\name\\bob\\rate\\25000");
        assert_eq!(value_for_key(s, "rate"), "25000");
        assert_eq!(set_value_for_key("", "Team", "CT", 256).unwrap(), "\\team\\ct", "the team pair is lowercased");
        assert_eq!(set_value_for_key("", "host", "a\tb\rc\u{e}d", 256).unwrap(), "\\host\\abc\u{e}d", "bytes up to 13 are dropped");
    }
}
