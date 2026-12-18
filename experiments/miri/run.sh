#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs `cargo miri test` on the game-interface spike (its C-style adapter holds all the unsafe code of the study's
# interface work) and on crates/csrs-gamedll (S4 task 6b: the C-layout edict store, the engine function table and
# the boundary test with a C-shaped stand-in library; the test against the real library is i686-only and does not
# run here), offline, in the csrs-miri image (built here if missing, which needs the network once). Then runs the
# kept regression case (tests/miri_regression.rs, ignored natively) and requires Miri to report undefined behaviour
# there: the check fails if the old pattern stops being caught.
#   experiments/miri/run.sh [extra cargo miri test arguments]
# MIRIFLAGS can be set from outside for the spike (default: Stacked Borrows; MIRIFLAGS=-Zmiri-tree-borrows for Tree
# Borrows, where the 5a case is shown but not required); csrs-gamedll always runs under both models.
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
# csrs-gamedll (task 6b-R): the nested-callback design must be sound under both aliasing models, so it runs under
# Stacked Borrows and under Tree Borrows every time (each with strict provenance), plus MIRIFLAGS when set. Covers the
# unit tests, the stand-in (tests/boundary.rs: nested OnFree and SetAbsBox chains, the poisoned panic), the review's
# probes (tests/probes.rs, P1-P6), the dual-store scenario (tests/dual_store.rs, short under Miri) and the CmdStart
# buffer probe (tests/cmd_buffer.rs, S4-R R5: every byte of the usercmd_t is read).
gamedll() {
  echo "== crates/csrs-gamedll, MIRIFLAGS='$1'"
  docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
    -e CARGO_HOME=/src/target/.cargo-home -e MIRIFLAGS="$1" -v "$ROOT:/src" -w /src csrs-miri \
    sh -c 'cargo +$MIRI_NIGHTLY miri test -p csrs-gamedll --target-dir target/miri-gamedll'
}
gamedll "-Zmiri-strict-provenance"
gamedll "-Zmiri-strict-provenance -Zmiri-tree-borrows"
[ -n "${MIRIFLAGS:-}" ] && gamedll "$MIRIFLAGS"
# The 5a case breaks Stacked Borrows (the `&mut` retag invalidates a pointer derived from `&Store`). Tree Borrows
# accepts it, since the published pointer only reads the store struct, which nothing writes [inferred from the
# two models], so the report is required only under Stacked Borrows.
case "${MIRIFLAGS:-}" in
  *tree-borrows*)
    echo "== the kept 5a aliasing case (Tree Borrows: shown, not required)"
    if run --test miri_regression -- --ignored >/dev/null 2>&1; then echo "regression: Tree Borrows accepts it, as expected"
    else echo "regression: Tree Borrows reports it too"; fi
    exit 0 ;;
esac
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
