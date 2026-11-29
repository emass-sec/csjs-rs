#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# One probe run per hold time. A fresh, unmodified csjs-public-server and a
# headless Chromium share an --internal Docker network (no internet, no
# published ports). Both containers use --rm; game data is mounted read-only.
# Optional: SERVER_ARGS (extra +cvars), SERVER_CFG (a server.cfg mounted read-only
# over the image's), TAG (suffix for output names).
# Output: out/hold-<N>.browser.jsonl and out/hold-<N>.server.log (gitignored).
set -e
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
: "${VALVE_ZIP:?set VALVE_ZIP to your valve.zip}"
HERE="$(cd "$(dirname "$0")" && pwd)"
NET=csrs-a0-probe
mkdir -p "$HERE/out"
docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
for HOLD in ${HOLDS:-0 30 60 120}; do
  CFG=""; [ -n "${SERVER_CFG:-}" ] && CFG="--mount type=bind,src=$SERVER_CFG,dst=/csjs/cstrike/server.cfg,readonly"
  # shellcheck disable=SC2086
  docker run -d --rm --name csrs-a0-server --network "$NET" $CFG \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" csjs-public-server \
    +hostname probe +maxplayers 4 ${SERVER_ARGS:-} +map de_dust2 >/dev/null
  sleep 8
  docker run --rm --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp --ipc=host \
    -e HOLD="$HOLD" -e WS_URL="ws://csrs-a0-server:27016/ws" \
    -v "$HERE:/probe:ro" -v "$HERE/work:/work:ro" -v "$VALVE_ZIP:/assets/valve.zip:ro" \
    mcr.microsoft.com/playwright:v1.65.1-noble node /probe/probe.mjs > "$HERE/out/hold-$HOLD${TAG:-}.browser.jsonl" || true
  docker logs -t csrs-a0-server > "$HERE/out/hold-$HOLD${TAG:-}.server.log" 2>&1 || true
  docker stop -t 2 csrs-a0-server >/dev/null 2>&1 || true
  grep '"probe-end"' "$HERE/out/hold-$HOLD${TAG:-}.browser.jsonl" || echo "hold $HOLD: no probe-end"
done
docker network rm "$NET" >/dev/null
