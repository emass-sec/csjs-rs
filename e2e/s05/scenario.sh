#!/usr/bin/env bash
# S0.5 coverage session: one map, one scenario, no browser. The spy's director creates fake players
# and drives them (crates/csrs-spy/src/director.rs); the recorder writes pmove.bin and pmove-v2.bin.
# Usage: e2e/s05/scenario.sh <scenario.scn> <map> <name>   (output: e2e/s05/out/<name>, gitignored)
# Needs: the csjs-public-server image, the spy built by scripts/build-spy.sh, the game data folder.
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
rm -rf "$out"; mkdir -p "$out"
cp "$scn" "$out/scenario.scn"
spy=$repo/target/i686-unknown-linux-gnu/release
test -f "$spy/libcsrs_spy.so" || { echo "build the spy first: scripts/build-spy.sh" >&2; exit 1; }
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
  -e CSRS_SPY_OUT=/out -e CSRS_SPY_SCENARIO=/scenario.scn \
  --user "$(id -u):$(id -g)" \
  --entrypoint timeout csjs-public-server -s INT "$limit" \
  /csjs/xash -game cstrike -rodir /data -dll /spy/libcsrs_spy.so -console \
  +maxplayers 4 +mp_freezetime 0 +mp_roundtime 9 +mp_timelimit 0 +mp_limitteams 0 +mp_autoteambalance 0 \
  +sys_ticrate 100 +sv_cheats 0 +map "$map" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$out/server.log" || true
grep -a 'csrs-spy\|rror' "$out/server.log" | tail -40
ls -la "$out"
exit 0
}
