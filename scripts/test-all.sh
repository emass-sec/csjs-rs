#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R A4 (review M12): the whole test suite in one command, with tests that ran kept apart from tests that skipped.
# Tests that need private inputs (the game data, the reference library, the C recordings, the delta oracle) pass
# without running when an input is missing, unless CSRS_REQUIRE_INPUTS is set; each such skip is written to
# $CSRS_SKIP_LOG, so this script can count it.
#   1. the workspace tests (scripts/cargo.sh, x86_64), with no private inputs: every input-needing test skips, and is
#      reported as skipped, not as passed. (csrs-gamedll's real-library tests are compiled for i686 only, so they are
#      not in this count at all; they run in step 2b);
#   2. the same input-needing tests with their inputs and CSRS_REQUIRE_INPUTS (a missing input fails, it cannot skip):
#      the synthetic game on real maps, the delta and lag-compensation oracles (x86_64), then scripts/gamedll-m1.sh (i686, the real
#      library, both malloc fills, every C reference session).
#   3. e2e/s4r/docker-net-smoke.sh: library-probe.sh, rounds.sh and combat.sh, briefly, against the Rust server behind
#      the capture proxy on a private Docker network (R1's local-only listen default broke all three unnoticed).
# Needs GAME_DATA and the inputs scripts/gamedll-m1.sh lists; CSRS_DELTA_LST (a delta.lst; default
# $GAME_DATA/cstrike/delta.lst, else $GAME_DATA/valve/delta.lst) and the oracles (experiments/delta-oracle/build.sh,
# experiments/unlag-oracle/build.sh).
# Usage: GAME_DATA=<game data root> scripts/test-all.sh      Writes target/test-all/ (logs, the skip list, the summary).
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/target/test-all"
DATA="${GAME_DATA:-}"
fail() { echo "test-all: $*" >&2; exit 1; }
[ -n "$DATA" ] && [ -d "$DATA/cstrike/maps" ] || fail "GAME_DATA must name the game data root (with cstrike/maps)"
DELTA="${CSRS_DELTA_LST:-}"
[ -n "$DELTA" ] || for d in "$DATA/cstrike/delta.lst" "$DATA/valve/delta.lst"; do [ -f "$d" ] && DELTA="$d" && break; done
[ -n "$DELTA" ] && [ -f "$DELTA" ] || fail "no delta.lst (CSRS_DELTA_LST)"
for f in oracle-x87 oracle-sse2; do [ -f "$ROOT/target/delta-oracle/$f" ] || fail "no target/delta-oracle/$f (experiments/delta-oracle/build.sh)"; done
for f in oracle-x87 oracle-sse2; do [ -f "$ROOT/target/unlag-oracle/$f" ] || fail "no target/unlag-oracle/$f (experiments/unlag-oracle/build.sh)"; done
rm -rf "$OUT"; mkdir -p "$OUT"

# The totals of libtest's "test result:" lines in a log: passed failed ignored.
totals() { grep -o 'test result: [A-Za-z]*\. [0-9]* passed; [0-9]* failed; [0-9]* ignored' "$1" |
  awk '{p+=$4; f+=$6; i+=$8} END {print p+0, f+0, i+0}'; }

echo "== 1. workspace tests, no private inputs"
set +e
ENV="CSRS_SKIP_LOG=/src/target/test-all/skips-workspace.txt" "$ROOT/scripts/cargo.sh" test --workspace --no-fail-fast >"$OUT/workspace.log" 2>&1
ws=$?
set -e
touch "$OUT/skips-workspace.txt"
set -- $(totals "$OUT/workspace.log"); wp=$1 wf=$2 wi=$3
ws_skipped=$(wc -l <"$OUT/skips-workspace.txt")

echo "== 2a. the synthetic game on real maps, and the delta oracle, with their inputs (x86_64)"
set +e
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -e CSRS_REQUIRE_INPUTS=1 -e CSRS_SKIP_LOG=/src/target/test-all/skips-inputs.txt \
  -e GAME_DATA=/data -e CSRS_DELTA_LST=/delta/delta.lst \
  -v "$ROOT:/src" -v "$DATA:/data:ro" -v "$(dirname "$DELTA"):/delta:ro" -w /src rust:1-bookworm \
  sh -c "cargo test --no-fail-fast -p csrs-game-synth --test real_map --test combat --test dust2_walk && cargo test --no-fail-fast -p csrs-delta --test oracle && cargo test --no-fail-fast -p csrs-engine --test unlag_oracle" \
  >"$OUT/inputs.log" 2>&1
is=$?
echo "== 2b. scripts/gamedll-m1.sh (i686, the real library)"
GAME_DATA="$DATA" "$ROOT/scripts/gamedll-m1.sh" >"$OUT/gamedll-m1.log" 2>&1
ms=$?
# 3. The Docker-network e2e scripts (the Rust server behind the capture proxy), each run briefly.
GAME_DATA="$DATA" "$ROOT/e2e/s4r/docker-net-smoke.sh" >"$OUT/docker-net-smoke.log" 2>&1
ds=$?
set -e
touch "$OUT/skips-inputs.txt"
set -- $(totals "$OUT/inputs.log"); ip=$1 if_=$2 ii=$3
set -- $(totals "$OUT/gamedll-m1.log"); mp=$1 mf=$2 mi=$3
in_skipped=$(wc -l <"$OUT/skips-inputs.txt")

{
  echo "test-all summary ($(date -u +%Y-%m-%dT%H:%MZ))"
  echo "1. workspace (no private inputs): exit $ws; $((wp - ws_skipped)) executed and passed, $ws_skipped skipped for missing inputs (counted by libtest as passed), $wf failed, $wi ignored"
  sed 's/^/     skipped: /' "$OUT/skips-workspace.txt"
  echo "2a. synthetic game on real maps and delta oracle (inputs required): exit $is; $ip passed, $if_ failed, $ii ignored, $in_skipped skipped"
  echo "2b. gamedll-m1 (inputs required, i686, both fills): exit $ms; $mp passed (test-binary runs over every step), $mf failed, $mi ignored"
  echo "3. Docker-network smoke (library-probe, rounds, combat against the Rust server): exit $ds; $(grep -c ' in the game$' "$OUT/docker-net-smoke.log") clients in the game, $(grep -c 'FAIL' "$OUT/docker-net-smoke.log") failures"
} | tee "$OUT/summary.txt"
[ "$ws" = 0 ] && [ "$is" = 0 ] && [ "$ms" = 0 ] && [ "$ds" = 0 ] && [ "$in_skipped" = 0 ] || fail "a step failed or a required-input test skipped (target/test-all/)"
