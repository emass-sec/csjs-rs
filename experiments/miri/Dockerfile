# SPDX-License-Identifier: GPL-3.0-or-later
# Miri for the S4 task 5b boundary checks: the workspace's stable base (the digest fuzz/Dockerfile pins) plus one
# pinned nightly with the miri and rust-src components, and Miri's sysroot built at image build time, so test runs
# are offline. The workspace itself stays on stable Rust; only `cargo +$NIGHTLY miri ...` uses this toolchain.
#   docker build -t csrs-miri experiments/miri
FROM rust:1-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94
ARG NIGHTLY=nightly-2026-12-08
ENV MIRI_SYSROOT=/opt/miri-sysroot MIRI_NIGHTLY=$NIGHTLY
RUN rustup toolchain install "$NIGHTLY" --profile minimal --component miri,rust-src \
 && cargo "+$NIGHTLY" miri setup \
 && rm -rf /usr/local/cargo/registry \
 && chmod -R a+rX /opt/miri-sysroot /usr/local/rustup /usr/local/cargo
