// SPDX-License-Identifier: GPL-3.0-or-later
//! `trace`: run the existing CSJS server image for each map and record the
//! game files it opens while loading (the ground truth for code-driven
//! precaches that `deps` cannot see). Promoted from
//! `experiments/map-deps/trace-server.sh`.
//!
//! One throwaway container (`--rm`) runs all maps. `strace` is installed inside
//! that container only; game data is mounted read-only; no ports are published.
//! Each map's raw list holds every path opened successfully under `/data`
//! (directories, all WADs and other maps' BSPs included). `sets` filters it.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

pub const DEFAULT_IMAGE: &str = "csjs-public-server";
/// The map is loaded in about 1 s (A0.0 server logs); 25 s matches the study.
pub const DEFAULT_SECONDS: u32 = 25;

const MAP_MARKER: &str = "@@ csrs-trace map ";
const LOADED_MARKER: &str = "@@ csrs-trace loaded ";

/// The shell script run in the container: `sh -c SCRIPT sh <seconds> <map>...`.
/// Maps arrive as positional parameters, never interpolated into the script.
/// For each map it prints a map marker, a loaded marker when the console log
/// shows ReGameDLL's `Mapchange to <map>` line, then the sorted opened paths.
pub const SCRIPT: &str = r##"set -eu
secs=$1; shift
apt-get update -qq >/dev/null 2>&1 && apt-get install -y -qq strace >/dev/null 2>&1 || { echo "csrs-trace: installing strace failed" >&2; exit 3; }
for map in "$@"; do
  timeout -s INT "$secs" strace -f -qq -e trace=openat -e status=successful -o /tmp/t \
    /csjs/xash -game cstrike -rodir /data -dll /csjs/cstrike/addons/metamod/dlls/metamod.so -console +maxplayers 16 +map "$map" >/tmp/log 2>&1 || true
  echo "@@ csrs-trace map $map"
  if grep -q -- "Mapchange to $map " /tmp/log; then echo "@@ csrs-trace loaded $map"; fi
  grep -o '"/data/[^"]*"' /tmp/t | tr -d '"' | sed 's|^/data/||' | sort -u || true
  rm -f /tmp/t /tmp/log
done
"##;

/// Arguments for `docker` (without the program name).
pub fn docker_args(game_data: &Path, image: &str, seconds: u32, maps: &[String]) -> Vec<OsString> {
    let mut mount = OsString::from("type=bind,src=");
    mount.push(game_data.as_os_str());
    mount.push(",dst=/data,readonly");
    let mut args: Vec<OsString> = ["run", "--rm", "--user", "root", "--mount"].iter().map(OsString::from).collect();
    args.push(mount);
    args.extend(["--entrypoint", "sh", image, "-c", SCRIPT, "sh"].iter().map(OsString::from));
    args.push(seconds.to_string().into());
    args.extend(maps.iter().map(OsString::from));
    args
}

/// Splits the container's stdout into one raw path list per map. Every
/// requested map must appear, in order, with its loaded marker.
pub fn parse_output(stdout: &str, maps: &[String]) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut result: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut loaded = Vec::new();
    let mut order = Vec::new();
    let mut current: Option<String> = None;
    for line in stdout.lines() {
        if let Some(map) = line.strip_prefix(MAP_MARKER) {
            if result.insert(map.to_string(), Vec::new()).is_some() {
                return Err(format!("map {map} traced twice"));
            }
            order.push(map.to_string());
            current = Some(map.to_string());
        } else if let Some(map) = line.strip_prefix(LOADED_MARKER) {
            loaded.push(map.to_string());
        } else if !line.is_empty() {
            let map = current.as_ref().ok_or_else(|| format!("output before the first map marker: {line:?}"))?;
            result.get_mut(map).expect("map inserted").push(line.to_string());
        }
    }
    if order != maps {
        return Err(format!("expected traces for {maps:?}, got {order:?}"));
    }
    if let Some(map) = maps.iter().find(|m| !loaded.contains(m)) {
        return Err(format!("{map}: the server log has no \"Mapchange to {map}\" line, so the map did not load"));
    }
    Ok(result)
}

/// Runs the server image once for all `maps` and returns their raw path lists.
pub fn run(game_data: &Path, image: &str, seconds: u32, maps: &[String]) -> Result<BTreeMap<String, Vec<String>>, String> {
    let game_data = game_data.canonicalize().map_err(|e| format!("{}: {e}", game_data.display()))?;
    let output = Command::new("docker")
        .args(docker_args(&game_data, image, seconds, maps))
        .output()
        .map_err(|e| format!("running docker: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "docker exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    parse_output(&String::from_utf8_lossy(&output.stdout), maps)
}

/// File name of a map's raw trace inside the traces directory.
pub fn file_name(map: &str) -> String {
    format!("{map}.opened.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maps(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_maps_in_order() {
        let out = "@@ csrs-trace map a\n@@ csrs-trace loaded a\ncstrike/\ncstrike/maps/a.bsp\n\
                   @@ csrs-trace map b\n@@ csrs-trace loaded b\nvalve/sound/x.wav\n";
        let r = parse_output(out, &maps(&["a", "b"])).unwrap();
        assert_eq!(r["a"], ["cstrike/", "cstrike/maps/a.bsp"]);
        assert_eq!(r["b"], ["valve/sound/x.wav"]);
    }

    #[test]
    fn rejects_a_map_that_did_not_load() {
        let out = "@@ csrs-trace map a\ncstrike/maps/a.bsp\n";
        assert!(parse_output(out, &maps(&["a"])).unwrap_err().contains("did not load"));
    }

    #[test]
    fn rejects_missing_or_stray_output() {
        assert!(parse_output("@@ csrs-trace map a\n@@ csrs-trace loaded a\n", &maps(&["a", "b"])).is_err());
        assert!(parse_output("cstrike/x\n", &maps(&[])).is_err());
    }

    #[test]
    fn maps_are_arguments_not_script_text() {
        let args = docker_args(Path::new("/g"), "img", 7, &maps(&["de_x"]));
        let tail: Vec<_> = args.iter().rev().take(3).rev().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(tail, ["sh", "7", "de_x"]);
        assert!(args.iter().any(|a| a == "type=bind,src=/g,dst=/data,readonly"));
        assert!(!SCRIPT.contains("de_x"));
    }
}
