#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R8 (D39): e2e/s4/head-aim.sh (WEAPON=m4a1) on three server setups, each with the probes as they were (Nagle on
# their sockets) and with TCP_NODELAY (`--nodelay`), every probe timing WebSocket pings (`--ping`):
#   c           the C reference, the game library behind the spy (SPY=1: call log with the view, animation and bones);
#   rust        the Rust server, writes sent at once (ANIMTRACE=1: the same records);
#   rust-defer  the Rust server holding its writes until the next frame begins, as C's listener does (DEFER_SEND=1,
#               experimental).
# Binaries are built once and copied, so code edited meanwhile does not change later runs; the spy is built first.
# Usage: GAME_DATA=<root> [REPEAT=3] [TAG=a] [SETUPS="c rust rust-defer"] [PROBES="nagle nodelay"] e2e/s4r/r8-matrix.sh
# Runs: private/s6d/r8-<TAG>-<setup>-<probe>-<n>/. Analysis: GAME_DATA=… e2e/s4r/r8-timing.py private/s6d/r8-<TAG>-*
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
REPEAT="${REPEAT:-3}"; TAG="${TAG:-a}"; SETUPS="${SETUPS:-c rust rust-defer}"; PROBES="${PROBES:-nagle nodelay}"
"$ROOT/scripts/build-spy.sh" -q
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-i686 \
  cargo build -q --release -p csrs-host --bin csrs-server --target i686-unknown-linux-gnu
"$ROOT/scripts/cargo.sh" build -q --release -p csrs-host -p csrs-capture --bin csrs-probe --bin csrs-capture
BIN="$ROOT/private/s6d/r8-bin-$TAG"
mkdir -p "$BIN"
cp "$ROOT/target/i686-unknown-linux-gnu/release/csrs-server" "$ROOT/target/release/csrs-probe" "$ROOT/target/release/csrs-capture" "$BIN/"
export SKIP_BUILD=1 SERVER_BIN="$BIN/csrs-server" PROBE="$BIN/csrs-probe" CAPTURE="$BIN/csrs-capture" WEAPON=m4a1
for n in $(seq 1 "$REPEAT"); do
  for probe in $PROBES; do
    for setup in $SETUPS; do
      run="r8-$TAG-$setup-$probe-$n"
      [ -e "$ROOT/private/s6d/$run" ] && { echo "skip $run: exists"; continue; }
      case $probe in nagle) pa="--ping" ;; nodelay) pa="--nodelay --ping" ;; *) echo "probe: nagle or nodelay" >&2; exit 2 ;; esac
      case $setup in
        c) env="SERVER=c SPY=1" ;;
        rust) env="SERVER=rust ANIMTRACE=1" ;;
        rust-defer) env="SERVER=rust ANIMTRACE=1 DEFER_SEND=1" ;;
        *) echo "setup: c, rust or rust-defer" >&2; exit 2 ;;
      esac
      echo "== $run $(date +%H:%M:%S)"
      # shellcheck disable=SC2086 # env is a list of assignments
      env $env PROBE_ARGS="$pa" "$ROOT/e2e/s4/head-aim.sh" "$run" > "$ROOT/private/s6d/$run.log" 2>&1 || echo "$run: exit $?"
    done
  done
done
