#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R: smoke test for the three e2e scripts whose Rust server sits behind the capture proxy on a private Docker
# network (e2e/s4/library-probe.sh, rounds.sh, combat.sh). R1's local-only default listen address broke all three
# unnoticed until D37 (no suite ran them): this runs each briefly against the Rust server and fails unless every
# headless client got into the game and the capture's netchan verifier passed.
# Usage: GAME_DATA=<game-data root> e2e/s4r/docker-net-smoke.sh      (about 4 minutes; scripts/test-all.sh step 3)
# Runs: private/s6c/smoke-<stamp>-library, private/s6c/smoke-<stamp>-rounds, private/s6d/smoke-<stamp>-combat.
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
: "${GAME_DATA:?game-data root}"
STAMP="$(date +%Y%m%d-%H%M%S)"
fails=0
check() { # name dir probe...
  name="$1" dir="$2"; shift 2
  for p in "$@"; do
    if tail -n 1 "$dir/$p.jsonl" 2>/dev/null | grep -q '"summary":true,"active":true'; then
      echo "smoke $name: $p in the game"
    else
      echo "smoke $name: FAIL: $p never got into the game ($dir/$p.jsonl)"; fails=$((fails + 1))
    fi
  done
  if grep -q "^verify netchan: exit" "$dir/verify-netchan.txt" 2>/dev/null || [ ! -s "$dir/verify-netchan.txt" ]; then
    echo "smoke $name: FAIL: the netchan verifier failed or did not run ($dir/verify-netchan.txt)"; fails=$((fails + 1))
  fi
}
SECONDS_RUN=20 "$ROOT/e2e/s4/library-probe.sh" "smoke-$STAMP-library" >/dev/null 2>&1 || echo "smoke library: script exit $?"
check library "$ROOT/private/s6c/smoke-$STAMP-library" probe
SECONDS_RUN=30 CT_KILL=20 "$ROOT/e2e/s4/rounds.sh" "smoke-$STAMP-rounds" >/dev/null 2>&1 || echo "smoke rounds: script exit $?"
check rounds "$ROOT/private/s6c/smoke-$STAMP-rounds" probe-t1 probe-t2 probe-ct
SECONDS_RUN=20 "$ROOT/e2e/s4/combat.sh" "smoke-$STAMP-combat" >/dev/null 2>&1 || echo "smoke combat: script exit $?"
check combat "$ROOT/private/s6d/smoke-$STAMP-combat" probe-shooter probe-victim probe-t
[ "$fails" = 0 ] && echo "smoke: all three scripts reached the game" || { echo "smoke: $fails failure(s)"; exit 1; }
