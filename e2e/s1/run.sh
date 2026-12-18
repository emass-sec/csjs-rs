#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S1 live session: the unmodified engine (csjs-public-server image) loads a game library with -dll and
# one unmodified browser client (the A0 harness: e2e/a0/{drive.mjs,page.html,work}) joins de_dust2,
# then walks, turns, jumps, ducks and duck-jumps for about five minutes with cl_showerror 1 and
# developer 1, so the client's prediction corrections are recorded (PREDICTION=1 in drive.mjs).
#
# GAME=rust (default): crates/csrs-game-thin (scripts/build-game-thin.sh).
# GAME=c: the image's own ReGameDLL (/csjs/cs_server.so), loaded directly: the reference session.
# SPY=1: load crates/csrs-spy with -dll in front of the game library (engine -> spy -> library), which
#        records the user messages (messages.jsonl) and PM_Move calls, for the golden-message check.
# MAPCHANGE=1: after the movement script, the server runs `changelevel de_dust2` and the client moves
#        again on the new map at once (S1 lifetime check: one process, two maps). The headless browser is
#        killed for memory 12-30 s after a level change with either library, so the second map gets about
#        10 s of movement. Debug variants: PROBE=1 (memory and screenshots), stack, frames [JOIN_NOW=1], 0 (wait 45 s).
# CYCLES=n: movement cycles of about 30 s (default 10, about five minutes).
# Both libraries get the same keys: 2 and 5 join CT and pick a model on the C server (team and class
# menus); on the Rust server, which joins everyone as CT and shows no menu, they are weapon-slot
# commands that do nothing.
#
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... e2e/s1/run.sh <run-name>
# Recorder check: before moving, the server lifts the player by 10 and then 100 units (ent_fire), which
# must show as one prediction error and one teleport in the "control" report.
# Output: e2e/s1/out/<run-name>/ (gitignored): server.log, player.jsonl (with the prediction
# reports), screenshots, and with SPY=1 the spy's files in spy/.
set -e
{ # one block: sh parses the whole script before running it, so editing it mid-run is safe
: "${GAME_DATA:?}"; : "${STAGE:?}"; : "${VALVE_ZIP:?}"
RUN="${1:?run name}"; GAME="${GAME:-rust}"; CYCLES="${CYCLES:-10}"; PROBE="${PROBE:-quick}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"; A0="$ROOT/e2e/a0"
OUT="$HERE/out/$RUN"; NET=csrs-s1; LIB="$ROOT/target/i686-unknown-linux-gnu/release"
BROWSER_MEM="${BROWSER_MEM:-4500m}"
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
mkdir -p "$OUT/spy" "$OUT/player"
mounts=""
case "$GAME" in
  rust) [ -f "$LIB/libcsrs_game_thin.so" ] || { echo "build first: scripts/build-game-thin.sh" >&2; exit 1; }
        if [ "${SPY:-0}" = 1 ]; then mounts="--mount type=bind,src=$LIB/libcsrs_game_thin.so,dst=/csjs/cs_server.so,readonly"; dll=/gamelib/libcsrs_spy.so
        else dll=/gamelib/libcsrs_game_thin.so; fi ;;
  c)    if [ "${SPY:-0}" = 1 ]; then dll=/gamelib/libcsrs_spy.so; else dll=/csjs/cs_server.so; fi ;;
  *)    echo "GAME is rust or c" >&2; exit 1 ;;
esac
if [ "$GAME" = rust ]; then gamelib_sha=$(sha256sum "$LIB/libcsrs_game_thin.so" | cut -c1-64)
else gamelib_sha=$(docker run --rm --network none --entrypoint sha256sum csjs-public-server /csjs/cs_server.so | cut -c1-64); fi
printf 'game=%s\nspy=%s\nmapchange=%s\ncycles=%s\ngame_library_sha256=%s\ngit_head=%s\n' "$GAME" "${SPY:-0}" "${MAPCHANGE:-0}" "$CYCLES" \
  "$gamelib_sha" "$(git -C "$ROOT" rev-parse --short HEAD)" > "$OUT/run.txt"

docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
cleanup() { docker stop -t 3 csrs-s1-player csrs-s1-server csrs-s1-assets >/dev/null 2>&1 || true; docker network rm "$NET" >/dev/null 2>&1 || true; }
trap cleanup EXIT
trap 'exit 130' INT TERM

# shellcheck disable=SC2086
docker run -d -i --rm --name csrs-s1-server --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$LIB,dst=/gamelib,readonly" $mounts \
  -v "$OUT/spy:/out" -e CSRS_SPY_OUT=/out --entrypoint /csjs/xash csjs-public-server \
  -game cstrike -rodir /data -dll "$dll" -console +hostname s1 +maxplayers 4 +map de_dust2 >/dev/null
server_cmd() { docker exec csrs-s1-server sh -c 'printf "%s\n" "$1" > /proc/1/fd/0' _ "$1"; }
sleep 6
# The C server's round rules: no freeze time, so both libraries let the player move at once.
[ "$GAME" = c ] && { server_cmd "mp_freezetime 0"; server_cmd "mp_autoteambalance 0"; server_cmd "mp_limitteams 0"; server_cmd "sv_restart 1"; }
# Positive control for the prediction recorder: the engine's entity tools (sv_client.c:3129, ent_fire
# "moveup", :2710-2726) move the player on the server only, which the client must see as a correction.
server_cmd "sv_enttools_enable 1"

docker run -d --rm --name csrs-s1-assets --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$STAGE,dst=/stage,readonly" \
  --mount "type=bind,src=$ROOT/target/release/csrs-assets,dst=/csrs-assets,readonly" \
  rust:1-bookworm /csrs-assets serve /stage --listen 0.0.0.0:8081 >/dev/null
sleep 2

# One movement cycle, about 30 s: run, jump while running, turn, duck-walk, back and strafe, a
# standing jump, a duck-jump, a run into a wall direction change. ArrowLeft/ArrowRight turn
# (+left/+right in the default binds).
cycle="hold:KeyW:3 hold:KeyW+Space:1 hold:KeyW:1 hold:ArrowLeft:1 hold:KeyW:2 hold:KeyW+ControlLeft:2
  hold:KeyS:2 hold:KeyA:2 hold:KeyD:2 key:Space wait:1 hold:ControlLeft+Space:1 wait:1 hold:ArrowRight:2
  hold:KeyW+KeyA:2 hold:KeyW+KeyD:2 hold:ArrowLeft:1 hold:KeyW:2 wait:1"
moves=""; i=0; while [ "$i" -lt "$CYCLES" ]; do moves="$moves $cycle mark:cycle_$i"; i=$((i + 1)); done
actions="wait:4 key:2 wait:2 key:5 wait:6 con:developer%201 con:cl_showerror%201 con:fps_max%2060 wait:2 shot:spawned
  pred:join con:ent_fire%201%20moveup%2010 wait:3 con:ent_fire%201%20moveup%20100 wait:3 pred:control $moves shot:after_moves pred:after_moves"
if [ "${MAPCHANGE:-0}" = 1 ]; then
  # The server changes level when it sees the mark; the client reconnects on its own. Key 2 and 5
  # again: the C server shows the team menu after a level change too.
  probe=""; [ "${PROBE:-0}" = 1 ] && { j=0; while [ "$j" -lt 15 ]; do probe="$probe wait:3 mem:p$j shot:p$j"; j=$((j + 1)); done; }
  [ "${PROBE:-0}" = stack ] && probe="wait:25 stack:s0 wait:2 stack:s1 wait:2 stack:s2"
  # PROBE=quick: move as soon as the new map is up. The headless browser is killed for memory 12-30 s
  # after a level change, with either game library (docs/s1-results.md), so the usual 45 s wait is
  # too long. On the C server the player first joins (keys 2 and 5).
  [ "${PROBE:-0}" = quick ] && { [ "$GAME" = c ] && probe="wait:3 key:2 wait:1 key:5 wait:2" || probe="wait:4";
    probe="$probe shot:new_map pred:after_change hold:KeyW:3 hold:KeyW+Space:1 hold:KeyW+ControlLeft:2 hold:KeyS:2 key:Space wait:1 shot:new_map_moved pred:new_map_moves mark:new_map_done"; }
  [ "${PROBE:-0}" = frames ] && [ "${JOIN_NOW:-0}" = 1 ] && probe="wait:4 key:2 wait:2 key:5"
  [ "${PROBE:-0}" = frames ] && { j=0; while [ "$j" -lt 15 ]; do probe="$probe wait:2 pred:f$j"; j=$((j + 1)); done; }
  actions="$actions mark:change_now ${probe:-wait:45} key:2 wait:2 key:5 wait:6 shot:new_map pred:after_change
    hold:KeyW:3 hold:KeyW+Space:1 hold:ControlLeft:2 hold:KeyS:2 key:Space wait:2 shot:new_map_moved pred:new_map_moves"
fi
DEADLINE=$((CYCLES * 40 + 400))
docker run --rm --name csrs-s1-player --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
  --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g -e PREDICTION="${PREDICTION:-1}" -e CONSOLE_ALL="${CONSOLE_ALL:-0}" -e CHROME_LOG="${CHROME_LOG:-0}" -e DEBUG="$( [ "${CHROME_LOG:-0}" = 1 ] && echo pw:browser )" \
  -e VISIT=player -e QUERY="ws=ws://csrs-s1-server:27016/ws&assets=http://csrs-s1-assets:8081/&name=player" \
  -e ACTIONS="$(echo $actions)" -e STAY=5 -e DEADLINE="$DEADLINE" -e PROFILE=/out/profile \
  -v "$A0:/harness:ro" -v "$A0/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT/player:/out" \
  mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/player.jsonl" 2> "$OUT/player.err" &
PLAYER=$!
# Server-side steps keyed to the client's marks: `status` after the first movement cycle (the
# exit criterion "status lists the player"), and the level change.
status_done=0
while kill -0 "$PLAYER" 2>/dev/null; do
  if [ "$status_done" = 0 ] && grep -q '"text":"cycle 0"' "$OUT/player.jsonl" 2>/dev/null; then server_cmd "status"; status_done=1; fi
  if [ "${MAPCHANGE:-0}" = 1 ] && grep -q '"text":"change now"' "$OUT/player.jsonl" 2>/dev/null; then server_cmd "changelevel de_dust2"; echo "changelevel sent"; break; fi
  sleep 1
done
wait "$PLAYER" || true
sleep 3
docker logs csrs-s1-server 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$OUT/server.log" || true
rm -rf "$OUT/player/profile"
grep -h '"visit-playable"\|"visit-end"\|"kind":"error"\|start-failed\|pageerror\|"deadline"' "$OUT/player.jsonl" | cut -c1-240 || true
grep -h '"kind":"prediction"' "$OUT/player.jsonl" | sed 's/,"events":\[[^]]*\]//g' || true
grep -i 'csjs-rs\|panic\|Host_Error\|error' "$OUT/server.log" | head -20 || true
exit
}
