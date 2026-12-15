// SPDX-License-Identifier: GPL-3.0-or-later
//! `profile`: a profile manifest for optional assets (S4 task 9, D33; `docs/zbot-audit.md` section 8.3, option a).
//!
//! A profile is a private game folder laid over `cstrike/` (`private/s9/game-zbot`: the bot chatter, the improved
//! hostages' models and voices, the navigation meshes, the databases; `configs/README.md`). Its browser files are
//! added to a copy of the reference manifest: to `files`, with their hashes and storage decided as `plan-upload`
//! decides them, and to `sets.base`, so today's loader fetches them before the game starts (it accepts no set names
//! but `base` and `global`, so this needs no client change). The objects stay content-addressed, so a profile stage
//! shares every reference object.
//!
//! **Server-only files never enter a browser manifest.** `rules/server-only.txt` names them (the bot databases, the
//! navigation meshes, the profile's configuration). A list that names one is refused; [`check_browser`] refuses a
//! manifest holding one, and `stage` runs it.
//!
//! Hygiene: the manifest names files and hashes; the files themselves stay in the private overlay and the staging
//! folder outside the repository (`stage::outside_git`).

use std::collections::BTreeSet;
use std::path::Path;

use crate::manifest::{FileEntry, Manifest, Stored};
use crate::scan::{self, Index};
use crate::sets;
use crate::upload::{gzip, worth_gzip};

/// The server-only patterns (`*` within one path part), compiled in.
pub const SERVER_ONLY: &str = include_str!("../rules/server-only.txt");

fn patterns(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().filter_map(|(i, l)| {
        let l = l.split('#').next().unwrap_or("").trim();
        (!l.is_empty()).then_some((i + 1, l))
    })
}

/// Whether an asset name is server-only (compared ignoring case, as the engine's file system does).
pub fn server_only(name: &str) -> bool {
    let lower = name.to_lowercase();
    patterns(SERVER_ONLY).any(|(_, p)| sets::glob(&p.to_lowercase(), &lower))
}

/// Refuses a manifest that would send a server-only file to browsers.
pub fn check_browser(manifest: &Manifest) -> Result<(), String> {
    match manifest.files.keys().find(|n| server_only(n)) {
        Some(n) => Err(format!("{n}: server-only (rules/server-only.txt); never in a browser manifest")),
        None => Ok(()),
    }
}

/// What [`add_profile`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ProfileSummary {
    /// Files added to `files` (new names).
    pub added: usize,
    /// Names the reference already had with the same contents.
    pub shared: usize,
    /// Files of the overlay the lists do not name, server-only ones included (left out).
    pub left_out: usize,
    /// Of those, server-only.
    pub server_only: usize,
    /// Files and uncompressed bytes the profile adds to `sets.base`.
    pub base_files: usize,
    pub base_bytes: u64,
    /// New objects stored gzipped.
    pub gzipped: usize,
}

/// Adds the overlay's files that the lists name to `manifest` and to its `sets.base`. A list line is an asset name or a
/// pattern (`cstrike/sound/radio/bot/*.wav`), matched against the overlay's files; each must match at least one, and
/// none may be server-only. A name the reference already has must have the same contents (a profile adds, it never
/// replaces). Each list is `(label, text)`.
pub fn add_profile(manifest: &mut Manifest, overlay: &Index, lists: &[(String, String)]) -> Result<ProfileSummary, String> {
    let mut names = BTreeSet::new();
    for (label, text) in lists {
        for (line, pattern) in patterns(text) {
            let hits: Vec<&String> = overlay.files.keys().filter(|n| sets::glob(pattern, n)).collect();
            if hits.is_empty() {
                return Err(format!("{label}:{line}: {pattern} matches no file of the profile"));
            }
            if let Some(n) = hits.iter().find(|n| server_only(n)) {
                return Err(format!("{label}:{line}: {n} is server-only (rules/server-only.txt)"));
            }
            names.extend(hits.into_iter().cloned());
        }
    }
    let mut summary = ProfileSummary::default();
    for name in overlay.files.keys() {
        if !names.contains(name) {
            summary.left_out += 1;
            summary.server_only += usize::from(server_only(name));
        }
    }
    for name in &names {
        let (path, _) = &overlay.files[name];
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (size, sha256) = scan::sha256_bytes(&data);
        // The reference's own name for the file, if it has one ignoring case.
        let existing = manifest.files.keys().find(|n| n.eq_ignore_ascii_case(name)).cloned();
        let name = match existing {
            Some(n) => {
                if manifest.files[&n].sha256 != sha256 {
                    return Err(format!("{name}: the reference has different contents under {n}; a profile adds files, it never replaces one"));
                }
                summary.shared += 1;
                n
            }
            None => {
                let packed = gzip(&data);
                let mut entry = FileEntry::new(size, sha256);
                if worth_gzip(size, packed.len() as u64) {
                    entry.stored = Some(Stored::Gzip);
                    entry.stored_size = Some(packed.len() as u64);
                    summary.gzipped += 1;
                }
                manifest.files.insert(name.clone(), entry);
                summary.added += 1;
                name.clone()
            }
        };
        let base = manifest.sets.entry("base".to_string()).or_default();
        if !base.contains(&name) && !manifest.sets.get("global").is_some_and(|g| g.contains(&name)) {
            let base = manifest.sets.get_mut("base").expect("inserted");
            base.push(name.clone());
            base.sort();
            summary.base_files += 1;
            summary.base_bytes += size;
        }
    }
    check_browser(manifest)?;
    manifest.validate()?;
    Ok(summary)
}

/// Looks a manifest name up in the overlay first, then in the game data (for `stage --overlay`).
pub fn find<'a>(name: &str, overlay: Option<&'a Index>, data: &'a Index) -> Option<(&'a str, &'a Path, u64)> {
    overlay.and_then(|o| o.get(name)).or_else(|| data.get(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_only_names() {
        for n in ["cstrike/maps/de_dust2.nav", "cstrike/MAPS/cs_office.NAV", "cstrike/botprofile.db", "cstrike/BotChatter.db", "cstrike/game_init.cfg"] {
            assert!(server_only(n), "{n}");
        }
        for n in ["cstrike/maps/de_dust2.bsp", "cstrike/sound/radio/bot/a.wav", "cstrike/models/hostagea.mdl"] {
            assert!(!server_only(n), "{n}");
        }
    }

    #[test]
    fn a_list_naming_a_server_only_file_is_refused() {
        let dir = std::env::temp_dir().join(format!("csrs-profile-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::create_dir_all(dir.join("sound/radio/bot")).unwrap();
        std::fs::write(dir.join("maps/x.nav"), b"nav").unwrap();
        std::fs::write(dir.join("sound/radio/bot/a.wav"), b"RIFF....").unwrap();
        let overlay = scan::index_game_dir(&dir, "cstrike").unwrap();
        let mut m = Manifest::new(Default::default());
        let refused = add_profile(&mut m, &overlay, &[("l".into(), "cstrike/maps/*.nav\n".into())]);
        assert!(refused.unwrap_err().contains("server-only"));
        let s = add_profile(&mut m, &overlay, &[("l".into(), "cstrike/sound/radio/bot/*.wav\n".into())]).unwrap();
        assert_eq!((s.added, s.base_files, s.left_out, s.server_only), (1, 1, 1, 1));
        assert_eq!(m.sets["base"], vec!["cstrike/sound/radio/bot/a.wav".to_string()]);
        // A manifest holding a server-only name is refused for browsers.
        m.files.insert("cstrike/maps/x.nav".into(), FileEntry::new(3, "0".repeat(64)));
        assert!(check_browser(&m).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
