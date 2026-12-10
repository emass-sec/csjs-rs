# SPDX-License-Identifier: GPL-3.0-or-later
# The fuzzing image (S3 task 7): the workspace's stable base, plus a pinned nightly and cargo-fuzz.
# Only fuzzing needs nightly; the workspace builds and tests on stable (scripts/cargo.sh).
#   docker build -t csrs-fuzz -f fuzz/Dockerfile fuzz
FROM rust:1-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94
ARG NIGHTLY=nightly-2026-12-08
ARG CARGO_FUZZ=0.13.2
RUN rustup toolchain install $NIGHTLY --profile minimal --component llvm-tools-preview \
 && cargo +$NIGHTLY install cargo-fuzz --version $CARGO_FUZZ --locked \
 && rm -rf /usr/local/cargo/registry \
 && chmod -R a+rX /usr/local/rustup /usr/local/cargo
ENV RUSTUP_TOOLCHAIN=$NIGHTLY
