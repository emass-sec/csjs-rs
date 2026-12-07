# SPDX-License-Identifier: GPL-3.0-or-later
# Local build image for the i686 spy: rust:1-bookworm plus the 32-bit C toolchain and Rust target.
# Built by scripts/build-spy.sh; never pushed.
FROM rust:1-bookworm
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends gcc-multilib && rm -rf /var/lib/apt/lists/* \
 && rustup target add i686-unknown-linux-gnu
