#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Regenerates crates/csrs-abi/src/layout.rs: clang dumps the record layouts of the engine's own
# interface headers (read-only mount of ENGINE, default ~/code/csjs/game/engine) for i386 and
# wasm32, and gen.py turns them into compile-time assertions for every field the Rust structs
# share with C. clang, i386 libc headers and wasi-libc are installed inside the throwaway
# container only (the method of experiments/abi-layout). The two dumps and the constants are
# written to target/abi-layout/ (gitignored) for inspection.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../../.." && pwd)"
ENGINE="${ENGINE:-$HOME/code/csjs/game/engine}"
OUT="$ROOT/target/abi-layout"; mkdir -p "$OUT"
python3 -I "$HERE/gen.py" consts "$ROOT/crates/csrs-abi/src" > "$OUT/consts_check.c"
docker run --rm -u 0 -v "$HERE":/w:ro -v "$ENGINE":/e:ro -v "$OUT":/out -w /tmp rust:1-bookworm sh -c '
  apt-get update -qq >/dev/null && apt-get install -y -qq clang libc6-dev-i386 wasi-libc >/dev/null 2>&1
  INC="-I/e/common -I/e/engine -I/e/pm_shared -I/e/public -I/e/engine/common -I/e/3rdparty/library_suffix/include"
  for t in i386-linux-gnu wasm32-wasi; do
    extra="-m32"; [ "$t" = wasm32-wasi ] && extra="-nostdinc -isystem $(clang -print-resource-dir)/include -isystem /usr/include/wasm32-wasi"
    clang --target=$t $extra $INC -w -fsyntax-only -Xclang -fdump-record-layouts -Xclang -fdump-record-layouts-complete /w/layout.c > /out/$t.dump
    clang --target=$t $extra $INC -w -S -emit-llvm -o /out/$t.ll /w/layout.c
  done
  for t in i386-linux-gnu wasm32-wasi; do
    extra="-m32"; [ "$t" = wasm32-wasi ] && extra="-nostdinc -isystem $(clang -print-resource-dir)/include -isystem /usr/include/wasm32-wasi"
    { cat /w/layout.c; cat /out/consts_check.c; } > /tmp/c.c
    clang --target=$t $extra $INC -I/w -w -fsyntax-only /tmp/c.c || { echo "constants differ from the headers ($t)" >&2; exit 1; }
  done
  echo "constants: $(grep -c _Static_assert /out/consts_check.c) checked against the headers on i386 and wasm32"
  chown -R '"$(id -u):$(id -g)"' /out'
python3 -I "$HERE/gen.py" layout "$OUT" "$ROOT/crates/csrs-abi/src" > "$ROOT/crates/csrs-abi/src/layout.rs"
echo "wrote crates/csrs-abi/src/layout.rs"
