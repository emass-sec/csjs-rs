#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Play locally in your own browser with one of three asset paths:
#   zip    the stock path: the whole valve.zip (NEXT_PUBLIC_CSJS_ASSET_DELIVERY=archive)
#   local  on-demand files from `csrs-assets serve` on this machine (http://127.0.0.1:8081/)
#   r2     on-demand files from R2 behind the assets host (URL from private/play.env)
# Usage: scripts/play-local.sh <zip|local|r2> [map]     then open http://localhost:8080/play
# Starts: the unmodified game server (csjs-public-server, WebSocket on 127.0.0.1:27016),
# for `local` the asset server, and the fork clone's website (Next dev) on 127.0.0.1:8080.
# Port 8080 matters for r2: the bucket's CORS rules allow http://localhost:8080. Open the page
# as localhost (not 127.0.0.1), or the origin will not match.
# Ctrl-C stops everything this script started.
# SERVER=rust (S4 M3) starts the Rust server instead: csrs-server --game library (i686), the unmodified ReGameDLL
# hosted by the Rust engine, fail-stop on any engine function the adapter does not implement. Follow it live in a
# second terminal with scripts/play-monitor.sh. Its container is kept after it stops (for the monitor and
# `docker logs`), and removed at the next start or when this script ends. It runs under an init process, so a
# fail-stop exits 134 (SIGABRT); without one the server is PID 1, whose self-raised SIGABRT the kernel ignores, and
# glibc's abort() then faults (exit 139).
# Env (optional): GAME_DATA, VALVE_ZIP, STAGE, CLONE, CSRS_R2_ASSET_URL; SERVER (c or rust), GAMELIB (rust: the game
# library, default target/refs/regamedll-sse2/cs_server.so), PLAY_CVARS (rust: extra `--cvar name=value` arguments,
# e.g. "--cvar mp_freezetime=0 --cvar mp_startmoney=16000"; they come after the script's own mp_logdetail=3, which
# only makes the game log each hit for the monitor, and a later value wins). Mark an anomaly with
# scripts/play-mark.sh "note".
# Diagnostics that outlive a crash (S4 M3, second playtest): each run writes private/play-logs/<stamp>-<server>-<mode>/:
#   run.txt     mode, server, map, start time and the staged manifest the loader is pointed at
#   server.log  the server container's log, streamed from its first line as it is written (a crash keeps every line)
#   exit.txt    at the end: the container's status, exit code, OOM flag and times, read before the container is removed
#   assets.log  (local) the asset server's request log for this run
#   With SERVER=rust (S4 PT phase 2), also: session.rec (the recording, which `csrs-server --replay` replays to the same
#   output), metrics.jsonl (one line a second: frame cost and gaps, traffic, entities, clients, marks), console.txt
#   (commands to the running server: scripts/play-console.sh "trace on", "trace filter TraceLine", "mark <note>",
#   "status"), and at the end report.txt (scripts/play-report.py: the marks with the log around them, anomalies,
#   performance). private/play-logs/latest points at the run.
# For the browser's console, start it with scripts/play-browser.sh (its log goes to private/play-logs/ as well).
# Bots (S4 task 9): PLAY_GAME_DIR (rust) names a profile folder for `--game-dir` (private/s9/game-zbot: game_init.cfg
# with bot_enable 1, the bot data and the pinned meshes; configs/README.md), and ASSET_OBJECTS (local) a second staged
# tree whose objects the asset server serves when STAGE lacks them: STAGE=csrs-a0-stage-zbot (the profile manifest,
# with the chatter) and ASSET_OBJECTS=csrs-a0-stage. Add bots during the session with scripts/play-console.sh
# "bot_join_after_player 0", then "bot_add_t" or "bot_add_ct". scripts/play-pt2.sh sets all of this for a bot session.
# PLAY_MAXPLAYERS: the server's player slots (default 4); bots and people share them.
# SERVER=c with PLAY_GAME_DIR and PLAY_CVARS (PT phase 2 comparison): the original image as it is (its own engine and
# game library), with each entry of the profile folder mounted over /csjs/cstrike/<entry> (as e2e/s4/zbot-ref.sh
# does) and each `--cvar name=value` given as `+name value`, so the same bot session runs on C.
# PLAY_MOVELOG=1 (rust): the server also writes movelog.jsonl live (csrs-server --movelog: each client move packet as
# run; scripts/movelog-report.py). A replay makes the same file from session.rec (MOVELOG=1 scripts/play-replay.sh).
# CAPTURE=1 (either server): the browser connects through csrs-capture's proxy, which keeps both directions with
# their times in the session folder's capture.cap (verify_capture --movelog reads it; scripts/movelog-report.py
# compares C and Rust on it). The server then listens only on a private Docker network behind the proxy.
# The host memory safeguard (e2e/lib/guard.sh, docs/headless-browser-memory.md): the session does not start when the
# Windows host has less than HOST_START_MB (8000) MB of free commit, and the server is stopped when it falls under
# HOST_FLOOR_MB (3000) or the VM's under WATCH_FLOOR_MB (2000). The host sampler runs for PLAY_MAX_S seconds (default
# 14400, four hours); after that the watchdog fails closed and stops the server.
set -euo pipefail
MODE="${1:?usage: scripts/play-local.sh <zip|local|r2> [map]}"; MAP="${2:-de_dust2}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GAME_DATA="${GAME_DATA:-$HOME/code/csjs/website/public/game-data}"
VALVE_ZIP="${VALVE_ZIP:-$HOME/code/csjs/website/public/valve.zip}"
STAGE="${STAGE:-$ROOT/csrs-a0-stage}"
CLONE="${CLONE:-$ROOT/private/csjs-fork}"
[ -f "$ROOT/private/play.env" ] && . "$ROOT/private/play.env"

case "$MODE" in
  zip)   DELIVERY=archive;  ASSETS="/assets/" ;;
  local) DELIVERY=manifest; ASSETS="http://127.0.0.1:8081/" ;;
  r2)    DELIVERY=manifest; ASSETS="${CSRS_R2_ASSET_URL:?set CSRS_R2_ASSET_URL in private/play.env (https://<assets-host>/)}" ;;
  *) echo "unknown mode $MODE (zip, local or r2)" >&2; exit 2 ;;
esac
[ -f "$GAME_DATA/cstrike/maps/$MAP.bsp" ] || { echo "no $MAP.bsp in $GAME_DATA" >&2; exit 1; }
SERVER="${SERVER:-c}"
case "$SERVER" in
  c) ;;
  rust)
    LIB_SERVER="$ROOT/target/i686-unknown-linux-gnu/release/csrs-server"
    GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
    FS_STDIO="$ROOT/target/i686-unknown-linux-gnu/release/libcsrs_fs_stdio.so"
    [ -x "$LIB_SERVER" ] || { echo "build the i686 server first (see e2e/s4/browser.sh)" >&2; exit 1; }
    [ -f "$FS_STDIO" ] || { echo "build the game's file system first: cargo build --release --target i686-unknown-linux-gnu -p csrs-fs-stdio" >&2; exit 1; }
    [ -f "$GAMELIB" ] || { echo "no game library at $GAMELIB" >&2; exit 1; } ;;
  *) echo "unknown SERVER $SERVER (c or rust)" >&2; exit 2 ;;
esac

# valve.zip: needed for zip, and kept as the fallback (D6) in the other modes. The clone's
# website/public/valve.zip is gitignored; a symlink avoids a second 422 MB copy.
[ -e "$CLONE/website/public/valve.zip" ] || ln -s "$VALVE_ZIP" "$CLONE/website/public/valve.zip"
# Website dependencies and the client package (website imports @csjs/client from game/client/dist).
[ -d "$CLONE/website/node_modules" ] || (cd "$CLONE" && pnpm install --frozen-lockfile)
[ -f "$CLONE/game/client/dist/index.js" ] || (cd "$CLONE/game/client" && pnpm build)

RUN_DIR="$ROOT/private/play-logs/$(date +%Y%m%d-%H%M%S)-$SERVER-$MODE"
mkdir -p "$RUN_DIR"
{
  echo "mode $MODE, server $SERVER, map $MAP, started $(date -Iseconds)"
  if [ "$MODE" = local ]; then echo "staged manifest: $(tr -d '\n ' < "$STAGE/m/latest.json" 2>/dev/null || true)"; fi
  if [ "$SERVER" = rust ]; then echo "server binary built $(stat -c '%y' "$LIB_SERVER")"; fi
  if [ -n "${PLAY_GAME_DIR:-}" ]; then echo "profile folder $(basename "$PLAY_GAME_DIR")"; fi
  if [ -n "${PLAY_CVARS:-}" ]; then echo "settings: ${PLAY_CVARS}; player slots ${PLAY_MAXPLAYERS:-4}"; fi
  if [ -n "${ASSET_OBJECTS:-}" ]; then echo "shared objects from $(basename "$ASSET_OBJECTS")"; fi
} > "$RUN_DIR/run.txt"
ln -sfn "$RUN_DIR" "$ROOT/private/play-logs/latest"
: > "$RUN_DIR/console.txt"
echo "diagnostics: ${RUN_DIR#"$ROOT"/}"
# The memory safeguard, before anything starts (it exits here below HOST_START_MB).
OUT="$RUN_DIR"
# shellcheck source=../e2e/lib/guard.sh
. "$ROOT/e2e/lib/guard.sh"
guard_host_start "${PLAY_MAX_S:-14400}"
echo "host free commit at start: ${h:-not measured} MB (start needs $HOST_START_MB; the server stops under $HOST_FLOOR_MB)"

PIDS=()
LOGGER=""
cleanup() {
  trap - EXIT INT TERM
  guard_stop_samplers
  docker stop -t 2 csrs-play-server >/dev/null 2>&1 || true
  if [ -n "${CAPTURE_ON:-}" ]; then
    docker stop -t 2 csrs-play-proxy >/dev/null 2>&1 || true
    docker logs csrs-play-proxy > "$RUN_DIR/proxy.log" 2>&1 || true
    docker rm -f csrs-play-proxy >/dev/null 2>&1 || true
  fi
  # The log stream ends with the container; then the exit state, before the container goes.
  [ -n "$LOGGER" ] && { wait "$LOGGER" 2>/dev/null || true; }
  docker inspect -f 'status {{.State.Status}} exit {{.State.ExitCode}} oom-killed {{.State.OOMKilled}} error "{{.State.Error}}" started {{.State.StartedAt}} finished {{.State.FinishedAt}}' \
    csrs-play-server > "$RUN_DIR/exit.txt" 2>&1 || true
  docker rm -f csrs-play-server >/dev/null 2>&1 || true
  [ -n "${CAPTURE_ON:-}" ] && { docker network rm csrs-play-net >/dev/null 2>&1 || true; }
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
  echo "diagnostics kept in ${RUN_DIR#"$ROOT"/}: $(cat "$RUN_DIR/exit.txt" 2>/dev/null)"
  if [ "$SERVER" = rust ]; then
    python3 "$ROOT/scripts/play-report.py" "$RUN_DIR" > "$RUN_DIR/report.txt" 2>&1 || true
    echo "session report: ${RUN_DIR#"$ROOT"/}/report.txt; replay the session: scripts/play-replay.sh ${RUN_DIR#"$ROOT"/}"
  fi
}
trap cleanup EXIT INT TERM

# Where the server listens: published on 127.0.0.1:27016, or (CAPTURE=1) on a private network behind the proxy.
PUBLISH=(-p 127.0.0.1:27016:27016)
if [ "${CAPTURE:-}" = 1 ]; then
  [ -x "$ROOT/target/release/csrs-capture" ] || { echo "build the proxy first: scripts/cargo.sh build --release -p csrs-capture" >&2; exit 1; }
  docker rm -f csrs-play-proxy >/dev/null 2>&1 || true
  docker network rm csrs-play-net >/dev/null 2>&1 || true
  docker network create csrs-play-net >/dev/null
  CAPTURE_ON=1
  PUBLISH=(--network csrs-play-net)
fi

if [ "$SERVER" = rust ]; then
  PLAY_ARGS="--root /data --map $MAP --maxplayers ${PLAY_MAXPLAYERS:-4} --max-edicts 2048 --game library --library /lib/cs_server.so \
    --fs-stdio /lib/libcsrs_fs_stdio.so --cvar mp_logdetail=3 ${PLAY_CVARS:-}"
  MOVELOG_ARG=""; [ "${PLAY_MOVELOG:-}" = 1 ] && MOVELOG_ARG="--movelog /run-out/movelog.jsonl"
  GAME_DIR_MOUNT=()
  if [ -n "${PLAY_GAME_DIR:-}" ]; then
    GAME_DIR_MOUNT=(--mount "type=bind,src=$(realpath "$PLAY_GAME_DIR"),dst=/game,readonly")
    PLAY_ARGS="$PLAY_ARGS --game-dir /game"
    realpath "$PLAY_GAME_DIR" > "$RUN_DIR/game-dir.txt"  # scripts/play-replay.sh mounts it again
  fi
  docker rm -f csrs-play-server >/dev/null 2>&1 || true
  # shellcheck disable=SC2086 # PLAY_CVARS is a list of arguments
  docker run -d --init --name csrs-play-server "${PUBLISH[@]}" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$LIB_SERVER,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" --mount "type=bind,src=$FS_STDIO,dst=/lib/libcsrs_fs_stdio.so,readonly" \
    "${GAME_DIR_MOUNT[@]}" -v "$RUN_DIR:/run-out" --entrypoint /csrs-server csrs-rust-i686 \
    $PLAY_ARGS --listen 0.0.0.0:27016 \
    --record /run-out/session.rec --metrics /run-out/metrics.jsonl --console /run-out/console.txt \
    $MOVELOG_ARG >/dev/null
  # The arguments that define the session, for scripts/play-replay.sh (it replays with the same ones).
  echo "$PLAY_ARGS" > "$RUN_DIR/server-args.txt"
  echo "server: Rust (csrs-server --game library), ws://localhost:27016/ws ($MAP); live: scripts/play-monitor.sh"
else
  # Not --rm: the exit state is read at the end (cleanup), then the container is removed.
  docker rm -f csrs-play-server >/dev/null 2>&1 || true
  PROFILE_MOUNTS=()
  if [ -n "${PLAY_GAME_DIR:-}" ]; then
    for e in "$(realpath "$PLAY_GAME_DIR")"/*; do PROFILE_MOUNTS+=(--mount "type=bind,src=$e,dst=/csjs/cstrike/$(basename "$e"),readonly"); done
  fi
  # `--cvar name=value` as the C engine's `+name value`.
  C_CVARS="$(echo "${PLAY_CVARS:-}" | sed -E 's/--cvar ([^= ]+)=([^ ]*)/+\1 \2/g')"
  echo "C settings: +maxplayers ${PLAY_MAXPLAYERS:-4} +mp_logdetail 3 $C_CVARS" >> "$RUN_DIR/run.txt"
  # shellcheck disable=SC2086 # C_CVARS is a list of arguments
  # As this user when a profile is mounted: its pinned meshes are not world-readable (e2e/s4/zbot-ref.sh does the same).
  USER_ARG=(); [ ${#PROFILE_MOUNTS[@]} -gt 0 ] && USER_ARG=(-u "$(id -u):$(id -g)")
  docker run -d -i --name csrs-play-server "${PUBLISH[@]}" "${USER_ARG[@]}" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" "${PROFILE_MOUNTS[@]}" csjs-public-server \
    +hostname csrs-local +maxplayers "${PLAY_MAXPLAYERS:-4}" +mp_logdetail 3 $C_CVARS +map "$MAP" >/dev/null
  echo "server: ws://localhost:27016/ws ($MAP); logs: docker logs -f csrs-play-server"
fi
docker logs -f csrs-play-server > "$RUN_DIR/server.log" 2>&1 &
LOGGER=$!
if [ -n "${CAPTURE_ON:-}" ]; then
  docker run -d --name csrs-play-proxy --network csrs-play-net -p 127.0.0.1:27016:27016 -u "$(id -u):$(id -g)" -v "$RUN_DIR:/out" \
    --mount "type=bind,src=$ROOT/target/release/csrs-capture,dst=/csrs-capture,readonly" \
    rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-play-server:27016 -o /out/capture.cap >/dev/null
  echo "capture: ${RUN_DIR#"$ROOT"/}/capture.cap (the browser connects through the proxy)"
fi
guard_watch_start csrs-play-server ${CAPTURE_ON:+csrs-play-proxy}

if [ "$MODE" = local ]; then
  [ -f "$STAGE/m/latest.json" ] || { echo "no staged tree in $STAGE (csrs-assets stage)" >&2; exit 1; }
  OBJECTS_ARG=()
  if [ -n "${ASSET_OBJECTS:-}" ]; then OBJECTS_ARG=(--objects "$ASSET_OBJECTS"); fi
  "$ROOT/target/release/csrs-assets" serve "$STAGE" --listen 127.0.0.1:8081 --log "$RUN_DIR/assets.log" "${OBJECTS_ARG[@]}" &
  PIDS+=($!)
  echo "assets: $ASSETS (request log: ${RUN_DIR#"$ROOT"/}/assets.log)"
fi

echo "website: http://localhost:8080/play  (mode $MODE, assets $ASSETS)"
cd "$CLONE/website"
NEXT_PUBLIC_CSJS_SERVER_URL=ws://localhost:27016/ws \
NEXT_PUBLIC_CSJS_ASSET_DELIVERY="$DELIVERY" NEXT_PUBLIC_CSJS_ASSET_URL="$ASSETS" \
  pnpm exec next dev --hostname 127.0.0.1 --port 8080 &
PIDS+=($!)
wait "${PIDS[-1]}"
