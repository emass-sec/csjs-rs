#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The complete S3 reference replay: every capture verifier on cap2 and cap1 (counts only), and the delta
# codec against the engine's own C (experiments/delta-oracle, built first with its build.sh). The game's
# cstrike folder is mounted read-only from GAME_DATA; nothing is copied into the repository.
#   GAME_DATA=<...>/cstrike scripts/s3-replay.sh            # exit status 0 only if every step passed
set -e
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
: "${GAME_DATA:?set GAME_DATA to the game's cstrike folder}"
C="$ROOT/scripts/cargo.sh"
M="src=$GAME_DATA,dst=/data,readonly"
fail=0
step() { echo "== $*"; "$@" || { echo "FAILED: $*"; fail=1; }; }
# S4-R R10: the captures as pinned (refs/recordings.tsv).
"$ROOT/scripts/pin-recordings.sh" check "$ROOT"/private/s3/cap1/capture.cap "$ROOT"/private/s3/cap1/spy/pmove-v2.bin \
  "$ROOT"/private/s3/cap2/capture.cap "$ROOT"/private/s3/cap2/spy/pmove-v2.bin
for cap in cap2 cap1; do
  P=""; [ $cap = cap1 ] && P="--prefix"
  step "$C" run -q --release -p csrs-netchan --example verify_capture -- private/s3/$cap/capture.cap $P
  step env MOUNT="$M" "$C" run -q --release -p csrs-msg --example verify_capture -- private/s3/$cap/capture.cap \
    --delta-lst /data/delta.lst --spy private/s3/$cap/spy/pmove-v2.bin $P
  step env MOUNT="$M" "$C" run -q --release -p csrs-signon --example verify_capture -- private/s3/$cap/capture.cap \
    --delta-lst /data/delta.lst --maps /data/maps $P
done
step env MOUNT="$M" "$C" test -q -p csrs-delta --test oracle -- --nocapture
[ $fail = 0 ] && echo "s3-replay: all steps passed" || { echo "s3-replay: FAILED"; exit 1; }
