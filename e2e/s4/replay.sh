#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 PT phase 2: a recorded session replays to the same server output, with the play-session tooling on.
# `csrs-server --game library` (i686, ReGameDLL) runs a full round on de_dust2 with two headless clients (a
# counter-terrorist who walks and fires, a terrorist who walks; mp_roundtime 1, so the round ends by time and the next
# starts), with --record, --metrics and --console; during the session the console gets a mark, a trace filter
# (PM_Move), the trace on and off (the trace must then hold only PM_Move lines), a status request and an unknown
# command. Then the same server binary replays the recording offline with the same
# arguments (`--replay`), which must report every step's output equal. The session report
# (scripts/play-report.py) is written from the run's files.
#
# Usage: GAME_DATA=<game-data root> [SECS=75] e2e/s4/replay.sh <run>
# Output (gitignored): private/s6e/replay/<run>/: session.rec, metrics.jsonl, console.txt, server.log, probe-*.jsonl,
# replay.json, replay.log, report.txt.
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GAME_DATA="${GAME_DATA:?game-data root}"
SECS="${SECS:-75}"
OUT="$ROOT/private/s6e/replay/$RUN"
NAME=csrs-replay-server
PORT=27019
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
mkdir -p "$OUT"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-i686 \
  cargo build -q --release --target i686-unknown-linux-gnu -p csrs-host --bin csrs-server -p csrs-fs-stdio
"$ROOT/scripts/cargo.sh" build -q --release -p csrs-host --bin csrs-probe
BIN="$ROOT/target/i686-unknown-linux-gnu/release"
cleanup() { timeout 30 docker rm -f "$NAME" >/dev/null 2>&1 || true; }
trap cleanup EXIT
trap 'exit 130' INT TERM
cleanup
: > "$OUT/console.txt"
# The session's arguments; the replay gets the same ones.
ARGS="--root /data --game library --library /lib/cs_server.so --fs-stdio /lib/libcsrs_fs_stdio.so --map de_dust2 \
  --maxplayers 4 --max-edicts 2048 --seed 1234 --cvar mp_freezetime=0 --cvar mp_roundtime=1 --cvar mp_logdetail=3"
mounts() {
  echo "--mount type=bind,src=$GAME_DATA,dst=/data,readonly --mount type=bind,src=$BIN/csrs-server,dst=/csrs-server,readonly \
    --mount type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly \
    --mount type=bind,src=$BIN/libcsrs_fs_stdio.so,dst=/lib/libcsrs_fs_stdio.so,readonly -v $OUT:/out"
}
# shellcheck disable=SC2046,SC2086 # word splitting intended
docker run -d --init --name "$NAME" -p "127.0.0.1:$PORT:27016" --memory 1g -u "$(id -u):$(id -g)" $(mounts) \
  --entrypoint /csrs-server csrs-rust-i686 $ARGS --listen 0.0.0.0:27016 --seconds "$((SECS + 10))" \
  --record /out/session.rec --metrics /out/metrics.jsonl --console /out/console.txt > /dev/null
sleep 4
probe() { # name args...
  n="$1"; shift
  timeout $((SECS + 30)) "$ROOT/target/release/csrs-probe" --connect "127.0.0.1:$PORT" --delta "$GAME_DATA/cstrike/delta.lst" \
    --root "$GAME_DATA" --seconds "$SECS" --name "$n" --out "$OUT/probe-$n.jsonl" "$@" > "$OUT/probe-$n.out" 2>&1 \
    || echo "probe $n: exit $?" >> "$OUT/probe-$n.out"
}
probe ct --cmd "jointeam 2" --cmd "joinclass 1" --walk --attack 20:21 --attack 40:41 &
P1=$!
sleep 1
probe t --cmd "jointeam 1" --cmd "joinclass 1" --walk &
P2=$!
# The console during the session (as scripts/play-console.sh appends).
( sleep 10; echo "mark replay test: a marker" >> "$OUT/console.txt"
  sleep 2; echo "trace filter PM_Move" >> "$OUT/console.txt"
  sleep 1; echo "trace on" >> "$OUT/console.txt"
  sleep 2; echo "trace off" >> "$OUT/console.txt"
  sleep 1; echo "status" >> "$OUT/console.txt"
  sleep 1; echo "bogus" >> "$OUT/console.txt" ) &
wait $P1 $P2 || true
timeout $((30)) docker wait "$NAME" > "$OUT/exit.txt" 2>&1 || { echo "server did not end: stopping it"; docker stop -t 5 "$NAME" > /dev/null; }
timeout 30 docker logs "$NAME" > "$OUT/server.log" 2>&1 || true
cleanup
echo "== session: $(ls -l "$OUT/session.rec" | awk '{print $5}') bytes recorded, $(wc -l < "$OUT/metrics.jsonl") metrics lines"
grep -h "^console:\|^MARK" "$OUT/server.log" || true
# The trace while it was on: only the filtered calls (dll.PM_Move, one per client command).
TRACED=$(grep -c "^\[gamedll\]" "$OUT/server.log" || true)
OTHER=$(grep "^\[gamedll\]" "$OUT/server.log" | grep -vc "PM_Move" || true)
echo "== trace: $TRACED lines while on, $OTHER of them not PM_Move"
[ "$TRACED" -gt 0 ] && [ "$OTHER" -eq 0 ] || { echo "the console's trace filter did not work" >&2; R_TRACE=1; }
# The replay: the same arguments, no listener, offline.
# shellcheck disable=SC2046,SC2086
timeout 600 docker run --rm --network none -u "$(id -u):$(id -g)" $(mounts) --entrypoint /csrs-server csrs-rust-i686 \
  $ARGS --replay /out/session.rec > "$OUT/replay.json" 2> "$OUT/replay.log" && R=0 || R=$?
echo "== replay (exit $R): $(cat "$OUT/replay.json")"
python3 "$ROOT/scripts/play-report.py" "$OUT" | tee "$OUT/report.txt"
[ -z "${R_TRACE:-}" ] || exit 1
exit "$R"
