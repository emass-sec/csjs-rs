#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the stub for i686 Linux inside the rust:1-bookworm image. The apt and
# rustup installs happen inside the throwaway container only.
set -e
docker run --rm -v "$PWD":/w -w /w -e CARGO_TARGET_DIR=/w/target rust:1-bookworm sh -c '
  apt-get update -qq >/dev/null && apt-get install -y -qq gcc-multilib >/dev/null &&
  rustup target add i686-unknown-linux-gnu >/dev/null 2>&1 &&
  cargo build -q --release --target i686-unknown-linux-gnu &&
  file target/i686-unknown-linux-gnu/release/librust_gamedll_stub.so 2>/dev/null || true'
