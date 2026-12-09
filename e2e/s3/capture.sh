#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S3 reference capture (D18): two unmodified browser clients play on the ORIGINAL ReGameDLL server
# (csjs-public-server, ReGameDLL loaded directly with -dll, no Metamod/AMX Mod X), and every
# WebSocket message between them passes through csrs-capture's byte-transparent proxy.
#
#   browser (T)  ─┐
#                 ├─ ws://csrs-s3-proxy:27016/ws ── csrs-capture proxy ── csrs-s3-server:27016
#   browser (CT) ─┘
#
# SPY=1 (default) loads the S0.5 spy in front of ReGameDLL (engine -> spy -> ReGameDLL, the spy only
# records), so the user messages the game wrote (spy/messages.jsonl) can be compared with what the
# protocol decoders find on the wire. SPY=0: ReGameDLL alone.
#
# Scenario, about 2-3 minutes, chosen for protocol variety rather than gameplay:
#   both join through the team and class menus (VGUI menus, TeamInfo, ...), buy (money, StatusIcon,
#   WeaponList state), chat (SayText), knife, fire and reload (events, temp entities), throw an HE
#   grenade (a moving entity, explosion, Damage), then T moves CT in front of itself with the engine's
#   entity tools (ent_fire <n> movehere, sv_client.c:2710-2716) and fires: Damage, DeathMsg,
#   ScoreInfo, round end (TextMsg, SendAudio, TeamScore) and a new round (ResetHUD, RoundTime).
#   In the next round CT does the same to T. Then the server changes level (svc_changing and a
#   second sign-on), and both clients rejoin.
#
# The headless browsers' memory grows while firing (docs/headless-browser-memory.md): each browser is
# capped, and a watchdog stops both browsers when the VM's MemAvailable falls below WATCH_FLOOR_MB.
#
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... e2e/s3/capture.sh <run-name>
# Needs: scripts/build-spy.sh (SPY=1), scripts/cargo.sh build --release -p csrs-capture -p csrs-assets,
#        e2e/a0/prepare.sh (the client copy in e2e/a0/work).
# Output: private/s3/<run-name>/ (gitignored; captures can hold file-transfer bytes): capture.cap,
#         spy/, server.log, terrorist.jsonl, counter.jsonl, proxy.log, mem.log, run.txt.
set -e
{ # one block: sh parses the whole script before running it, so editing it mid-run is safe
: "${GAME_DATA:?}"; : "${STAGE:?}"; : "${VALVE_ZIP:?}"
RUN="${1:?run name}"; SPY="${SPY:-1}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"; A0="$ROOT/e2e/a0"
OUT="$ROOT/private/s3/$RUN"; NET=csrs-s3; LIB="$ROOT/target/i686-unknown-linux-gnu/release"
BIN="$ROOT/target/release"
BROWSER_MEM="${BROWSER_MEM:-4000m}"; WATCH_FLOOR_MB="${WATCH_FLOOR_MB:-2000}"; STAY="${STAY:-15}"
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
[ -x "$BIN/csrs-capture" ] && [ -x "$BIN/csrs-assets" ] || { echo "build first: scripts/cargo.sh build --release -p csrs-capture -p csrs-assets" >&2; exit 1; }
[ "$SPY" = 1 ] && { [ -f "$LIB/libcsrs_spy.so" ] || { echo "build the spy first: scripts/build-spy.sh" >&2; exit 1; }; }
mkdir -p "$OUT/spy" "$OUT/terrorist" "$OUT/counter"
dll=/csjs/cs_server.so; [ "$SPY" = 1 ] && dll=/gamelib/libcsrs_spy.so
printf 'spy=%s\nimage=%s\ngit_head=%s\nbrowser_mem=%s\nwatch_floor_mb=%s\n' "$SPY" \
  "$(docker image inspect csjs-public-server --format '{{.Id}}' | cut -c8-19)" "$(git -C "$ROOT" rev-parse --short HEAD)" \
  "$BROWSER_MEM" "$WATCH_FLOOR_MB" > "$OUT/run.txt"

docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
PLAYERS="csrs-s3-terrorist csrs-s3-counter"
cleanup() {
  [ -n "${WATCH:-}" ] && kill "$WATCH" 2>/dev/null
  docker stop -t 3 $PLAYERS csrs-s3-proxy csrs-s3-server csrs-s3-assets >/dev/null 2>&1 || true
  docker network rm "$NET" >/dev/null 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# Watchdog: the VM restarted during a browser run (session 12); stop the browsers before memory runs out.
( while :; do
    a=$(awk '/^MemAvailable/ {print int($2 / 1024)}' /proc/meminfo)
    echo "$(date +%s) $a" >> "$OUT/mem.log"
    if [ "$a" -lt "$WATCH_FLOOR_MB" ]; then
      echo "watchdog: MemAvailable $a MB below $WATCH_FLOOR_MB MB, stopping the browsers" | tee -a "$OUT/watchdog.log" >&2
      docker stop -t 1 $PLAYERS >/dev/null 2>&1 || true
    fi
    sleep 1
  done ) & WATCH=$!

docker run -d -i --rm --name csrs-s3-server --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$LIB,dst=/gamelib,readonly" \
  -v "$OUT/spy:/out" -e CSRS_SPY_OUT=/out --entrypoint /csjs/xash csjs-public-server \
  -game cstrike -rodir /data -dll "$dll" -console +hostname s3 +maxplayers 4 +map de_dust2 >/dev/null
server_cmd() { docker exec csrs-s3-server sh -c 'printf "%s\n" "$1" > /proc/1/fd/0' _ "$1"; }
sleep 6
server_cmd "mp_startmoney 16000"; server_cmd "mp_roundtime 1"; server_cmd "mp_freezetime 2"
server_cmd "mp_autoteambalance 0"; server_cmd "mp_limitteams 0"; server_cmd "sv_enttools_enable 1"; server_cmd "sv_restart 1"

docker run -d --rm --name csrs-s3-proxy --network "$NET" -u "$(id -u):$(id -g)" -v "$OUT:/out" \
  --mount "type=bind,src=$BIN/csrs-capture,dst=/csrs-capture,readonly" \
  rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-s3-server:27016 -o /out/capture.cap >/dev/null
docker run -d --rm --name csrs-s3-assets --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$STAGE,dst=/stage,readonly" --mount "type=bind,src=$BIN/csrs-assets,dst=/csrs-assets,readonly" \
  rust:1-bookworm /csrs-assets serve /stage --listen 0.0.0.0:8081 >/dev/null
sleep 2

# player <name> <actions>: one browser, its own profile, connected through the proxy.
player() {
  docker run --rm --name "csrs-s3-$1" --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
    --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g \
    -e VISIT="$1" -e QUERY="ws=ws://csrs-s3-proxy:27016/ws&assets=http://csrs-s3-assets:8081/&name=$1" \
    -e ACTIONS="$(echo $2)" -e STAY="$STAY" -e DEADLINE=420 -e PROFILE=/out/profile \
    -v "$A0:/harness:ro" -v "$A0/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT/$1:/out" \
    mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/$1.jsonl" 2> "$OUT/$1.err" || true
}
# Keys: team menu 1 = T, 2 = CT, 5 = auto class; weapon slots 1 primary, 3 knife, 4 grenades.
# Buys come after the "Game Commencing" restart (about 3 s after both teams have a player), which
# resets money and inventory (S0.5 runs 2 and 3). "%20" is a space in console commands.
T_ACTIONS="wait:4 key:1 wait:2 key:5 wait:14 con:fps_max%2030 con:ak47 con:vesthelm con:primammo con:hegrenade
  con:say%20hello%20from%20T mark:t_bought key:3 mouse:1 key:1 hold:KeyW:2 key:Space mouse:1 key:KeyR wait:3
  key:4 mouse:1 wait:3 key:1 con:ent_fire%202%20movehere wait:1 mouse:3 mark:t_fired wait:25 mark:t_done
  wait:8 key:1 wait:2 key:5 wait:10 hold:KeyW:2 mark:t_rejoined"
CT_ACTIONS="wait:4 key:2 wait:2 key:5 wait:14 con:fps_max%2030 con:m4a1 con:vesthelm con:primammo con:deagle
  con:say_team%20hello%20from%20CT mark:ct_bought hold:KeyD:2 wait:16 con:ent_fire%201%20movehere wait:1 mouse:3
  mark:ct_fired wait:10 mark:ct_done wait:8 key:2 wait:2 key:5 wait:10 hold:KeyA:2 mark:ct_rejoined"
player terrorist "$T_ACTIONS" & P1=$!
sleep 5
player counter "$CT_ACTIONS" & P2=$!
# Server-side step keyed to the clients' marks: the level change once both have done their part.
changed=0
while kill -0 "$P1" 2>/dev/null || kill -0 "$P2" 2>/dev/null; do
  if [ "$changed" = 0 ] && grep -q '"text":"t done"' "$OUT/terrorist.jsonl" 2>/dev/null && grep -q '"text":"ct done"' "$OUT/counter.jsonl" 2>/dev/null; then
    server_cmd "status"; server_cmd "changelevel de_dust2"; echo "changelevel sent"; changed=1
  fi
  sleep 1
done
wait $P1 $P2 || true
sleep 2
docker logs csrs-s3-proxy > "$OUT/proxy.log" 2>&1 || true
docker logs csrs-s3-server 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$OUT/server.log" || true
rm -rf "$OUT/terrorist/profile" "$OUT/counter/profile"
grep -h '"visit-playable"\|"visit-end"\|"mark"\|"kind":"error"\|start-failed\|pageerror\|"deadline"' "$OUT"/*.jsonl | cut -c1-200 || true
cat "$OUT/watchdog.log" 2>/dev/null || true
echo "min MemAvailable (MB): $(sort -k2 -n "$OUT/mem.log" | head -1 | cut -d' ' -f2)"
exit
}
