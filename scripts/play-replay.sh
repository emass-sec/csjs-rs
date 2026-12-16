#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Replays a SERVER=rust play session (S4 PT phase 2) offline: csrs-server --replay with the session's own arguments
# (server-args.txt) on its recording (session.rec), checking that every step sends the same bytes as it did live.
# Writes replay.json into the run folder and refreshes report.txt. Exit 0 when the output is the same.
# A bot session's profile folder (game-dir.txt, written by play-local.sh) is mounted again at /game, read-only.
# Usage: scripts/play-replay.sh [run dir]     (default private/play-logs/latest)   Env: GAME_DATA, GAMELIB,
# REPLAY_TIMEOUT (seconds, default 7200), MOVELOG=1 (also write movelog.jsonl: each client move packet as the server ran
# it, csrs-server --movelog; scripts/movelog-report.py reads it)
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIR="$(realpath "${1:-$ROOT/private/play-logs/latest}")"
GAME_DATA="${GAME_DATA:-$HOME/code/csjs/website/public/game-data}"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
BIN="$ROOT/target/i686-unknown-linux-gnu/release"
[ -f "$DIR/session.rec" ] && [ -f "$DIR/server-args.txt" ] || { echo "no session.rec or server-args.txt in $DIR" >&2; exit 1; }
GAME_DIR_MOUNT=""
MOVELOG_ARG=""; [ "${MOVELOG:-}" = 1 ] && MOVELOG_ARG="--movelog /run-out/movelog.jsonl"
if [ -f "$DIR/game-dir.txt" ]; then
  GAME_DIR="$(cat "$DIR/game-dir.txt")"; [ -d "$GAME_DIR" ] || { echo "the session's profile folder $GAME_DIR is gone" >&2; exit 1; }
  GAME_DIR_MOUNT="--mount type=bind,src=$GAME_DIR,dst=/game,readonly"
fi
# shellcheck disable=SC2046 # the recorded arguments are a list
# shellcheck disable=SC2086 # GAME_DIR_MOUNT is empty or one argument
docker run --rm --network none -u "$(id -u):$(id -g)" $GAME_DIR_MOUNT \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$BIN/csrs-server,dst=/csrs-server,readonly" \
  --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" \
  --mount "type=bind,src=$BIN/libcsrs_fs_stdio.so,dst=/lib/libcsrs_fs_stdio.so,readonly" -v "$DIR:/run-out" \
  --entrypoint timeout csrs-rust-i686 -s KILL "${REPLAY_TIMEOUT:-7200}" /csrs-server $(cat "$DIR/server-args.txt") --replay /run-out/session.rec $MOVELOG_ARG \
  > "$DIR/replay.json" 2> "$DIR/replay.log" && R=0 || R=$?
cat "$DIR/replay.json"
python3 "$ROOT/scripts/play-report.py" "$DIR" > "$DIR/report.txt" 2>&1 || true
echo "report: $DIR/report.txt"
exit "$R"
