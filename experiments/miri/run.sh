#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs `cargo miri test` on the game-interface spike (its C-style adapter holds all the unsafe code of the study's
# interface work), offline, in the csrs-miri image (built here if missing, which needs the network once).
#   experiments/miri/run.sh [extra cargo miri test arguments]
# MIRIFLAGS can be set from outside (default: Stacked Borrows; MIRIFLAGS=-Zmiri-tree-borrows for Tree Borrows).
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
docker image inspect csrs-miri >/dev/null 2>&1 || docker build -t csrs-miri "$ROOT/experiments/miri"
E=experiments/game-interface-spike
exec docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
  -e CARGO_HOME=/src/target/.cargo-home -e MIRIFLAGS="${MIRIFLAGS:-}" -v "$ROOT:/src" -w /src csrs-miri \
  sh -c "cargo +\$MIRI_NIGHTLY miri test --manifest-path $E/Cargo.toml --target-dir $E/target/miri $*"
