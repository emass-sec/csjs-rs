#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 task 6a: every call into the C engine's random generator while REAL network clients join, for comparison
# with the fake-player sessions of e2e/s05 (RNGTRACE=1). The C engine is a build of the SSE2 reference with
# refs/patches/engine-rngtrace.patch (scripts/build-ref.sh), hosting ReGameDLL through the spy with the call log.
# Two headless clients (csrs-probe, S3's client-side code over WebSocket) join eight seconds apart and walk, so
# each join's draws can be told apart.
#
#   csrs-probe A ─┐
#                 ├── ws://csrs-6a-server:27016/ws ── C engine (rngtrace) + spy (call log) + ReGameDLL
#   csrs-probe B ─┘
#
# Usage: GAME_DATA=<game-data root> [ENGINE=target/refs/engine-sse2-rngtrace/xash]
#        [GAMELIB=target/refs/regamedll-sse2/cs_server.so] e2e/s4/rng-real-client.sh <run-name>
# Output (gitignored): private/s6a/<run-name>/: rng-trace.tsv, spy/ (calllog.jsonl), probe-{a,b}.jsonl, logs.
# Needs: scripts/build-spy.sh, scripts/cargo.sh build --release -p csrs-host (the csrs-probe binary).
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GAME_DATA="${GAME_DATA:?game-data root}"
ENGINE="$(realpath "${ENGINE:-$ROOT/target/refs/engine-sse2-rngtrace/xash}")"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
SPY="$ROOT/target/i686-unknown-linux-gnu/release"
BIN="$ROOT/target/release"
OUT="$ROOT/private/s6a/$RUN"
NET=csrs-6a
[ -x "$BIN/csrs-probe" ] || { echo "build first: scripts/cargo.sh build --release -p csrs-host" >&2; exit 1; }
[ -f "$SPY/libcsrs_spy.so" ] || { echo "build the spy first: scripts/build-spy.sh" >&2; exit 1; }
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
mkdir -p "$OUT/spy"
printf 'engine_sha256=%s\ngame_library_sha256=%s\nmap=de_dust2\nclients=2 csrs-probe, joined 8 s apart\n' \
  "$(sha256sum "$ENGINE" | cut -c1-64)" "$(sha256sum "$GAMELIB" | cut -c1-64)" > "$OUT/reference.txt"

cleanup() {
  docker rm -f csrs-6a-server csrs-6a-probe-a csrs-6a-probe-b >/dev/null 2>&1 || true
  docker network rm "$NET" >/dev/null 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' INT TERM
docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null

docker run -d --rm --name csrs-6a-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$SPY,dst=/spy,readonly" \
  --mount "type=bind,src=$ENGINE,dst=/csjs/xash,readonly" --mount "type=bind,src=$GAMELIB,dst=/csjs/cs_server.so,readonly" \
  -v "$OUT:/out" -e CSRS_RNGTRACE=/out/rng-trace.tsv -e CSRS_SPY_OUT=/out/spy -e CSRS_SPY_CALLLOG=1 \
  --entrypoint /csjs/xash csjs-public-server \
  -game cstrike -rodir /data -dll /spy/libcsrs_spy.so -console +hostname s6a +maxplayers 4 \
  +sys_ticrate 100 +mp_freezetime 0 +mp_limitteams 0 +mp_autoteambalance 0 +map de_dust2 > /dev/null
sleep 6

probe() {
  docker run -d --rm --name "csrs-6a-probe-$1" --network "$NET" --memory 512m -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$BIN/csrs-probe,dst=/csrs-probe,readonly" \
    -v "$OUT:/out" rust:1-bookworm /csrs-probe --connect csrs-6a-server:27016 --delta /data/cstrike/delta.lst \
    --root /data --name "probe-$1" --walk --seconds "$2" --out "/out/probe-$1.jsonl" > /dev/null
}
probe a 20
sleep 8
probe b 12
# Both probes stop by themselves; wait for them, then give the server a second to log the drops.
while docker ps --format '{{.Names}}' | grep -q '^csrs-6a-probe-'; do sleep 1; done
sleep 1
docker logs csrs-6a-server > "$OUT/server.log" 2>&1 || true
tail -n 1 "$OUT/probe-a.jsonl" "$OUT/probe-b.jsonl" | cut -c1-300
wc -l "$OUT/rng-trace.tsv"
