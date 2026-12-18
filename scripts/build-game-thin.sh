#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds crates/csrs-game-thin for i686 Linux (the engine is 32-bit) after running its tests and
# csrs-abi's (whose generated layout assertions only compile on 32-bit targets) on i686. Offline,
# as the host user, in the local csrs-rust-i686 image (see scripts/build-spy.sh).
# Output: target/i686-unknown-linux-gnu/release/libcsrs_game_thin.so, mounted as the engine's
# cs_server.so by e2e/s1/run.sh.
set -e
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
docker image inspect csrs-rust-i686 >/dev/null 2>&1 || docker build -q -t csrs-rust-i686 -f "$ROOT/crates/csrs-spy/build-image.Dockerfile" "$ROOT/crates/csrs-spy"
docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
  -e CARGO_HOME=/src/target/.cargo-home -v "$ROOT:/src" -w /src csrs-rust-i686 sh -c '
  set -e
  cargo test -q -p csrs-abi -p csrs-game-thin --target i686-unknown-linux-gnu
  cargo build -q --release -p csrs-game-thin --target i686-unknown-linux-gnu'
ls -l "$ROOT/target/i686-unknown-linux-gnu/release/libcsrs_game_thin.so"
