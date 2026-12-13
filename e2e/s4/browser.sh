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
# GAME=library (S4 task 6c, M2): the server is instead ReGameDLL hosted by the Rust engine (`csrs-server --game library`, the
# i686 build in the csrs-rust-i686 image), with the settings of e2e/s4/library-probe.sh (2048 edicts, mp_freezetime 0). The
# browser picks a team and a class by console commands before it walks, and S3's three verifiers (netchan, messages
# strictly, sign-on) then read the capture.
#
# PREDICTION=1 records the client's own prediction corrections (cl_showerror 1; e2e/a0/drive.mjs) in client.jsonl.
#
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... [GAME=synth|library] [GAMELIB=...] [ACTIONS=...] [CONSOLE_ALL=1]
#        e2e/s4/browser.sh <run-name>
# Needs: scripts/cargo.sh build --release -p csrs-host -p csrs-capture -p csrs-assets; e2e/a0/prepare.sh. GAME=library also
#        needs the i686 server (the build line printed when it is missing) and the game library (GAMELIB, by default
#        target/refs/regamedll-sse2/cs_server.so; scripts/build-ref.sh).
# Output: private/s4/net/<run-name>/ (gitignored): capture.cap, server.log, proxy.log, client.jsonl, client.err,
#         client/*.png, mem.log, hostmem.log, run.txt; with GAME=library also verify-{netchan,msg,signon}.txt and
#         inventory.jsonl (every entity update and client command whose re-encode differs). With GAME=library
#         FRAME_DUMP=1 the server also writes frames.bin, its stored entity states before quantization, and the
#         inventory classifies each difference by them (csrs-server --frame-dump, verify_capture --server-frames).
set -e
{
: "${GAME_DATA:?}"; : "${STAGE:?}"; : "${VALVE_ZIP:?}"
RUN="${1:?run name}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"; A0="$ROOT/e2e/a0"
OUT="$ROOT/private/s4/net/$RUN"; NET=csrs-s4b; BIN="$ROOT/target/release"
BROWSER_MEM="${BROWSER_MEM:-4000m}"; WATCH_FLOOR_MB="${WATCH_FLOOR_MB:-2000}"; STAY="${STAY:-10}"
HOST_FLOOR_MB="${HOST_FLOOR_MB:-3000}"; HOST_START_MB="${HOST_START_MB:-8000}"; HOST_WATCH="${HOST_WATCH:-1}"
SERVER_ARGS="${SERVER_ARGS:-}"; GAME="${GAME:-synth}"
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
for b in csrs-server csrs-capture csrs-assets; do [ -x "$BIN/$b" ] || { echo "build first: $b" >&2; exit 1; }; done
case "$GAME" in
  synth) SERVER_DESC="csrs-server --game synth $SERVER_ARGS" ;;
  library)
    LIB_SERVER="$ROOT/target/i686-unknown-linux-gnu/release/csrs-server"
    GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
    [ -x "$LIB_SERVER" ] || { echo "build first (i686): docker run --rm --network none -u \$(id -u):\$(id -g) -e HOME=/tmp" \
      "-e CARGO_HOME=/src/target/.cargo-home -v \$PWD:/src -w /src csrs-rust-i686 cargo build --release -p csrs-host" \
      "--bin csrs-server --target i686-unknown-linux-gnu" >&2; exit 1; }
    [ -f "$GAMELIB" ] || { echo "no game library at $GAMELIB (GAMELIB; scripts/build-ref.sh)" >&2; exit 1; }
    SERVER_DESC="csrs-server --game library (i686), game library sha256 $(sha256sum "$GAMELIB" | cut -c1-64) $SERVER_ARGS" ;;
  *) echo "GAME is synth or library, not $GAME" >&2; exit 1 ;;
esac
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
printf 'server=%s\ngit_head=%s\nbrowser_mem=%s\nwatch_floor_mb=%s\nhost_watch=%s\nhost_free_at_start_mb=%s\n' \
  "$SERVER_DESC" "$(git -C "$ROOT" rev-parse --short HEAD)" "$BROWSER_MEM" "$WATCH_FLOOR_MB" "$HOST_WATCH" "${h:-none}" > "$OUT/run.txt"

docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
cleanup() {
  [ -n "${WATCH:-}" ] && kill "$WATCH" 2>/dev/null
  [ -n "${HOSTPS:-}" ] && kill "$HOSTPS" 2>/dev/null
  docker stop -t 3 csrs-s4-client csrs-s4-proxy csrs-s4-server csrs-s4-assets >/dev/null 2>&1 || true
  docker rm -f csrs-s4-server >/dev/null 2>&1 || true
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

DUMP_MOUNT=""; DUMP_ARG=""
[ "$GAME" = library ] && [ "${FRAME_DUMP:-0}" = 1 ] && { DUMP_MOUNT="-v $OUT:/out"; DUMP_ARG="--frame-dump /out/frames.bin"; }
if [ "$GAME" = library ]; then
  docker run -d --name csrs-s4-server $DUMP_MOUNT --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$LIB_SERVER,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" --entrypoint /csrs-server csrs-rust-i686 \
    --root /data --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --max-edicts 2048 --game library \
    --library /lib/cs_server.so --cvar mp_freezetime=0 ${DUMP_ARG:-} $SERVER_ARGS >/dev/null
else
  docker run -d --name csrs-s4-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$BIN/csrs-server,dst=/csrs-server,readonly" \
    rust:1-bookworm /csrs-server --root /data --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --game synth $SERVER_ARGS >/dev/null
fi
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
# With the game library the player first picks a team and a class, as a player does: the number keys on the team menu
# (2, the counter-terrorists) and then on the class menu (1). Console commands cannot do it: the console does not open
# while the team menu is up (seen in run s6c-lib-browser1, where `con:jointeam_2` reported the console not visible).
JOIN=""; [ "$GAME" = library ] && JOIN="shot:team-menu key:Digit2 wait:2 shot:class-menu key:Digit1 wait:3 shot:spawned "
ACTIONS="${ACTIONS:-wait:4 shot:joined ${JOIN}con:+forward wait:3 con:-forward shot:after-forward con:+moveright wait:2 con:-moveright con:+back wait:2 con:-back shot:after-walk hold:KeyW:2 shot:after-key mark:walked}"
docker run --rm --name csrs-s4-client --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
  --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g \
  -e VISIT=client -e QUERY="ws=ws://csrs-s4-proxy:27016/ws&assets=http://csrs-s4-assets:8081/&name=rustclient" \
  -e ACTIONS="$ACTIONS" -e STAY="$STAY" -e CONSOLE_ALL="${CONSOLE_ALL:-0}" -e PREDICTION="${PREDICTION:-0}" -e DEADLINE=300 -e PROFILE=/out/profile \
  -v "$A0:/harness:ro" -v "$A0/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT/client:/out" \
  mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/client.jsonl" 2> "$OUT/client.err" || true
sleep 2
docker logs csrs-s4-proxy > "$OUT/proxy.log" 2>&1 || true
docker logs csrs-s4-server > "$OUT/server.log" 2>&1 || true
# The server container is kept (no --rm) so that a server which exited still has its log and exit code.
echo "server: $(docker inspect -f '{{.State.Status}} exit {{.State.ExitCode}}' csrs-s4-server 2>/dev/null)" | tee -a "$OUT/run.txt"
rm -rf "$OUT/client/profile"
if [ "$GAME" = library ]; then
  # S3's verifiers, as e2e/s4/library-probe.sh runs them (scripts/cargo.sh's container: the repository at /src).
  for v in netchan msg signon; do
    case $v in
      netchan) args="" ;;
      msg) args="--delta-lst /data/cstrike/delta.lst --inventory /src/private/s4/net/$RUN/inventory.jsonl"
           [ -f "$OUT/frames.bin" ] && args="$args --server-frames /src/private/s4/net/$RUN/frames.bin" ;;
      signon) args="--delta-lst /data/cstrike/delta.lst --maps /data/cstrike/maps" ;;
    esac
    MOUNT="src=$GAME_DATA,dst=/data,readonly" "$ROOT/scripts/cargo.sh" run -q --release -p "csrs-$v" --example verify_capture -- \
      "/src/private/s4/net/$RUN/capture.cap" $args > "$OUT/verify-$v.txt" 2>&1 || echo "verify $v: exit $?" >> "$OUT/verify-$v.txt"
    echo "== verify $v"; tail -n 6 "$OUT/verify-$v.txt" | cut -c1-240
  done
  sed -n '/^inventory/,/^records/p' "$OUT/verify-msg.txt" | cut -c1-240
fi
grep -h '"visit-playable"\|"visit-end"\|"mark"\|"kind":"error"\|start-failed\|pageerror\|"deadline"' "$OUT/client.jsonl" | cut -c1-200 || true
cat "$OUT/watchdog.log" 2>/dev/null || true
echo "min VM MemAvailable (MB): $(sort -k2 -n "$OUT/mem.log" | head -1 | cut -d' ' -f2)"
hmin=$(awk '$3 != "-"' "$OUT/mem.log" | sort -k3 -n | head -1 | cut -d' ' -f3)
echo "min host free commit (MB): ${hmin:-n/a}"
exit
}
