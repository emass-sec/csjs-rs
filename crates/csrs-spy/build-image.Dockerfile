# SPDX-License-Identifier: GPL-3.0-or-later
# Local build image for the i686 crates: rust:1-bookworm (Rust 1.100.0 when built) plus the 32-bit C toolchain,
# the i686 Rust target and clippy (added 2026-12-08, D18; an existing image gets clippy from scripts/clippy.sh).
# Built by scripts/build-spy.sh; never pushed.
FROM rust:1-bookworm
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends gcc-multilib && rm -rf /var/lib/apt/lists/* \
 && rustup target add i686-unknown-linux-gnu && rustup component add clippy
