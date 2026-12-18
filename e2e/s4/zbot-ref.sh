#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 task 9 (D33): the C reference session with zBot, for the Rust-hosted comparison
# (crates/csrs-gamedll/tests/zbot_ref.rs). The reference engine loads ReGameDLL through the spy (engine-call log,
# CALLLOG=1, docs/calllog-format.md), with a bot profile's files over /csjs/cstrike (game_init.cfg with bot_enable 1,
# the profile and chatter databases, the pinned navigation mesh, the chatter and hostage files: configs/README.md),
# loads the map, then takes console lines on its standard input as an operator types them: the bot cvars, two bots
# per team, PLAY seconds of play, then quit. No network, no director scenario.
#
# Usage: e2e/s4/zbot-ref.sh <name>   output: private/s9/zbot-ref/<name>/ (gitignored: the log names private files)
# Inputs: PROFILE (default private/s9/game-zbot: the entries under it are mounted over /csjs/cstrike/<entry>),
# GAME_DATA, GAMELIB (default target/refs/regamedll-x87/cs_server.so) and ENGINE (default
# target/refs/engine-sse2/xash), the pair of the M1 reference (calllog-dust2-v3), MAP (default de_dust2), PLAY
# (seconds of play after the bots are added, default 30), BOTS (console lines, default two bot_add_t, two bot_add_ct;
# set and empty: no bots, for the improved hostages: PROFILE=private/s9/game-hostage-ai MAP=cs_office BOTS=), LEVELS
# (S4-R R10: maps to change to in turn, `changelevel` typed after each PLAY seconds, each played PLAY seconds too).
# Needs the spy (scripts/build-spy.sh). started.txt holds the Unix time at start, for rng_oracle's --around.
set -euo pipefail
{
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
name=${1:?usage: zbot-ref.sh <name>}
case $name in *[!A-Za-z0-9._-]*) echo "bad name" >&2; exit 2;; esac
out=$repo/private/s9/zbot-ref/$name
[ -e "$out" ] && { echo "$out exists; choose another name" >&2; exit 1; }
data=${GAME_DATA:-$HOME/code/csjs/website/public/game-data}
profile=$(realpath "${PROFILE:-$repo/private/s9/game-zbot}")
gamelib=$(realpath "${GAMELIB:-$repo/target/refs/regamedll-x87/cs_server.so}")
engine=$(realpath "${ENGINE:-$repo/target/refs/engine-sse2/xash}")
# The library's build, named in reference.txt and the spy's label (S4-R R10: the x87 or the SSE2 build).
libname=$(basename "$(dirname "$gamelib")")
map=${MAP:-de_dust2}
play=${PLAY:-30}
spy=$repo/target/i686-unknown-linux-gnu/release
test -f "$spy/libcsrs_spy.so" || { echo "build the spy first: scripts/build-spy.sh" >&2; exit 1; }
test -f "$profile/game_init.cfg" || { echo "$profile has no game_init.cfg" >&2; exit 1; }
mkdir -p "$out/spy"
mounts=(--mount "type=bind,src=$data,dst=/data,readonly" --mount "type=bind,src=$spy,dst=/spy,readonly"
  --mount "type=bind,src=$out/spy,dst=/out" --mount "type=bind,src=$gamelib,dst=/csjs/cs_server.so,readonly"
  --mount "type=bind,src=$engine,dst=/csjs/xash,readonly")
for e in "$profile"/*; do
  mounts+=(--mount "type=bind,src=$e,dst=/csjs/cstrike/$(basename "$e"),readonly")
done
{
  printf 'map=%s\nplay=%s\nprofile=%s\nlevels=%s\n' "$map" "$play" "$(basename "$profile")" "${LEVELS:-}"
  printf 'game_library=%s\ngame_library_sha256=%s\nengine_sha256=%s\n' "$libname" "$(sha256sum "$gamelib" | cut -c1-64)" "$(sha256sum "$engine" | cut -c1-64)"
  printf 'nav_sha256=%s\n' "$(sha256sum "$profile/maps/$map.nav" 2>/dev/null | cut -c1-64)"
} > "$out/reference.txt"
cname=csrs-zbot-ref-$$
trap 'docker rm -f "$cname" >/dev/null 2>&1 || true' EXIT
trap 'exit 130' INT TERM
date +%s > "$out/started.txt"
# The command line of the M1 reference (e2e/s05/scenario.sh) with the bot test's round settings.
docker run -d -i --name "$cname" --network none --memory 2g "${mounts[@]}" \
  -e CSRS_SPY_OUT=/out -e CSRS_SPY_CALLLOG=1 -e CSRS_SPY_REFERENCE="zbot-${libname#regamedll-}-lib+sse2-engine" \
  --user "$(id -u):$(id -g)" --entrypoint /csjs/xash csjs-public-server \
  -game cstrike -rodir /data -dll /spy/libcsrs_spy.so -console \
  +maxplayers 8 +mp_freezetime 2 +mp_roundtime 2 +mp_timelimit 0 +mp_limitteams 0 +mp_autoteambalance 0 \
  +mp_buytime 0.5 +sys_ticrate 100 +sv_cheats 0 +sv_hibernate_when_empty 0 +map "$map" >/dev/null
console() { docker exec "$cname" sh -c 'printf "%s\n" "$1" > /proc/1/fd/0' _ "$1"; echo "$1" >> "$out/console.txt"; }
sleep 8
# BOTS unset: two bots per team; BOTS set and empty: no bots and no bot cvars (the improved hostages alone).
BOTS=${BOTS-"bot_add_t;bot_add_t;bot_add_ct;bot_add_ct"}
if [ -n "$BOTS" ]; then
  # The bot cvars first (the game registered them in GameInit: bot_enable is 1), then the bots.
  for l in "bot_join_after_player 0" "bot_difficulty 1" "bot_chatter normal" "mp_autokick 0"; do console "$l"; done
  sleep 1
  IFS=';' read -r -a lines <<< "$BOTS"
  for l in "${lines[@]}"; do console "$l"; done
fi
sleep "$play"
for m in ${LEVELS:-}; do
  console "changelevel $m"
  sleep "$play"
done
console "quit"
timeout 60 docker wait "$cname" >/dev/null || echo "the server did not quit in 60 s" >&2
docker logs "$cname" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$out/server.log" || true
grep -a 'csrs-spy\|rror\|nav\|Nav' "$out/server.log" | tail -20
ls -la "$out/spy"
exit 0
}
