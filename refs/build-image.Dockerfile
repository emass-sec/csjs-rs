# SPDX-License-Identifier: GPL-3.0-or-later
# Local build image for the reference builds (refs/README.md). Same base and packages as the
# build-base stage of the fork's server/Dockerfile (~/code/csjs, lines 3-7), so the x87 control build
# can be compared byte for byte with the server image's cs_server.so. The package archive is pinned
# to snapshot.debian.org at SNAPSHOT (the day the server image was built), because the live bookworm
# archive no longer resolves this package set. Built by scripts/build-ref.sh; never pushed.
FROM debian:bookworm-slim
ARG SNAPSHOT=20261128T000000Z
RUN rm -f /etc/apt/sources.list.d/debian.sources \
    && printf '%s\n' \
      "deb [check-valid-until=no] http://snapshot.debian.org/archive/debian/$SNAPSHOT bookworm main" \
      "deb [check-valid-until=no] http://snapshot.debian.org/archive/debian/$SNAPSHOT bookworm-updates main" \
      "deb [check-valid-until=no] http://snapshot.debian.org/archive/debian-security/$SNAPSHOT bookworm-security main" \
      > /etc/apt/sources.list \
    && dpkg --add-architecture i386 \
    && apt-get -o Acquire::Retries=5 update \
    && apt-get install -y --no-install-recommends --allow-downgrades build-essential ca-certificates cmake g++-multilib git libwebsockets-dev:i386 ninja-build pkg-config python3 \
    && rm -rf /var/lib/apt/lists/*
