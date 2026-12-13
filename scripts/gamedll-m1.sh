#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 task 6b-R: the real-library checks of csrs-gamedll, on i686 in the csrs-rust-i686 image, offline, as the host
# user. Fails when an input is missing (review M3: the tests used to pass silently without them).
#   CSRS_GAMEDLL  ReGameDLL's cs_server.so (default target/refs/regamedll-x87/cs_server.so, scripts/build-ref.sh)
#   GAME_DATA     the game data root, with cstrike/ and valve/ (required; never committed)
#   CSRS_CALLLOG  the C reference call log (default e2e/s05/out/calllog-dust2-v3/calllog.jsonl)
# Runs, each in a fresh process:
#   1. the gamedll unit, stand-in and probe tests on i686 (the real i386 layouts);
#   2. M1 (tests/map_load.rs) with MALLOC_PERTURB_=255, the standard form (malloc returns zeroed blocks, as in the
#      reference run), then with MALLOC_PERTURB_=1 (blocks filled with 0xFE; freed memory poisoned);
#   3. the two-map test (tests/two_maps.rs) under the same two fills.
# Writes target/gamedll-m1/ (the logs, the coverage, field and fact tables).
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LIB="${CSRS_GAMEDLL:-$ROOT/target/refs/regamedll-x87/cs_server.so}"
LOG="${CSRS_CALLLOG:-$ROOT/e2e/s05/out/calllog-dust2-v3/calllog.jsonl}"
DATA="${GAME_DATA:-}"
fail() { echo "gamedll-m1: $*" >&2; exit 1; }
[ -f "$LIB" ] || fail "no game library at $LIB (CSRS_GAMEDLL; scripts/build-ref.sh builds it)"
[ -f "$LOG" ] || fail "no reference call log at $LOG (CSRS_CALLLOG)"
[ -n "$DATA" ] && [ -d "$DATA/cstrike/maps" ] || fail "GAME_DATA must name the game data root (with cstrike/maps)"
run() { perturb=$1; shift
  docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
    -e CARGO_NET_OFFLINE=true -e CSRS_REQUIRE_INPUTS=1 -e MALLOC_PERTURB_="$perturb" \
    -e CSRS_GAMEDLL=/in/cs_server.so -e CSRS_CALLLOG=/in/calllog.jsonl -e GAME_DATA=/data \
    --mount "type=bind,src=$LIB,dst=/in/cs_server.so,readonly" --mount "type=bind,src=$LOG,dst=/in/calllog.jsonl,readonly" \
    --mount "type=bind,src=$DATA,dst=/data,readonly" -v "$ROOT:/src" -w /src csrs-rust-i686 \
    sh -c "cargo test -q -p csrs-gamedll --target i686-unknown-linux-gnu $* -- --nocapture"; }
echo "== i686: unit, stand-in, probe and dual-store tests"
run "" --lib --test boundary --test probes --test dual_store
for p in 255 1; do
  echo "== M1, MALLOC_PERTURB_=$p"
  run "$p" --test map_load
  echo "== two maps, MALLOC_PERTURB_=$p"
  run "$p" --test two_maps
done
echo "gamedll-m1: all passed"
