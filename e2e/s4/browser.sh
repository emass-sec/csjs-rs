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
# GAME=c (S4 6c part 5): the C reference instead (the Xash engine of target/refs/engine-sse2 hosting the same game
# library, as e2e/s4/library-probe.sh SERVER=c starts it), for sessions to compare with GAME=library.
# Session guards (S4 6c part 5, e2e/lib/session-watch.sh and e2e/lib/guard.sh): an independent watchdog outside the
# browser container writes metrics.log every 5 s (the container's cgroup memory, limit, events and pressure, the
# resident memory of each kind of process in it, the server's CPU and memory) and stops the session, keeping its
# evidence in watchdog-evidence.txt, at DEADLINE + DEADLINE_GRACE seconds (60), on a memory stall, or, with page
# metrics, when client.jsonl stops growing for PROGRESS_S seconds (60). The VM and host memory floors and the 8000 MB
# host start check stay (guard.sh), and a stale host sample now stops the browser instead of being trusted.
# METRICS=1: the page's own metrics in client.jsonl every 5 s (e2e/a0/drive.mjs; PAGE_METRICS=0 turns them off).
# QUERY_EXTRA: more page parameters (e2e/a0/page.html), such as audio=1 for the audio-output levels.
# BROWSER_MEM: the browser container's memory limit (4000m; 8000m approved for controlled tests).
# Ablation knobs (S4 6c part 5): CONSOLE_MUTE=1 (the page's console methods do nothing once it is playable, so no
# console traffic reaches the DevTools protocol; drive.mjs counts the calls either way), PROXY=0 (the browser connects
# to the server directly, without the capture proxy: no capture and no verifiers), PW_DEBUG=pw:protocol (Playwright's
# protocol log in client.err, for a census of the DevTools messages), VIEWPORT=WxH (800x600), CHROME_ARGS (extra
# Chromium flags), IGNORE_DEFAULT_ARGS (Playwright default flags to leave out).
#
# S4 task 9 (GAME=library): GAME_DIR, a profile folder searched before the game data (`--game-dir`: game_init.cfg with
# bot_enable 1, the bot data and meshes, configs/README.md); the game's file system (csrs-fs-stdio, built beside the
# i686 server) is mounted; SERVER_CONSOLE, console lines separated by `;` appended to the server's console file once it
# has started (`--console`: `bot_add_t;bot_add_ct`); RECORD=1 keeps the session's recording (`--record`, session.rec,
# for e2e/s4/replay.sh); ASSET_OBJECTS, a second staged tree whose objects the asset server serves when STAGE lacks
# them (a profile stage beside the reference stage: `csrs-assets serve --objects`).
#
# S4-R R8 (D39): TRACE=1 traces the server's players (GAME=c: the game library behind csrs-spy with its call log,
# spy/calllog.jsonl, scripts/build-spy.sh first; GAME=library: csrs-gamedll's animtrace, anim-trace.jsonl), for
# e2e/s4r/r8-timing.py. T_PROBE=1 starts one csrs-probe (target/release/csrs-probe; T_PROBE_ARGS, e.g. --nodelay)
# that joins the terrorists before the browser loads, so the game commences when the browser picks its class.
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
BROWSER_MEM="${BROWSER_MEM:-4000m}"; STAY="${STAY:-10}"; DEADLINE="${DEADLINE:-300}"; DEADLINE_GRACE="${DEADLINE_GRACE:-60}"
SERVER_ARGS="${SERVER_ARGS:-}"; GAME="${GAME:-synth}"; PROXY="${PROXY:-1}"; PAGE_METRICS="${PAGE_METRICS:-${METRICS:-0}}"
. "$ROOT/e2e/lib/guard.sh"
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
  c)
    GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
    ENGINE="$(realpath "${ENGINE:-$ROOT/target/refs/engine-sse2/xash}")"
    SERVER_DESC="C engine $(sha256sum "$ENGINE" | cut -c1-16), game library sha256 $(sha256sum "$GAMELIB" | cut -c1-64) $SERVER_ARGS" ;;
  *) echo "GAME is synth, library or c, not $GAME" >&2; exit 1 ;;
esac
mkdir -p "$OUT/client"
# The host is sampled while the server starts and the browser runs (the client is stopped by DEADLINE + grace).
guard_host_start $((DEADLINE + DEADLINE_GRACE + 180))
printf 'server=%s\ngit_head=%s\nbrowser_mem=%s\nwatch_floor_mb=%s\nhost_watch=%s\nhost_floor_mb=%s\nhost_free_at_start_mb=%s\ndeadline=%s+%s\nproxy=%s\npage_metrics=%s\nprediction=%s\nconsole_mute=%s\npw_debug=%s\nframe_dump=%s\nviewport=%s\nchrome_args=%s\nignore_default_args=%s\n' \
  "$SERVER_DESC" "$(git -C "$ROOT" rev-parse --short HEAD)" "$BROWSER_MEM" "$WATCH_FLOOR_MB" "$HOST_WATCH" "$HOST_FLOOR_MB" "${h:-none}" \
  "$DEADLINE" "$DEADLINE_GRACE" "$PROXY" "$PAGE_METRICS" "${PREDICTION:-0}" "${CONSOLE_MUTE:-0}" "${PW_DEBUG:-}" "${FRAME_DUMP:-0}" "${VIEWPORT:-800x600}" "${CHROME_ARGS:-}" "${IGNORE_DEFAULT_ARGS:-}" > "$OUT/run.txt"

docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
CONTAINERS="csrs-s4-client csrs-s4-proxy csrs-s4-server csrs-s4-assets csrs-s4-tprobe"
# Runs with set +e: one failing step must not skip the rest (it did in s6c-p5-rust1). Every docker call is bounded.
cleanup() {
  set +e
  guard_stop_samplers
  [ -n "${SW:-}" ] && kill "$SW" 2>/dev/null
  [ -n "${CPID:-}" ] && kill "$CPID" 2>/dev/null
  stop_containers $CONTAINERS
  timeout 20 docker rm -f csrs-s4-server >/dev/null 2>&1
  left=$(timeout 10 docker ps -a --format '{{.Names}}' | grep -x -F "$(echo $CONTAINERS | tr ' ' '\n')")
  [ -z "$left" ] || guard_log "cleanup: containers still present: $left"
  timeout 20 docker network rm "$NET" >/dev/null 2>&1
  return 0
}
trap cleanup EXIT
trap 'exit 130' INT TERM
guard_watch_start csrs-s4-client

DUMP_MOUNT=""; DUMP_ARG=""
[ "$GAME" = library ] && [ "${FRAME_DUMP:-0}" = 1 ] && { DUMP_MOUNT="-v $OUT:/out"; DUMP_ARG="--frame-dump /out/frames.bin"; }
# S4 task 9: the profile folder, the game's file system, the console file and the recording (library only).
LIB_EXTRA=""; LIB_ARGS=""
if [ "$GAME" = library ]; then
  case "$OUT${GAME_DIR:-}" in *[[:space:]]*) echo "paths with spaces are not supported here" >&2; exit 1;; esac
  DUMP_MOUNT="-v $OUT:/out"
  FS="$ROOT/target/i686-unknown-linux-gnu/release/libcsrs_fs_stdio.so"
  [ -f "$FS" ] && { LIB_EXTRA="--mount type=bind,src=$FS,dst=/lib/libcsrs_fs_stdio.so,readonly"; LIB_ARGS="--fs-stdio /lib/libcsrs_fs_stdio.so"; }
  [ -n "${GAME_DIR:-}" ] && { LIB_EXTRA="$LIB_EXTRA --mount type=bind,src=$(realpath "$GAME_DIR"),dst=/game,readonly"; LIB_ARGS="$LIB_ARGS --game-dir /game"; }
  : > "$OUT/console.in"; LIB_ARGS="$LIB_ARGS --console /out/console.in"
  [ "${RECORD:-0}" = 1 ] && LIB_ARGS="$LIB_ARGS --record /out/session.rec"
  [ "${TRACE:-0}" = 1 ] && LIB_EXTRA="$LIB_EXTRA -e CSRS_ANIM_TRACE=/out/anim-trace.jsonl"
  printf 'game_dir=%s
server_console=%s
record=%s
asset_objects=%s
' "${GAME_DIR:-}" "${SERVER_CONSOLE:-}" "${RECORD:-0}" "${ASSET_OBJECTS:-}" >> "$OUT/run.txt"
fi
if [ "$GAME" = c ]; then
  # SERVER_ARGS are the C engine's own (+cvar value ...).
  DLL=/csjs/cs_server.so; SPY_ARGS=""
  if [ "${TRACE:-0}" = 1 ]; then
    mkdir -p "$OUT/spy"; DLL=/spy/libcsrs_spy.so
    SPY_ARGS="--mount type=bind,src=$ROOT/target/i686-unknown-linux-gnu/release,dst=/spy,readonly -v $OUT:/out -e CSRS_SPY_OUT=/out/spy -e CSRS_SPY_CALLLOG=1"
  fi
  # shellcheck disable=SC2086 # SPY_ARGS is a list of arguments
  docker run -d --name csrs-s4-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" $SPY_ARGS \
    --mount "type=bind,src=$ENGINE,dst=/csjs/xash,readonly" --mount "type=bind,src=$GAMELIB,dst=/csjs/cs_server.so,readonly" \
    --entrypoint /csjs/xash csjs-public-server \
    -game cstrike -rodir /data -dll "$DLL" -console +maxplayers 4 +sys_ticrate 100 +mp_freezetime 0 \
    $SERVER_ARGS +map de_dust2 > /dev/null
  sleep 6
elif [ "$GAME" = library ]; then
  docker run -d --name csrs-s4-server $DUMP_MOUNT --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$LIB_SERVER,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" $LIB_EXTRA --entrypoint /csrs-server csrs-rust-i686 \
    --root /data --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --max-edicts 2048 --game library \
    --library /lib/cs_server.so --cvar mp_freezetime=0 ${DUMP_ARG:-} $LIB_ARGS $SERVER_ARGS >/dev/null
  if [ -n "${SERVER_CONSOLE:-}" ]; then
    sleep 3
    echo "$SERVER_CONSOLE" | tr ';' '\n' >> "$OUT/console.in"
  fi
else
  docker run -d --name csrs-s4-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$BIN/csrs-server,dst=/csrs-server,readonly" \
    rust:1-bookworm /csrs-server --root /data --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --game synth $SERVER_ARGS >/dev/null
fi
WS_HOST=csrs-s4-proxy; [ "$PROXY" = 0 ] && WS_HOST=csrs-s4-server
[ "$PROXY" = 0 ] || docker run -d --rm --name csrs-s4-proxy --network "$NET" -u "$(id -u):$(id -g)" -v "$OUT:/out" \
  --mount "type=bind,src=$BIN/csrs-capture,dst=/csrs-capture,readonly" \
  rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-s4-server:27016 -o /out/capture.cap >/dev/null
OBJ_MOUNT=""; OBJ_ARG=""
[ -n "${ASSET_OBJECTS:-}" ] && { OBJ_MOUNT="--mount type=bind,src=$(realpath "$ASSET_OBJECTS"),dst=/objects,readonly"; OBJ_ARG="--objects /objects"; }
docker run -d --rm --name csrs-s4-assets --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$STAGE,dst=/stage,readonly" $OBJ_MOUNT --mount "type=bind,src=$BIN/csrs-assets,dst=/csrs-assets,readonly" \
  -v "$OUT:/out" rust:1-bookworm /csrs-assets serve /stage --listen 0.0.0.0:8081 $OBJ_ARG --log /out/assets.log >/dev/null
if [ "${T_PROBE:-0}" = 1 ]; then
  # shellcheck disable=SC2086 # T_PROBE_ARGS is a list of arguments
  docker run -d --rm --name csrs-s4-tprobe --network "$NET" --memory 512m -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$BIN/csrs-probe,dst=/csrs-probe,readonly" \
    -v "$OUT:/out" rust:1-bookworm /csrs-probe --connect "$WS_HOST:27016" --delta /data/cstrike/delta.lst --root /data \
    --name t --seconds "$((DEADLINE + 30))" --out /out/probe-t.jsonl --cmd "jointeam 1" --cmd "joinclass 1" ${T_PROBE_ARGS:-} >/dev/null
fi
sleep 2
# The walk goes through console commands (+forward ... -forward): in this headless browser a key hold stretches and
# only part of it reaches the game (docs/headless-browser-memory.md), while a console command holds until released.
# Opening the console stalls the client's frame, so the next command carries a long msec (250): the server splits
# it, as C does. One key hold at the end shows plain keyboard input too.
# With the game library the player first picks a team and a class, as a player does: the number keys on the team menu
# (2, the counter-terrorists) and then on the class menu (1). Console commands cannot do it: the console does not open
# while the team menu is up (seen in run s6c-lib-browser1, where `con:jointeam_2` reported the console not visible).
JOIN=""; [ "$GAME" != synth ] && JOIN="shot:team-menu key:Digit2 wait:2 shot:class-menu key:Digit1 wait:3 shot:spawned "
ACTIONS="${ACTIONS:-wait:4 shot:joined ${JOIN}con:+forward wait:3 con:-forward shot:after-forward con:+moveright wait:2 con:-moveright con:+back wait:2 con:-back shot:after-walk hold:KeyW:2 shot:after-key mark:walked}"
# The client runs in the background; e2e/lib/session-watch.sh, outside its container, enforces the deadline and stops a
# stalled session. drive.mjs keeps its own DEADLINE too, but a timer inside a container that has run out of memory
# may never fire.
docker run --rm --name csrs-s4-client --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
  --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g \
  -e VISIT=client -e QUERY="ws=ws://$WS_HOST:27016/ws&assets=http://csrs-s4-assets:8081/&name=rustclient${QUERY_EXTRA:+&$QUERY_EXTRA}" \
  -e ACTIONS="$ACTIONS" -e STAY="$STAY" -e CONSOLE_ALL="${CONSOLE_ALL:-0}" -e PREDICTION="${PREDICTION:-0}" -e METRICS="$PAGE_METRICS" \
  -e CONSOLE_MUTE="${CONSOLE_MUTE:-0}" -e DEBUG="${PW_DEBUG:-}" -e VIEWPORT="${VIEWPORT:-}" -e CHROME_ARGS="${CHROME_ARGS:-}" -e IGNORE_DEFAULT_ARGS="${IGNORE_DEFAULT_ARGS:-}" -e DEADLINE="$DEADLINE" -e PROFILE=/out/profile \
  -v "$A0:/harness:ro" -v "$A0/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT/client:/out" \
  mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/client.jsonl" 2> "$OUT/client.err" & CPID=$!
PROGRESS=0; [ "$PAGE_METRICS" = 1 ] && PROGRESS="${PROGRESS_S:-60}"
PROGRESS_S="$PROGRESS" PROGRESS_FILE="$OUT/client.jsonl" sh "$ROOT/e2e/lib/session-watch.sh" csrs-s4-client "$OUT" \
  $((DEADLINE + DEADLINE_GRACE)) "$CPID" csrs-s4-server & SW=$!
wait "$CPID" || echo "client: exit $?" >> "$OUT/run.txt"
CPID=""
# The watchdog ends when the container is gone; give it time to finish a stop it started.
i=0; while kill -0 "$SW" 2>/dev/null && [ "$i" -lt 45 ]; do sleep 1; i=$((i + 1)); done
kill "$SW" 2>/dev/null || true; SW=""
guard_stop_samplers
sleep 2
[ "$PROXY" = 0 ] || timeout 30 docker logs csrs-s4-proxy > "$OUT/proxy.log" 2>&1 || true
timeout 60 docker logs csrs-s4-server > "$OUT/server.log" 2>&1 || true
# The server container is kept (no --rm) so that a server which exited still has its log and exit code.
echo "server: $(timeout 10 docker inspect -f '{{.State.Status}} exit {{.State.ExitCode}}' csrs-s4-server 2>/dev/null)" | tee -a "$OUT/run.txt"
rm -rf "$OUT/client/profile"
if [ "$GAME" = library ] && [ "${RECORD:-0}" = 1 ] && [ -f "$OUT/session.rec" ]; then
  # The recording replayed offline by the same binary with the same arguments: every step must send the same bytes.
  timeout 600 docker run --rm --network none -u "$(id -u):$(id -g)" -v "$OUT:/out" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$LIB_SERVER,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" $LIB_EXTRA --entrypoint /csrs-server csrs-rust-i686 \
    --root /data --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --max-edicts 2048 --game library \
    --library /lib/cs_server.so --cvar mp_freezetime=0 ${DUMP_ARG:-} $LIB_ARGS $SERVER_ARGS --replay /out/session.rec \
    > "$OUT/replay.json" 2> "$OUT/replay.log" && R=0 || R=$?
  echo "replay: exit $R $(cat "$OUT/replay.json")" | tee -a "$OUT/run.txt"
fi
if [ "$GAME" != synth ] && [ "$PROXY" != 0 ]; then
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
