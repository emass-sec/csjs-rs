#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# csrs-world natively (x86_64) and as wasm32-unknown-unknown under Node, on every BSP under $GAME_DATA; offline, game
# data read-only. Output: out/native.tsv, out/wasm.tsv (gitignored; digests and map names only).
set -eu
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
mkdir -p "$HERE/out"
E=experiments/world-wasm
"$ROOT/scripts/cargo.sh" build -q --release --manifest-path $E/Cargo.toml --target-dir $E/target --bin native
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-wasm \
  cargo build -q --release --manifest-path $E/Cargo.toml --target-dir $E/target --lib --target wasm32-unknown-unknown
LIST='find valve cstrike -type f -name "*.bsp" | sort'
docker run --rm --network none -u "$(id -u):$(id -g)" --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
  -v "$HERE:/x:ro" -w /data rust:1-bookworm sh -c "$LIST | xargs /x/target/release/native" > "$HERE/out/native.tsv"
docker run --rm --network none -u "$(id -u):$(id -g)" --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
  -v "$HERE:/x:ro" -w /data csrs-emsdk-rust sh -c "$LIST | xargs node /x/digest.mjs /x/target/wasm32-unknown-unknown/release/world_wasm.wasm" \
  > "$HERE/out/wasm.tsv"
echo "maps: $(wc -l < "$HERE/out/native.tsv") native, $(wc -l < "$HERE/out/wasm.tsv") wasm"
if cut -f1,2 "$HERE/out/native.tsv" | diff - "$HERE/out/wasm.tsv" > /dev/null; then echo "digests: all equal"; else echo "digests: DIFFERENT"; exit 1; fi
