#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds crates/csrs-spy for i686 Linux (the engine and ReGameDLL are 32-bit). The build image
# (csrs-rust-i686, local only) is created on first use; the build runs offline as the host user.
# Output: target/i686-unknown-linux-gnu/release/libcsrs_spy.so
set -e
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
docker image inspect csrs-rust-i686 >/dev/null 2>&1 || docker build -q -t csrs-rust-i686 -f "$ROOT/crates/csrs-spy/build-image.Dockerfile" "$ROOT/crates/csrs-spy"
docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
  -e CARGO_HOME=/src/target/.cargo-home -v "$ROOT:/src" -w /src csrs-rust-i686 \
  cargo build --release -p csrs-spy --target i686-unknown-linux-gnu "$@"
