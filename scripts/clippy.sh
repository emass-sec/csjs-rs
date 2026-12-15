#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs clippy over the workspace in the csrs-rust-i686 image (Rust 1.100.0, clippy 0.1.100), offline and as
# the host user: every crate for the host target, then the 32-bit crates (the ones loaded by the engine)
# for i686-unknown-linux-gnu, then the fuzz targets. Warnings are errors. If the local image predates
# clippy (D18), one layer with `rustup component add clippy` is added first; that step needs the network.
#   scripts/clippy.sh            # whole workspace
#   scripts/clippy.sh -p NAME    # one package, host target only
set -e
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMG=csrs-rust-i686
docker image inspect $IMG >/dev/null 2>&1 || docker build -q -t $IMG -f "$ROOT/crates/csrs-spy/build-image.Dockerfile" "$ROOT/crates/csrs-spy"
if ! docker run --rm $IMG cargo clippy -V >/dev/null 2>&1; then
  printf 'FROM %s\nRUN rustup component add clippy\n' $IMG | docker build -q -t $IMG -
fi
run() { docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
  -e CARGO_HOME=/src/target/.cargo-home -v "$ROOT:/src" -w /src $IMG "$@"; }
if [ $# -gt 0 ]; then
  run cargo clippy -q --all-targets "$@" -- -D warnings
  exit
fi
echo "== host target, workspace"
run cargo clippy -q --workspace --all-targets -- -D warnings
echo "== i686: csrs-abi, csrs-pmove, csrs-pmove-dll, csrs-game-thin, csrs-spy, csrs-gamedll, csrs-fs-stdio, csrs-host"
# csrs-host: csrs-server's `--game library` code is compiled for i686 only.
run cargo clippy -q --target i686-unknown-linux-gnu -p csrs-abi -p csrs-pmove -p csrs-pmove-dll -p csrs-game-thin \
  -p csrs-spy -p csrs-gamedll -p csrs-fs-stdio -p csrs-host --all-targets -- -D warnings
# The fuzz targets (fuzz/, a workspace of their own, S3 task 7): checked on stable too, since clippy does not
# link; their dependencies come from `NET=1 scripts/fuzz.sh fetch`.
if [ -d "$ROOT/target/.cargo-home-fuzz" ]; then
  echo "== fuzz targets"
  docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
    -e CARGO_HOME=/src/target/.cargo-home-fuzz -e CARGO_TARGET_DIR=/src/target/fuzz-clippy -v "$ROOT:/src" -w /src/fuzz $IMG \
    cargo clippy -q --workspace --all-targets -- -D warnings
fi
echo "clippy: clean"
