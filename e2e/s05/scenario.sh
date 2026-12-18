#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# S0.5 coverage session: one map, one scenario, no browser. The spy's director creates fake players
# and drives them (crates/csrs-spy/src/director.rs); the recorder writes pmove.bin and pmove-v2.bin.
# Usage: e2e/s05/scenario.sh <scenario.scn> <map> <name>   (output: e2e/s05/out/<name>, gitignored)
# Needs: the csjs-public-server image, the spy built by scripts/build-spy.sh, the game data folder.
# Reference builds (refs/README.md): GAMELIB=<cs_server.so> and/or ENGINE=<xash> replace the image's
# files (read-only bind mounts); REFERENCE=<label> names the combination (default x87-original). The
# label and both hashes go into reference.txt and into the stream's STREAM_INFO. An existing output
# folder is never replaced (the x87 goldens live there): pick a new name.
set -euo pipefail
{
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
scn=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
map=$2
name=$3
data=${GAME_DATA:-$HOME/code/csjs/website/public/game-data}
limit=${LIMIT:-120}
out=$here/out/$name
if [ -e "$out" ]; then echo "$out exists; recordings are never overwritten, choose another name" >&2; exit 1; fi
mkdir -p "$out"
cp "$scn" "$out/scenario.scn"
spy=$repo/target/i686-unknown-linux-gnu/release
test -f "$spy/libcsrs_spy.so" || { echo "build the spy first: scripts/build-spy.sh" >&2; exit 1; }
reference=${REFERENCE:-x87-original}
refmounts=()
if [ -n "${GAMELIB:-}" ]; then
  gamelib=$(realpath "$GAMELIB"); refmounts+=(--mount "type=bind,src=$gamelib,dst=/csjs/cs_server.so,readonly")
  gamelib_sha=$(sha256sum "$gamelib" | cut -c1-64)
else
  gamelib_sha=$(docker run --rm --network none --entrypoint sha256sum csjs-public-server /csjs/cs_server.so | cut -c1-64)
fi
if [ -n "${ENGINE:-}" ]; then
  engine=$(realpath "$ENGINE"); refmounts+=(--mount "type=bind,src=$engine,dst=/csjs/xash,readonly")
  engine_sha=$(sha256sum "$engine" | cut -c1-64)
else
  engine_sha=$(docker run --rm --network none --entrypoint sha256sum csjs-public-server /csjs/xash | cut -c1-64)
fi
# Re-ask mode (crates/csrs-spy/src/ffi_reask.rs): REASK=<pmove-v2.bin> asks that recording's world
# queries again at the end of the scenario; the report is reask.md in the output folder.
if [ -n "${REASK:-}" ]; then
  refmounts+=(--mount "type=bind,src=$(realpath "$REASK"),dst=/reask.bin,readonly" -e CSRS_SPY_REASK=/reask.bin)
fi
# Random world queries (S4 task 2c, crates/csrs-spy/src/ffi_wqrandom.rs): WQRANDOM=<n>[,<seed>] asks generated
# questions at the end of the scenario; the answers go to sv-random.bin and pmove-random.bin.
if [ -n "${WQRANDOM:-}" ]; then
  refmounts+=(-e CSRS_SPY_WQRANDOM="$WQRANDOM")
fi
# Random visibility queries (S4 task 5c, crates/csrs-spy/src/ffi_visrandom.rs): VISRANDOM=<n>[,<seed>] records fat
# PVS/PAS sets, CheckVisibility answers and probe links at the end of the scenario, in vis-random.bin.
if [ -n "${VISRANDOM:-}" ]; then
  refmounts+=(-e CSRS_SPY_VISRANDOM="$VISRANDOM")
fi
# Engine-call log (S4 task 2b, crates/csrs-spy/src/ffi_calllog.rs): CALLLOG=1 writes calllog.jsonl and
# calllog-summary.tsv (docs/calllog-format.md).
if [ -n "${CALLLOG:-}" ]; then
  refmounts+=(-e CSRS_SPY_CALLLOG="$CALLLOG")
fi
# Generator trace (S4 task 6a): RNGTRACE=1 with an engine built from refs/patches/engine-rngtrace.patch writes
# rng-trace.tsv, every call into the engine's random generator with its caller and state (refs/README.md).
# Brush-model dump (S4 task 3a, crates/csrs-spy/src/ffi_mdump.rs): BSPDUMP=1 writes models.bin (format CSRSMD01,
# crates/csrs-spy/src/mdump.rs), the engine's loaded brush models, at the first server frame.
if [ -n "${RNGTRACE:-}" ]; then
  refmounts+=(-e CSRS_RNGTRACE=/out/rng-trace.tsv)
fi
if [ -n "${BSPDUMP:-}" ]; then
  refmounts+=(-e CSRS_SPY_BSPDUMP="$BSPDUMP")
fi
# Extra server arguments, e.g. SERVER_ARGS="+sv_hibernate_when_empty 0": the dedicated server otherwise sleeps 50 ms
# per frame while no real player is connected (fake players are not counted, Xash host.c:196-198 and :458-468).
read -r -a server_args <<< "${SERVER_ARGS:-}"
printf 'reference=%s\ngame_library_sha256=%s\nengine_sha256=%s\nmap=%s\nscenario=%s\nserver_args=%s\n' \
  "$reference" "$gamelib_sha" "$engine_sha" "$map" "$(basename "$scn")" "${SERVER_ARGS:-}" > "$out/reference.txt"
cname=csrs-s05-scn-$$
trap 'docker rm -f "$cname" >/dev/null 2>&1 || true' EXIT
trap 'exit 130' INT TERM
# No network: the fake players need none. The server ends itself at the scenario's `end` (quit);
# `timeout` is the backstop.
docker run --rm --name "$cname" --network none \
  --mount "type=bind,src=$data,dst=/data,readonly" \
  --mount "type=bind,src=$spy,dst=/spy,readonly" \
  --mount "type=bind,src=$out,dst=/out" \
  --mount "type=bind,src=$out/scenario.scn,dst=/scenario.scn,readonly" \
  "${refmounts[@]}" \
  -e CSRS_SPY_OUT=/out -e CSRS_SPY_SCENARIO=/scenario.scn \
  -e CSRS_SPY_REFERENCE="$reference" -e CSRS_SPY_GAMELIB_SHA256="$gamelib_sha" -e CSRS_SPY_ENGINE_SHA256="$engine_sha" \
  --user "$(id -u):$(id -g)" \
  --entrypoint timeout csjs-public-server -s INT "$limit" \
  /csjs/xash -game cstrike -rodir /data -dll /spy/libcsrs_spy.so -console \
  +maxplayers 4 +mp_freezetime 0 +mp_roundtime 9 +mp_timelimit 0 +mp_limitteams 0 +mp_autoteambalance 0 \
  +sys_ticrate 100 +sv_cheats 0 "${server_args[@]}" +map "$map" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$out/server.log" || true
grep -a 'csrs-spy\|rror' "$out/server.log" | tail -40
ls -la "$out"
exit 0
}
