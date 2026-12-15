#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 task 9 (D33): players against ReGameDLL's bots over the network, on the Rust engine. `csrs-server --game library`
# (i686) hosts the reference library with a bot profile (--game-dir: game_init.cfg with bot_enable 1, the bot data and
# the pinned mesh, configs/README.md; never committed). Two headless clients (csrs-probe, S3's client over WebSocket)
# join the counter-terrorists: one walks and fires, one stands. The console adds the bots (`bot_add_t` twice, after the
# bot cvars), as an operator types them. The session is recorded and then replayed offline by the same binary with the
# same arguments, which must report every step's output equal (the bots' commands run inside the game's StartFrame, so
# the replay checks their determinism too). The session report (scripts/play-report.py) is written from the run's files.
#
# No browser, so no browser memory guard is needed: the server is capped at 1 GB and the clients are native processes.
#
# Usage: GAME_DATA=<game-data root> [PROFILE=private/s9/game-zbot] [SECS=120] [BOTS="bot_add_t;bot_add_t"]
#        e2e/s4/bots-net.sh <run>
# Output (gitignored): private/s9/net/<run>/: session.rec, metrics.jsonl, console.txt, server.log, probe-*.jsonl,
# replay.json, replay.log, report.txt, summary.txt.
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GAME_DATA="${GAME_DATA:?game-data root}"
SECS="${SECS:-120}"
PROFILE="$(realpath "${PROFILE:-$ROOT/private/s9/game-zbot}")"
BOTS="${BOTS:-bot_add_t;bot_add_t}"
OUT="$ROOT/private/s9/net/$RUN"
NAME=csrs-bots-net-server
PORT=27021
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
[ -f "$PROFILE/game_init.cfg" ] || { echo "$PROFILE has no game_init.cfg (configs/README.md)" >&2; exit 1; }
case "$OUT$PROFILE$GAME_DATA" in *[[:space:]]*) echo "paths with spaces are not supported here" >&2; exit 1;; esac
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
{
  printf 'profile=%s\nsecs=%s\nbots=%s\n' "$(basename "$PROFILE")" "$SECS" "$BOTS"
  printf 'game_library_sha256=%s\n' "$(sha256sum "$GAMELIB" | cut -c1-64)"
  printf 'nav_sha256=%s\n' "$(sha256sum "$PROFILE/maps/de_dust2.nav" 2>/dev/null | cut -c1-64)"
} > "$OUT/run.txt"
# The session's arguments; the replay gets the same ones.
ARGS="--root /data --game-dir /game --game library --library /lib/cs_server.so --fs-stdio /lib/libcsrs_fs_stdio.so \
  --map de_dust2 --maxplayers 8 --max-edicts 2048 --seed 4321 --cvar mp_freezetime=2 --cvar mp_roundtime=1 \
  --cvar mp_logdetail=3 --cvar mp_limitteams=0 --cvar mp_autoteambalance=0"
mounts() {
  echo "--mount type=bind,src=$GAME_DATA,dst=/data,readonly --mount type=bind,src=$PROFILE,dst=/game,readonly \
    --mount type=bind,src=$BIN/csrs-server,dst=/csrs-server,readonly \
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
probe walker --cmd "jointeam 2" --cmd "joinclass 1" --walk --attack 20:22 --attack 45:47 --attack 70:72 --attack 95:97 &
P1=$!
sleep 1
probe stander --cmd "jointeam 2" --cmd "joinclass 2" --attack 30:32 --attack 60:62 &
P2=$!
# The operator: the bot cvars, then the bots, once both players are in.
( sleep 6
  for l in "mark bots join" "bot_join_after_player 0" "bot_difficulty 1" "bot_chatter normal"; do echo "$l" >> "$OUT/console.txt"; done
  echo "$BOTS" | tr ';' '\n' >> "$OUT/console.txt" ) &
wait $P1 $P2 || true
timeout 30 docker wait "$NAME" > "$OUT/exit.txt" 2>&1 || { echo "server did not end: stopping it"; docker stop -t 5 "$NAME" > /dev/null; }
timeout 30 docker logs "$NAME" > "$OUT/server.log" 2>&1 || true
cleanup
echo "== session: $(ls -l "$OUT/session.rec" | awk '{print $5}') bytes recorded, $(wc -l < "$OUT/metrics.jsonl") metrics lines, server exit $(cat "$OUT/exit.txt")"
grep -h "^console:" "$OUT/server.log" || true
# The replay: the same arguments, no listener, offline.
# shellcheck disable=SC2046,SC2086
timeout 900 docker run --rm --network none -u "$(id -u):$(id -g)" $(mounts) --entrypoint /csrs-server csrs-rust-i686 \
  $ARGS --replay /out/session.rec > "$OUT/replay.json" 2> "$OUT/replay.log" && R=0 || R=$?
echo "== replay (exit $R): $(cat "$OUT/replay.json")"
python3 "$ROOT/scripts/play-report.py" "$OUT" > "$OUT/report.txt" 2>&1 || true
# What happened between the players and the bots: the game's log lines (mp_logdetail 3), bot or player, and the
# client side (each probe's messages and read errors).
{
  echo "bots that entered the game: $(grep -c '<ID_BOT><>" entered the game' "$OUT/server.log" || true)"
  grep -o '"[^"]*<[0-9]*><[^>]*><[A-Z]*>" \(killed\|attacked\|triggered\) "[^"]*"\( with "[^"]*"\)\?\|World triggered "[^"]*"\|Team "[A-Z]*" triggered "[^"]*"' "$OUT/server.log" \
    | sed 's/<[0-9]*><[^>]*>//g' | sort | uniq -c | sort -rn | head -40
  for n in walker stander; do echo "probe $n: $(tail -n 1 "$OUT/probe-$n.out" | cut -c1-200)"; done
  echo "fail-stop or unsupported lines in the server log: $(grep -c -i 'unsupported\|fail-stop\|panicked' "$OUT/server.log" || true)"
} > "$OUT/summary.txt"
cat "$OUT/summary.txt"
exit "$R"
