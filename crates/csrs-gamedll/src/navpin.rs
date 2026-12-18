// SPDX-License-Identifier: GPL-3.0-or-later
//! Navigation-mesh pins (S4-R R6, review M2 and 11.3). The bundled zBot loader copies a length read from the file
//! into a 256-byte stack buffer without a check (`game_shared/bot/nav_file.cpp`, `PlaceDirectory::Load`; fixed
//! upstream in `2b31a76`, which the reference library lacks), so a malformed `.nav` is memory corruption in the
//! process. Every mesh the library reads comes through `LOAD_FILE_FOR_ME` (`SteamFile`, `game_shared/steam_util.h`),
//! so [`check`] runs on the exact bytes about to be lent: a `.nav` whose path, size and SHA-256 are not a line of
//! `refs/upstream/nav-meshes.tsv` is refused before the library sees it, unless the operator passed the explicit
//! override (`Config::allow_unpinned_nav`, `csrs-server --allow-unpinned-nav`). A refusal reads to the library as a
//! missing file (bots are then unavailable on that map); there is no fallback to another file.

use sha2::{Digest, Sha256};

const PINS: &str = include_str!("../../../refs/upstream/nav-meshes.tsv");

/// Whether a game path names a navigation mesh.
pub(crate) fn is_nav(path: &str) -> bool {
    path.len() >= 4 && path[path.len() - 4..].eq_ignore_ascii_case(".nav")
}

fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// `Ok` for pinned bytes; otherwise the operator's message. `path` as the game asked (`maps\de_dust2.nav`).
pub(crate) fn check(path: &str, bytes: &[u8]) -> Result<(), String> {
    check_with(PINS, path, bytes)
}

fn check_with(pins: &str, path: &str, bytes: &[u8]) -> Result<(), String> {
    let want = path.replace('\\', "/").to_ascii_lowercase();
    let hash = sha256_hex(bytes);
    let pinned = pins.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).any(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        f.len() >= 4 && f[1].eq_ignore_ascii_case(&want) && f[2] == bytes.len().to_string() && f[3] == hash
    });
    if pinned {
        Ok(())
    } else {
        Err(format!(
            "refused navigation mesh {path} ({} bytes, sha256 {hash}): not pinned in refs/upstream/nav-meshes.tsv; the bundled loader is unsafe on a malformed mesh (review 11.3). Bots stay unavailable on this map; pass --allow-unpinned-nav to load it anyway",
            bytes.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pinned_paths_sizes_and_hashes_pass() {
        assert!(is_nav("maps\\de_dust2.nav") && is_nav("MAPS/X.NAV") && !is_nav("maps/x.bsp") && !is_nav("nav"));
        // A pin line built for a test: the same check, one table.
        let line = PINS.lines().find(|l| !l.starts_with('#') && !l.trim().is_empty()).expect("a pin");
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f[3].len(), 64, "sha256 column");
        // Real mesh bytes are game-derived and not in Git, so any bytes here are unpinned.
        let e = check(&f[1].replace('/', "\\"), b"not a mesh").unwrap_err();
        assert!(e.contains("not pinned") && e.contains("--allow-unpinned-nav") && e.contains(&sha256_hex(b"not a mesh")), "{e}");
    }

    #[test]
    fn one_changed_byte_a_wrong_path_or_size_is_refused() {
        let mesh: Vec<u8> = (0..4096u32).map(|i| (i * 7 + 3) as u8).collect();
        let pins = format!("# map\tfile\tsize\tsha256\nde_x\tmaps/de_x.nav\t{}\t{}\t1\t1\n", mesh.len(), sha256_hex(&mesh));
        assert_eq!(check_with(&pins, "maps\\de_x.nav", &mesh), Ok(()));
        assert_eq!(check_with(&pins, "MAPS/DE_X.NAV", &mesh), Ok(()));
        for i in [0, 1, 2047, 4095] {
            let mut bad = mesh.clone();
            bad[i] ^= 1;
            assert!(check_with(&pins, "maps\\de_x.nav", &bad).is_err(), "byte {i} changed");
        }
        assert!(check_with(&pins, "maps\\de_y.nav", &mesh).is_err(), "another map's name");
        assert!(check_with(&pins, "maps\\de_x.nav", &mesh[..4095]).is_err(), "short");
    }
}
