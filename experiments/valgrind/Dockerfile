# SPDX-License-Identifier: GPL-3.0-or-later
# Valgrind memcheck for the real-library runs of csrs-gamedll (task 6b-R; review section 9, item 7): the workspace's
# pinned stable base (the digest experiments/miri and fuzz pin), the i686 target and 32-bit C library, and Debian's
# valgrind at one pinned version. Disposable: built once with the network, then run offline.
#   docker build -t csrs-valgrind experiments/valgrind
FROM rust:1-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94
ARG VALGRIND=1:3.19.0-1
RUN dpkg --add-architecture i386 \
 && apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends gcc-multilib "valgrind=$VALGRIND" libc6-dbg:i386 \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add i686-unknown-linux-gnu \
 && dpkg-query -W -f '${Package}:${Architecture} ${Version}\n' valgrind gcc-multilib libc6:i386 libc6-dbg:i386 > /opt/package-versions.txt \
 && rustc -V >> /opt/package-versions.txt \
 && chmod -R a+rX /usr/local/rustup /usr/local/cargo
