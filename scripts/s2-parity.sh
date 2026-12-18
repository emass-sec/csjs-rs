#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S2 parity run: builds csrs-pmove-dll (i686) and pm-replay with it for Emscripten, then replays
# the coverage recordings through both and checks the S2 exit criteria (docs/s2-results.md):
# - the primary strict reference (sse2full-cov-*: SSE2 library and SSE2 engine): every call exact;
# - every other recording: the per-call report equals the SSE2 C library's (target/refs), so
#   against x87 only the known divergences of docs/pmove-format.md remain;
# - the wasm build's per-call report equals the native one on every recording.
# Needs the recordings (e2e/s05/out, private), the SSE2 reference (scripts/build-ref.sh regamedll sse2)
# and pm-replay (scripts/build-spy.sh). Reports go to target/s2/parity/ (they quote texture names).
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"; cd "$ROOT"
OUT=target/s2/parity; mkdir -p "$OUT"
REC=e2e/s05/out; CREF=target/refs/regamedll-sse2/cs_server.so
SO=target/i686-unknown-linux-gnu/release/libcsrs_pmove_dll.so
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-i686 \
  cargo build -q --release -p csrs-pmove-dll --target i686-unknown-linux-gnu
scripts/build-pmove-wasm.sh >/dev/null
fail=0
for s in basics ladders oilrig shallow-water; do
  for d in sse2full-cov sse2-cov cov; do
    n="$d-$s"; st="$REC/$n/pmove-v2.bin"
    [ -f "$st" ] || { echo "$n: missing recording"; fail=1; continue; }
    rc=0; scripts/pm-replay.sh "$SO" "$st" "$OUT/rust-$n" >/dev/null 2>&1 || rc=$?
    RUST=1 scripts/pm-replay-wasm.sh "$st" "$OUT/wasm-$n" >/dev/null 2>&1 || true
    line="$(grep -m1 -E '^[0-9]+ calls' "$OUT/rust-$n.md" 2>/dev/null || awk -F'\t' 'NR>1{c[$5]++} END{printf "%d exact, %d numeric, %d logic", c["Exact"], c["Numeric"], c["Logic"]}' "$OUT/rust-$n.tsv")"
    wasm=same; cmp -s "$OUT/rust-$n.tsv" "$OUT/wasm-$n.tsv" || { wasm=DIFFERENT; fail=1; }
    if [ "$d" = sse2full-cov ]; then
      [ "$rc" = 0 ] && v="strict pass" || { v="STRICT FAIL"; fail=1; }
    else
      scripts/pm-replay.sh "$CREF" "$st" "$OUT/csse2-$n" >/dev/null 2>&1 || true
      cmp -s "$OUT/rust-$n.tsv" "$OUT/csse2-$n.tsv" && v="= SSE2 C" || { v="DIFFERS FROM SSE2 C"; fail=1; }
      v="$v; paths differing: $(awk -F'\t' '$5=="Logic"{printf "%s ", $1}' "$OUT/rust-$n.tsv")"
    fi
    echo "$n: $line | $v | wasm $wasm"
  done
done
exit $fail
