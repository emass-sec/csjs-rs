#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R3: the latency matrix of e2e/s4r/lag-combat.sh, run one case after another with binaries built once and copied
# (so code edited meanwhile does not change later runs): for each round trip in RTTS, sv_unlag 1 and 0, C and Rust.
# Usage: GAME_DATA=<root> [RTTS="0 100"] [REPEAT=1] [TAG=m] e2e/s4r/lag-matrix.sh
# Runs: private/s6d/lag-<TAG>-<c|rust>-<rtt>-u<unlag>-<n>/. Analysis: e2e/s4r/lag-hits.py private/s6d/lag-<TAG>-*
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
RTTS="${RTTS:-0 100}"; REPEAT="${REPEAT:-1}"; TAG="${TAG:-m}"
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-i686 \
  cargo build -q --release -p csrs-host --bin csrs-server --target i686-unknown-linux-gnu
"$ROOT/scripts/cargo.sh" build -q --release -p csrs-host -p csrs-capture --bin csrs-probe --bin csrs-capture
BIN="$ROOT/private/s6d/lag-bin-$TAG"
mkdir -p "$BIN"
cp "$ROOT/target/i686-unknown-linux-gnu/release/csrs-server" "$ROOT/target/release/csrs-probe" "$ROOT/target/release/csrs-capture" "$BIN/"
export SKIP_BUILD=1 SERVER_BIN="$BIN/csrs-server" PROBE="$BIN/csrs-probe" CAPTURE="$BIN/csrs-capture"
for n in $(seq 1 "$REPEAT"); do
  for rtt in $RTTS; do
    for unlag in 1 0; do
      for server in c rust; do
        run="lag-$TAG-$server-$rtt-u$unlag-$n"
        [ -e "$ROOT/private/s6d/$run" ] && { echo "skip $run: exists"; continue; }
        echo "== $run $(date +%H:%M:%S)"
        SERVER=$server RTT=$rtt UNLAG=$unlag "$ROOT/e2e/s4r/lag-combat.sh" "$run" > "$ROOT/private/s6d/$run.log" 2>&1 || echo "$run: exit $?"
      done
    done
  done
done
