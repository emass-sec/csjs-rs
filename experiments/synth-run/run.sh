#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The synthetic game's scenario on de_nuke, natively on x86_64 and i686 and as wasm32-unknown-unknown under Node,
# offline, game data read-only. Output: out/{x86_64,i686,wasm32}.tsv (gitignored; hashes and counts only).
set -eu
: "${GAME_DATA:?set GAME_DATA to your game-data directory}"
TICKS="${TICKS:-3000}"; SEED="${SEED:-7}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
E=experiments/synth-run
mkdir -p "$HERE/out"
DOCKER="docker run --rm --network none -u $(id -u):$(id -g) -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home -e CARGO_NET_OFFLINE=true -v $ROOT:/src -w /src"
$DOCKER rust:1-bookworm cargo build -q --release --manifest-path $E/Cargo.toml --target-dir $E/target --bin native
$DOCKER csrs-rust-i686 cargo build -q --release --manifest-path $E/Cargo.toml --target-dir $E/target --bin native --target i686-unknown-linux-gnu
$DOCKER csrs-rust-wasm cargo build -q --release --manifest-path $E/Cargo.toml --target-dir $E/target --lib --target wasm32-unknown-unknown
RUN="docker run --rm --network none -u $(id -u):$(id -g) --mount type=bind,src=$GAME_DATA,dst=/data,readonly -v $HERE:/x:ro"
ARGS="/data/cstrike/maps/de_nuke.bsp /data/cstrike/sound/materials.txt $TICKS $SEED"
$RUN rust:1-bookworm /x/target/release/native $ARGS > "$HERE/out/x86_64.tsv"
$RUN csrs-rust-i686 /x/target/i686-unknown-linux-gnu/release/native $ARGS > "$HERE/out/i686.tsv"
$RUN csrs-emsdk-rust node /x/run.mjs /x/target/wasm32-unknown-unknown/release/synth_run.wasm $ARGS > "$HERE/out/wasm32.tsv"
for t in i686 wasm32; do
  if cmp -s "$HERE/out/x86_64.tsv" "$HERE/out/$t.tsv"; then echo "$t: equal to x86_64 ($(grep -c '^[0-9]' "$HERE/out/$t.tsv") tick hashes)"; else echo "$t: DIFFERENT"; diff "$HERE/out/x86_64.tsv" "$HERE/out/$t.tsv" | head -5; exit 1; fi
done
grep '^summary' "$HERE/out/x86_64.tsv"
