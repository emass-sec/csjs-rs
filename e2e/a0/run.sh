#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# A0 end-to-end runs on one machine (decision D8: no internet hosting). Containers on
# an --internal Docker network (no internet, no published ports), all --rm:
#   csrs-a0-server  the unmodified csjs-public-server, game data mounted read-only
#   csrs-a0-assets  `csrs-assets serve` on a staged tree (stand-in for R2 + CDN)
#   browser         headless Chromium (Playwright image) running drive.mjs
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... ./run.sh <scenario> [run-name]
# Scenarios: trace (A0.7 base-set recording, valve.zip path), menus (S4 M3: the same menu walk on
# the valve.zip path and on the staged sets, files opened and failed opens recorded in both), visits (first visit,
# second visit, changelevel, corrupted cache entry), fallback-zip (asset server down),
# removed (A0.8: STAGE_REMOVED from make-removed-stage.py; one file missing from the map
# set, one missing from the manifest), r2 (first, second and changelevel visits against
# R2_ASSETS; this one network is NOT internal, the browser needs the internet).
# Optional: SERVER_CFG (server.cfg mounted over the image's), GAME_INIT_CFG (a game_init.cfg for /csjs/cstrike, which
# the reference has none of; configs/README.md), PROFILE_DATA (a private folder holding cstrike/<entry>: each entry is
# mounted read-only over /csjs/cstrike/<entry>, found before the game data's -rodir; docs/zbot-audit.md), MAP (default de_dust2),
# NEXT_MAP (default cs_office), BROWSER_MEM (browser container memory cap, default 5g; session 6
# crashed the host during an uncapped trace run). Output: out/<run-name>/ (gitignored).
set -e
: "${GAME_DATA:?set GAME_DATA to the game-data directory}"
: "${VALVE_ZIP:?set VALVE_ZIP to valve.zip}"
SCENARIO="${1:?scenario}"; RUN="${2:-$SCENARIO}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"
OUT="$HERE/out/$RUN"; NET=csrs-a0-e2e; NETOPT=--internal
if [ "$SCENARIO" = r2 ]; then NET=csrs-a0-r2; NETOPT=""; fi
 MAP="${MAP:-de_dust2}"; BROWSER_MEM="${BROWSER_MEM:-5g}"; NEXT_MAP="${NEXT_MAP:-cs_office}"
mkdir -p "$OUT"
docker network inspect "$NET" >/dev/null 2>&1 || docker network create $NETOPT "$NET" >/dev/null
cleanup() { docker stop -t 2 csrs-a0-server csrs-a0-assets >/dev/null 2>&1 || true; docker network rm "$NET" >/dev/null 2>&1 || true; }
trap cleanup EXIT

start_server() {
  CFG=""; [ -n "${SERVER_CFG:-}" ] && CFG="--mount type=bind,src=$(realpath "$SERVER_CFG"),dst=/csjs/cstrike/server.cfg,readonly"
  [ -n "${GAME_INIT_CFG:-}" ] && CFG="$CFG --mount type=bind,src=$(realpath "$GAME_INIT_CFG"),dst=/csjs/cstrike/game_init.cfg,readonly"
  if [ -n "${PROFILE_DATA:-}" ]; then
    for e in "$PROFILE_DATA"/cstrike/*; do
      [ -e "$e" ] && CFG="$CFG --mount type=bind,src=$(realpath "$e"),dst=/csjs/cstrike/$(basename "$e"),readonly"
    done
  fi
  # shellcheck disable=SC2086
  docker run -d -i --rm --name csrs-a0-server --network "$NET" $CFG \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" csjs-public-server \
    +hostname e2e +maxplayers 4 +map "$MAP" >/dev/null
  sleep 8
}
server_cmd() { docker exec csrs-a0-server sh -c 'printf "%s\n" "$1" > /proc/1/fd/0' _ "$1"; echo "{\"kind\":\"server-cmd\",\"command\":\"$1\"}"; }
start_assets() {
  : "${STAGE:?set STAGE to a staged asset tree (csrs-assets stage)}"
  docker run -d --rm --name csrs-a0-assets --network "$NET" -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$STAGE,dst=/stage,readonly" \
    --mount "type=bind,src=$ROOT/target/release/csrs-assets,dst=/csrs-assets,readonly" \
    -v "$OUT:/out" rust:1-bookworm /csrs-assets serve /stage --listen 0.0.0.0:8081 --log /out/assets.log >/dev/null
  sleep 1
}
ASSETS="http://csrs-a0-assets:8081/"; WS="ws://csrs-a0-server:27016/ws"
# visit <name> <query> [actions]; env STAY, BG=1 to run in the background
visit() {
  before=$(cat "$OUT/assets.log" 2>/dev/null | wc -l)
  echo "$before" > "$OUT/$1.logstart"
  docker run --rm --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
    --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g \
    -e VISIT="$1" -e QUERY="$2" -e ACTIONS="${3:-}" -e STAY="${STAY:-10}" -e PROFILE=/out/profile -e FIND="${FIND:-}" \
    -v "$HERE:/harness:ro" -v "$HERE/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT:/out" \
    mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/$1.jsonl" 2>"$OUT/$1.err" || true
}
summary() {  # bytes the asset server sent during visit $1
  start=$(cat "$OUT/$1.logstart")
  tail -n +"$((start + 1))" "$OUT/assets.log" 2>/dev/null | awk -F'\t' -v v="$1" '
    $4==200 && $3 ~ /^\/a\// {n++; b+=$5} $4==200 && $3 ~ /^\/m\// {m++; mb+=$5} $4!=200 {e++}
    END {printf "{\"kind\":\"asset-transfer\",\"visit\":\"%s\",\"objects\":%d,\"object_bytes\":%d,\"manifest_requests\":%d,\"manifest_bytes\":%d,\"non_200\":%d}\n", v, n, b, m, mb, e}' | tee -a "$OUT/summary.jsonl"
  grep -h '"visit-end"\|"visit-playable"\|"kind":"error"\|start-failed\|valve-zip-served\|"kind":"found"\|not in the asset manifest' "$OUT/$1.jsonl" | tee -a "$OUT/summary.jsonl" || true
}
wait_playable() { for _ in $(seq 1 300); do grep -q '"visit-playable"' "$OUT/$1.jsonl" 2>/dev/null && return 0; sleep 1; done; return 1; }

case "$SCENARIO" in
  trace)
    start_server
    STAY=5 visit trace "ws=$WS&delivery=archive&trace=1" \
      "wait:3 key:1 wait:2 key:5 wait:4 hold:w:2 key:b wait:2 key:Escape hold:Tab:2 key:Escape wait:2 key:Escape wait:1 mark:done"
    summary trace ;;
  menus)
    # Team and class, then the buy menu: each category (1 pistols .. 8 equipment), focus moved down
    # its items with the arrow keys and the mouse swept over the menu, so that every weapon image and
    # menu sound the walk can reach is opened; Escape between categories; then the scoreboard.
    start_server; start_assets
    walk="wait:3 key:1 wait:2 key:5 wait:4"
    for c in 1 2 3 4 5 8; do
      walk="$walk key:b wait:2 key:$c wait:1 key:ArrowDown key:ArrowDown key:ArrowDown key:ArrowUp move:60,120,380,520,24 move:380,120,60,520,24 key:Escape wait:1 key:Escape"
    done
    walk="${WALK:-$walk hold:Tab:2 wait:1 mark:done}"
    # MENUS_VISITS (default "zip staged"): the zip path needs more than a 4 GB browser for a long walk.
    for v in ${MENUS_VISITS:-zip staged}; do
      rm -rf "$OUT/profile"
      case "$v" in
        zip) STAY=5 visit menus-zip "ws=$WS&delivery=archive&trace=1" "$walk"; summary menus-zip ;;
        staged) STAY=5 visit menus-staged "ws=$WS&assets=$ASSETS&trace=1" "$walk"; summary menus-staged ;;
      esac
    done ;;
  visits)
    start_server; start_assets
    STAY=8 visit first "ws=$WS&assets=$ASSETS" "wait:3 key:1 wait:2 key:5 wait:3"; summary first
    STAY=5 visit second "ws=$WS&assets=$ASSETS" "wait:2"; summary second
    STAY=60 visit change "ws=$WS&assets=$ASSETS&trace=1" "wait:2" & pid=$!
    wait_playable change && sleep 3 && server_cmd "changelevel $NEXT_MAP" >> "$OUT/change.server-cmd"
    wait $pid; summary change
    docker logs csrs-a0-server > "$OUT/server.log" 2>&1 || true
    STAY=5 visit corrupt "ws=$WS&assets=$ASSETS&corrupt=valve/gfx.wad" "wait:2"; summary corrupt ;;
  removed)
    : "${STAGE_REMOVED:?set STAGE_REMOVED (make-removed-stage.py output)}"
    start_server; STAGE="$STAGE_REMOVED" start_assets
    STAY=25 FIND=metal2.wav,metal3.wav visit removed "ws=$WS&assets=$ASSETS&trace=1" "wait:3 key:1 wait:2"; summary removed ;;
  r2)
    : "${R2_ASSETS:?set R2_ASSETS to https://<assets-host>/}"
    start_server
    STAY=8 ASSETS="$R2_ASSETS" visit first "ws=$WS&assets=$R2_ASSETS" "wait:3 key:1 wait:2 key:5 wait:3"; summary first
    STAY=5 visit second "ws=$WS&assets=$R2_ASSETS" "wait:2"; summary second
    STAY=60 visit change "ws=$WS&assets=$R2_ASSETS&trace=1" "wait:2" & pid=$!
    wait_playable change && sleep 3 && server_cmd "changelevel $NEXT_MAP" >> "$OUT/change.server-cmd"
    wait $pid; summary change ;;
  fallback-zip)
    start_server
    STAY=5 visit fallback "ws=$WS&assets=$ASSETS" "wait:2"; summary fallback ;;
  *) echo "unknown scenario $SCENARIO" >&2; exit 2 ;;
esac
docker logs csrs-a0-server > "$OUT/server.log" 2>&1 || true
