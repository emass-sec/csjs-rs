#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Valgrind memcheck on the real-library tests of csrs-gamedll (M1, the two-map test and, since task 6c, the level
# changes against C), in the csrs-valgrind image, offline, as the host user. Same inputs as scripts/gamedll-m1.sh
# (CSRS_GAMEDLL, GAME_DATA, CSRS_CALLLOG, CSRS_LEVELS_LOG, each log with its seed.txt). Logs go to
# target/valgrind/<test>.log; the summary separates errors whose first own frame is in the game library (upstream)
# from errors with a frame in the adapter or the engine (ours). Leaks: full records of definitely lost blocks.
#   GAME_DATA=... experiments/valgrind/run.sh [map_load] [two_maps] [level_changes] [client_move]   # default: the first three
#   (client_move compares strictly, so give it the SSE2 build: CSRS_GAMEDLL=target/refs/regamedll-sse2/cs_server.so)
#   S4-R A3, a real bot session: BOT_DATA=private/s9/game-zbot CSRS_GAMEDLL=target/refs/regamedll-sse2/cs_server.so \
#     GAME_DATA=... experiments/valgrind/run.sh bots      (the zBot profile mounted as CSRS_BOT_DATA; csrs-fs-stdio built)
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
LIB="${CSRS_GAMEDLL:-$ROOT/target/refs/regamedll-x87/cs_server.so}"
LOG="${CSRS_CALLLOG:-$ROOT/e2e/s05/out/calllog-dust2-v3/calllog.jsonl}"
LEVELS="${CSRS_LEVELS_LOG:-$ROOT/e2e/s05/out/calllog-levels-v1/calllog.jsonl}"
DATA="${GAME_DATA:-}"
BOTS="${BOT_DATA:-}"
TESTS="${*:-map_load two_maps level_changes}"
[ -f "$LIB" ] && [ -f "$LOG" ] && [ -f "$LEVELS" ] && [ -n "$DATA" ] && [ -d "$DATA/cstrike/maps" ] || { echo "inputs missing (see scripts/gamedll-m1.sh)" >&2; exit 1; }
docker image inspect csrs-valgrind >/dev/null 2>&1 || docker build -t csrs-valgrind "$ROOT/experiments/valgrind"
mkdir -p "$ROOT/target/valgrind"
if [ -n "$BOTS" ]; then
  [ -f "$BOTS/game_init.cfg" ] || { echo "no profile at $BOTS (configs/README.md)" >&2; exit 1; }
  docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home -e CARGO_NET_OFFLINE=true \
    -v "$ROOT:/src" -w /src csrs-rust-i686 cargo build -q --release --target i686-unknown-linux-gnu -p csrs-fs-stdio
fi
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -e CSRS_REQUIRE_INPUTS=1 -e TESTS="$TESTS" -e MALLOC_PERTURB_="${MALLOC_PERTURB_:-255}" \
  -e CSRS_GAMEDLL=/in/cs_server.so -e CSRS_CALLLOG="/in/ref/$(basename "$LOG")" -e GAME_DATA=/data \
  -e CSRS_LEVELS_LOG="/in/levels/$(basename "$LEVELS")" \
  -e CSRS_FS_STDIO=/src/target/i686-unknown-linux-gnu/release/libcsrs_fs_stdio.so \
  ${BOTS:+-e CSRS_BOT_DATA=/bots --mount type=bind,src=$BOTS,dst=/bots,readonly} \
  --mount "type=bind,src=$LIB,dst=/in/cs_server.so,readonly" --mount "type=bind,src=$(dirname "$LOG"),dst=/in/ref,readonly" \
  --mount "type=bind,src=$(dirname "$LEVELS"),dst=/in/levels,readonly" \
  --mount "type=bind,src=$DATA,dst=/data,readonly" -v "$ROOT:/src" -w /src csrs-valgrind sh -c '
set -eu
cat /opt/package-versions.txt
for t in $TESTS; do
  exe=$(cargo test -q -p csrs-gamedll --target i686-unknown-linux-gnu --target-dir target/valgrind/build --test $t --no-run 2>&1 | sed -n "s/.*Executable.*(\(.*\)).*/\1/p" | tail -1)
  [ -n "$exe" ] || exe=$(ls -t target/valgrind/build/i686-unknown-linux-gnu/debug/deps/$t-* target/valgrind/build/i686-unknown-linux-gnu/debug/build/csrs-gamedll/*/out/$t-* 2>/dev/null | grep -v "\.d$" | head -1)
  echo "== $t: $exe"
  valgrind --tool=memcheck --error-exitcode=0 --track-origins=yes --num-callers=40 --error-limit=no --leak-check=full --show-leak-kinds=definite \
    --log-file=target/valgrind/$t.log "$exe" --nocapture --test-threads=1 > target/valgrind/$t.out 2>&1 || echo "$t: exit $?"
  grep -E "test result|ERROR SUMMARY|definitely lost|indirectly lost" target/valgrind/$t.out target/valgrind/$t.log || true
done'
