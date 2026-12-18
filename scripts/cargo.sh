#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs cargo in a throwaway rust:1-bookworm container as the host user, so no
# root-owned files appear. Offline by default; NET=1 allows crates.io (cargo fetch).
# Usage: scripts/cargo.sh test   |   NET=1 scripts/cargo.sh fetch
# Extra mounts: MOUNT="src=/abs/path,dst=/data,readonly" (optional). Extra environment: ENV="NAME=value" (optional).
set -e
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NETWORK="--network none -e CARGO_NET_OFFLINE=true"
[ "${NET:-0}" = 1 ] && NETWORK=""
EXTRA=""; [ -n "$MOUNT" ] && EXTRA="--mount type=bind,$MOUNT"
[ -n "$ENV" ] && EXTRA="$EXTRA -e $ENV"
# shellcheck disable=SC2086
exec docker run --rm $NETWORK $EXTRA -u "$(id -u):$(id -g)" -e HOME=/tmp \
  -e CARGO_HOME=/src/target/.cargo-home \
  -v "$ROOT:/src" -w /src rust:1-bookworm cargo "$@"
