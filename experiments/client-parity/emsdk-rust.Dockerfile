# SPDX-License-Identifier: GPL-3.0-or-later
# Local image for the wasm client-parity replay: the client's Emscripten (4.0.23, pinned by digest,
# game/client/Dockerfile) plus Rust 1.100.0 (the version of the other build images) with the
# wasm32-unknown-emscripten target. Built once by build-wasm.sh (network); never pushed.
FROM emscripten/emsdk:4.0.23@sha256:86537645c51e44899812d29820ee3b64b96c321ebb2aba4416a04ceeb1bcde62
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal --default-toolchain 1.100.0 \
      --target wasm32-unknown-emscripten \
 && chmod -R a+rX /opt/rustup /opt/cargo && rustc --version
