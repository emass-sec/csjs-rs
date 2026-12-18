#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The S4 closing replay (BUILD-PLAN S4 task 8): every check against the C reference that S4's results rest on, run
# again at the closing commit from the recordings kept in e2e/s05/out/ and private/ (gitignored), plus S3's closing
# replay (the protocol layers S4 builds on) and the in-process suite against the real ReGameDLL. Counts only.
#   1. world_parity --session: the five `-bones` recordings with the SSE2 movement coverage streams (every world and
#      bone query of the game library and the movement code, answered by csrs-world, against the C engine's answers);
#   2. pm_adapter_replay --chain: the strict SSE2 movement corpus through the adapter, every world answer computed;
#   3. game_load_shape and follow_oracle: ReGameDLL's map-load decisions and carried-weapon relinks from the C call logs;
#   4. scripts/s3-replay.sh;
#   5. scripts/gamedll-m1.sh (the in-process tests against the real library, both malloc fills);
#   6. a recorded session (e2e/s4/replay.sh, 6e-9) replayed by today's server: the same output at every step.
# Usage: GAME_DATA=<game-data root> scripts/s4-replay.sh [session-dir]   (default private/s6e/replay/r4)
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
: "${GAME_DATA:?set GAME_DATA to the game-data root (with cstrike/)}"
C="$ROOT/scripts/cargo.sh"
M="src=$GAME_DATA,dst=/data,readonly"
O="$ROOT/e2e/s05/out"
SESSION="${1:-$ROOT/private/s6e/replay/r4}"
fail=0
step() { echo "== $*"; "$@" || { echo "FAILED: $*"; fail=1; }; }
cd "$ROOT" || exit 1
# S4-R R10: every recording read below as pinned (refs/recordings.tsv).
"$ROOT/scripts/pin-recordings.sh" check "$O/calllog-dust2-v3" "$O/calllog-oilrig-v3" "$O"/sse2full-cov-* "$O"/wq-*-s1-bones "$SESSION" \
  || { echo "s4-replay: a recording is not as pinned (refs/recordings.tsv)"; exit 1; }
# Each map with its SSE2 movement coverage stream, as in S4 4h (483,034 queries in all; de_airstrip has none).
for row in de_airstrip:airstrip: de_aztec:aztec:shallow-water de_dust2:dust2:basics de_nuke:nuke:ladders as_oilrig:oilrig:oilrig; do
  map="${row%%:*}"; rest="${row#*:}"; rec="${rest%%:*}"; cov="${rest#*:}"
  PM=""; [ -n "$cov" ] && PM="--pm e2e/s05/out/sse2full-cov-$cov/pmove-v2.bin"
  # shellcheck disable=SC2086 # PM is empty or two arguments
  step env MOUNT="$M" "$C" run -q --release -p csrs-spy --example world_parity -- --bsp "/data/cstrike/maps/$map.bsp" \
    --game /data $PM --session "e2e/s05/out/wq-$rec-s1-bones"
done
for d in "$O"/sse2full-cov-*; do
  map="$(sed -n 's/^map=//p' "$d/reference.txt")"
  # i686: the example copies i386 playermove_t bytes.
  step docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
    -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" --mount "type=bind,$M" -w /src csrs-rust-i686 \
    cargo run -q --release --target i686-unknown-linux-gnu -p csrs-spy --example pm_adapter_replay -- \
    --bsp "/data/cstrike/maps/$map.bsp" --game /data --stream "e2e/s05/out/$(basename "$d")/pmove-v2.bin" --chain
done
step env MOUNT="$M" "$C" run -q --release -p csrs-spy --example game_load_shape -- --log e2e/s05/out/calllog-dust2-v3/calllog.jsonl \
  --bsp /data/cstrike/maps/de_dust2.bsp
step env MOUNT="$M" "$C" run -q --release -p csrs-spy --example game_load_shape -- --log e2e/s05/out/calllog-oilrig-v3/calllog.jsonl \
  --bsp /data/cstrike/maps/as_oilrig.bsp
step "$C" run -q --release -p csrs-spy --example follow_oracle -- e2e/s05/out/calllog-dust2-v3/calllog.jsonl \
  e2e/s05/out/calllog-oilrig-v3/calllog.jsonl
step env GAME_DATA="$GAME_DATA/cstrike" "$ROOT/scripts/s3-replay.sh"
step env GAME_DATA="$GAME_DATA" "$ROOT/scripts/gamedll-m1.sh"
if [ -f "$SESSION/session.rec" ]; then
  # S4-R R10 (review M6): built now, so the replay never runs a stale server.
  docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
    -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-i686 \
    cargo build -q --release --target i686-unknown-linux-gnu -p csrs-host --bin csrs-server -p csrs-fs-stdio \
    || { echo "FAILED: the server build; no replay"; exit 1; }
  BIN="$ROOT/target/i686-unknown-linux-gnu/release"
  GAMELIB="$(realpath "$ROOT/target/refs/regamedll-sse2/cs_server.so")"
  # The session's own arguments (e2e/s4/replay.sh's).
  ARGS="--root /data --game library --library /lib/cs_server.so --fs-stdio /lib/libcsrs_fs_stdio.so --map de_dust2 \
    --maxplayers 4 --max-edicts 2048 --seed 1234 --cvar mp_freezetime=0 --cvar mp_roundtime=1 --cvar mp_logdetail=3"
  echo "== replay of $SESSION"
  # shellcheck disable=SC2086 # ARGS is a list of arguments
  if docker run --rm --network none -u "$(id -u):$(id -g)" --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
      --mount "type=bind,src=$BIN/csrs-server,dst=/csrs-server,readonly" --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" \
      --mount "type=bind,src=$BIN/libcsrs_fs_stdio.so,dst=/lib/libcsrs_fs_stdio.so,readonly" -v "$SESSION:/out:ro" \
      --entrypoint /csrs-server csrs-rust-i686 $ARGS --replay /out/session.rec 2>/dev/null; then :; else echo "FAILED: replay"; fail=1; fi
else
  echo "FAILED: no session recording at $SESSION (run e2e/s4/replay.sh first)"; fail=1
fi
[ $fail = 0 ] && echo "s4-replay: all steps passed" || { echo "s4-replay: FAILED"; exit 1; }
