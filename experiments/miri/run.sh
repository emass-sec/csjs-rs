#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs `cargo miri test` on the game-interface spike (its C-style adapter holds all the unsafe code of the study's
# interface work), offline, in the csrs-miri image (built here if missing, which needs the network once). Then runs
# the kept regression case (tests/miri_regression.rs, ignored natively) and requires Miri to report undefined
# behaviour there: the check fails if the old pattern stops being caught.
#   experiments/miri/run.sh [extra cargo miri test arguments]
# MIRIFLAGS can be set from outside (default: Stacked Borrows; MIRIFLAGS=-Zmiri-tree-borrows for Tree Borrows).
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
docker image inspect csrs-miri >/dev/null 2>&1 || docker build -t csrs-miri "$ROOT/experiments/miri"
E=experiments/game-interface-spike
run() {
  docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
    -e CARGO_HOME=/src/target/.cargo-home -e MIRIFLAGS="${MIRIFLAGS:-}" -v "$ROOT:/src" -w /src csrs-miri \
    sh -c "cargo +\$MIRI_NIGHTLY miri test --manifest-path $E/Cargo.toml --target-dir $E/target/miri $*"
}
run "$@"
echo "== the kept 5a aliasing case: Miri must report undefined behaviour"
if out=$(run --test miri_regression -- --ignored 2>&1); then
  echo "$out" | tail -5
  echo "regression: Miri did NOT report the 5a aliasing bug" >&2
  exit 1
fi
if echo "$out" | grep -q "Undefined Behavior"; then
  echo "regression: Miri reports it: $(echo "$out" | grep -m1 "Undefined Behavior" | cut -c1-160)"
else
  echo "$out" | tail -20
  echo "regression: the case failed, but not with an undefined-behaviour report" >&2
  exit 1
fi
