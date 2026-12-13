# SPDX-License-Identifier: GPL-3.0-or-later
# Miri for i686-unknown-linux-gnu (task 6b-R; review section 9, item 6): the same pinned base and nightly as
# ./Dockerfile, with Miri's sysroot built for the 32-bit target at image build time, so csrs-gamedll's tests run on the
# real i386 layouts and with 32-bit string_t offsets (no 64-bit reach workaround). Disposable; built once with the
# network, then run offline.
#   docker build -t csrs-miri-i686 -f experiments/miri/i686.Dockerfile experiments/miri
FROM rust:1-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94
ARG NIGHTLY=nightly-2026-12-08
ENV MIRI_SYSROOT=/opt/miri-sysroot-i686 MIRI_NIGHTLY=$NIGHTLY
RUN rustup toolchain install "$NIGHTLY" --profile minimal --component miri,rust-src \
 && cargo "+$NIGHTLY" miri setup --target i686-unknown-linux-gnu \
 && rm -rf /usr/local/cargo/registry \
 && chmod -R a+rX /opt/miri-sysroot-i686 /usr/local/rustup /usr/local/cargo
