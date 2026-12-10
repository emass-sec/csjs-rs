#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Line coverage of the protocol crates by each fuzz target's corpus (S3 task 7): replays the corpus through
# an instrumented build (`cargo fuzz coverage`, which builds in fuzz/target/) and prints llvm-cov's line
# counts per file under crates/. Run inside the csrs-fuzz image from fuzz/:
#   docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home-fuzz \
#     -e CARGO_TARGET_DIR=/src/target/fuzz -v "$PWD:/src" -w /src/fuzz csrs-fuzz sh coverage.sh [targets...]
set -e
BIN=$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin
T=${*:-lzss netchan delta_lst delta_fields msg_svc msg_clc signon_oob signon_state combined}
for t in $T; do
  cargo fuzz coverage "$t" >/dev/null 2>&1
  echo "== $t"
  "$BIN/llvm-cov" report "target/x86_64-unknown-linux-gnu/coverage/x86_64-unknown-linux-gnu/release/$t" \
    -instr-profile="coverage/$t/coverage.profdata" -ignore-filename-regex='(\.cargo|rustc|/fuzz/|csrs-capture)' \
    | awk '$1 ~ /csrs-[a-z]+\/src\/.*\.rs$/ { sub(/^.*crates\//, "", $1); printf "%-28s lines %5d  missed %5d  line cover %s\n", $1, $8, $9, $10 }'
done
