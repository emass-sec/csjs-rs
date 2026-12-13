#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 task 5c: the UNMODIFIED browser client joins the Rust engine (csrs-server) running the synthetic Rust game
# on de_dust2. No C engine, no ReGameDLL, no C adapter. Every WebSocket message passes through csrs-capture's
# byte-transparent proxy, so the run can be read afterwards with the S3 decoders (both directions, strictly).
#
#   browser ── ws://csrs-s4-proxy:27016/ws ── csrs-capture proxy ── csrs-s4-server:27016 (csrs-server --game synth)
#
# The client walks (forward, right, back, by console commands, then W) once it is in the game and takes screenshots. Memory: one browser, capped,
# with the VM-side and Windows-host watchdogs of e2e/s3/capture.sh (docs/headless-browser-memory.md).
#
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... [ACTIONS=...] [CONSOLE_ALL=1] e2e/s4/browser.sh <run-name>
# Needs: scripts/cargo.sh build --release -p csrs-host -p csrs-capture -p csrs-assets; e2e/a0/prepare.sh.
# Output: private/s4/net/<run-name>/ (gitignored): capture.cap, server.log, proxy.log, client.jsonl, client.err,
#         client/*.png, mem.log, hostmem.log, run.txt.
set -e
{
: "${GAME_DATA:?}"; : "${STAGE:?}"; : "${VALVE_ZIP:?}"
RUN="${1:?run name}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"; A0="$ROOT/e2e/a0"
OUT="$ROOT/private/s4/net/$RUN"; NET=csrs-s4b; BIN="$ROOT/target/release"
BROWSER_MEM="${BROWSER_MEM:-4000m}"; WATCH_FLOOR_MB="${WATCH_FLOOR_MB:-2000}"; STAY="${STAY:-10}"
HOST_FLOOR_MB="${HOST_FLOOR_MB:-3000}"; HOST_START_MB="${HOST_START_MB:-8000}"; HOST_WATCH="${HOST_WATCH:-1}"
SERVER_ARGS="${SERVER_ARGS:-}"
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
for b in csrs-server csrs-capture csrs-assets; do [ -x "$BIN/$b" ] || { echo "build first: $b" >&2; exit 1; }; done
host_free() { tail -n 1 "$OUT/hostmem.log" 2>/dev/null | tr -d '\r' | awk 'NF == 3 {print $2}'; }
HOSTPS_CMD='$ErrorActionPreference="Stop"; for($i=0;$i -lt 900;$i++){ $o=Get-CimInstance Win32_OperatingSystem; "{0} {1} {2}" -f [DateTimeOffset]::UtcNow.ToUnixTimeSeconds(),[int]($o.FreeVirtualMemory/1024),[int]($o.FreePhysicalMemory/1024); Start-Sleep -Milliseconds 1000 }'
mkdir -p "$OUT/client"
if [ "$HOST_WATCH" = 0 ]; then
  echo "HOST_WATCH=0: host commit watchdog off" >&2
elif command -v powershell.exe >/dev/null 2>&1; then
  powershell.exe -NoProfile -Command "$HOSTPS_CMD" > "$OUT/hostmem.log" 2>/dev/null & HOSTPS=$!
  sleep 3; h=$(host_free)
  [ -n "$h" ] || { echo "host memory sampler gave no value" >&2; kill "$HOSTPS"; exit 1; }
  if [ "$h" -lt "$HOST_START_MB" ]; then
    echo "host free commit $h MB is below HOST_START_MB=$HOST_START_MB" >&2; kill "$HOSTPS"; exit 1
  fi
else
  echo "no powershell.exe: host commit watchdog off" >&2
fi
printf 'server=csrs-server --game synth %s\ngit_head=%s\nbrowser_mem=%s\nwatch_floor_mb=%s\nhost_watch=%s\nhost_free_at_start_mb=%s\n' \
  "$SERVER_ARGS" "$(git -C "$ROOT" rev-parse --short HEAD)" "$BROWSER_MEM" "$WATCH_FLOOR_MB" "$HOST_WATCH" "${h:-none}" > "$OUT/run.txt"

docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
cleanup() {
  [ -n "${WATCH:-}" ] && kill "$WATCH" 2>/dev/null
  [ -n "${HOSTPS:-}" ] && kill "$HOSTPS" 2>/dev/null
  docker stop -t 3 csrs-s4-client csrs-s4-proxy csrs-s4-server csrs-s4-assets >/dev/null 2>&1 || true
  docker network rm "$NET" >/dev/null 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' INT TERM
( while :; do
    a=$(awk '/^MemAvailable/ {print int($2 / 1024)}' /proc/meminfo); h=$(host_free)
    echo "$(date +%s) $a ${h:--}" >> "$OUT/mem.log"
    if [ "$a" -lt "$WATCH_FLOOR_MB" ] || { [ -n "$h" ] && [ "$h" -lt "$HOST_FLOOR_MB" ]; }; then
      echo "watchdog: VM MemAvailable $a MB, host free commit ${h:--} MB: stopping the browser" | tee -a "$OUT/watchdog.log" >&2
      docker stop -t 1 csrs-s4-client >/dev/null 2>&1 || true
    fi
    sync
    sleep 1
  done ) & WATCH=$!

docker run -d --rm --name csrs-s4-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$BIN/csrs-server,dst=/csrs-server,readonly" \
  rust:1-bookworm /csrs-server --root /data --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --game synth $SERVER_ARGS >/dev/null
docker run -d --rm --name csrs-s4-proxy --network "$NET" -u "$(id -u):$(id -g)" -v "$OUT:/out" \
  --mount "type=bind,src=$BIN/csrs-capture,dst=/csrs-capture,readonly" \
  rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-s4-server:27016 -o /out/capture.cap >/dev/null
docker run -d --rm --name csrs-s4-assets --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$STAGE,dst=/stage,readonly" --mount "type=bind,src=$BIN/csrs-assets,dst=/csrs-assets,readonly" \
  rust:1-bookworm /csrs-assets serve /stage --listen 0.0.0.0:8081 >/dev/null
sleep 2
# The walk goes through console commands (+forward ... -forward): in this headless browser a key hold stretches and
# only part of it reaches the game (docs/headless-browser-memory.md), while a console command holds until released.
# Opening the console stalls the client's frame, so the next command carries a long msec (250): the server splits
# it, as C does. One key hold at the end shows plain keyboard input too.
ACTIONS="${ACTIONS:-wait:4 shot:joined con:+forward wait:3 con:-forward shot:after-forward con:+moveright wait:2 con:-moveright con:+back wait:2 con:-back shot:after-walk hold:KeyW:2 shot:after-key mark:walked}"
docker run --rm --name csrs-s4-client --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
  --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g \
  -e VISIT=client -e QUERY="ws=ws://csrs-s4-proxy:27016/ws&assets=http://csrs-s4-assets:8081/&name=rustclient" \
  -e ACTIONS="$ACTIONS" -e STAY="$STAY" -e CONSOLE_ALL="${CONSOLE_ALL:-0}" -e DEADLINE=300 -e PROFILE=/out/profile \
  -v "$A0:/harness:ro" -v "$A0/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT/client:/out" \
  mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/client.jsonl" 2> "$OUT/client.err" || true
sleep 2
docker logs csrs-s4-proxy > "$OUT/proxy.log" 2>&1 || true
docker logs csrs-s4-server > "$OUT/server.log" 2>&1 || true
rm -rf "$OUT/client/profile"
grep -h '"visit-playable"\|"visit-end"\|"mark"\|"kind":"error"\|start-failed\|pageerror\|"deadline"' "$OUT/client.jsonl" | cut -c1-200 || true
cat "$OUT/watchdog.log" 2>/dev/null || true
echo "min VM MemAvailable (MB): $(sort -k2 -n "$OUT/mem.log" | head -1 | cut -d' ' -f2)"
hmin=$(awk '$3 != "-"' "$OUT/mem.log" | sort -k3 -n | head -1 | cut -d' ' -f3)
echo "min host free commit (MB): ${hmin:-n/a}"
exit
}
