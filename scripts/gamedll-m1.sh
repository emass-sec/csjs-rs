#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 task 6b-R: the real-library checks of csrs-gamedll, on i686 in the csrs-rust-i686 image, offline, as the host
# user. Fails when an input is missing (review M3: the tests used to pass silently without them).
#   CSRS_GAMEDLL  ReGameDLL's cs_server.so (default target/refs/regamedll-x87/cs_server.so, scripts/build-ref.sh)
#   CSRS_GAMEDLL_SSE2  its SSE2 build, the strict movement reference (D14; default target/refs/regamedll-sse2/...)
#   GAME_DATA     the game data root, with cstrike/ and valve/ (required; never committed)
#   CSRS_CALLLOG  the C reference call log (default e2e/s05/out/calllog-dust2-v3/calllog.jsonl)
#   CSRS_LEVELS_LOG  the C level-change reference (default e2e/s05/out/calllog-levels-v1/calllog.jsonl)
#   BOT_DATA      the zBot profile folder (default private/s9/game-zbot: configs/README.md; never committed)
#   HOSTAGE_DATA  the improved-hostage profile folder (default private/s9/game-hostage-ai)
#   BOTHOST_DATA  bots and improved hostages together (default private/s9/game-zbot-hostages)
#   ZBOT_REFS     the C zBot and hostage reference sessions (default private/s9/zbot-ref: e2e/s4/zbot-ref.sh)
# Each reference log needs its session's random seed in seed.txt beside it (task 6c: crates/csrs-spy/examples/
# rng_oracle.rs recovers it; C seeds from the clock).
# Runs, each in a fresh process:
#   1. the gamedll unit, stand-in and probe tests on i686 (the real i386 layouts), with the S4-R CmdStart-buffer and
#      navigation-pin stand-ins;
#   2. M1 (tests/map_load.rs) with MALLOC_PERTURB_=255, the standard form (malloc returns zeroed blocks, as in the
#      reference run), then with MALLOC_PERTURB_=1 (blocks filled with 0xFE; freed memory poisoned);
#   3. the two-map test (tests/two_maps.rs) under the same two fills;
#   4. the level changes against C (tests/level_changes.rs, task 6c), under the same two fills;
#   5. a client moving through the library's PM_Move against the Rust port (tests/client_move.rs, task 6c): strict
#      with the SSE2 build, then counted (diagnostic) with the x87 build;
#   6. S3's headless client joining over the engine's network layer, every frame from the library's snapshot
#      callbacks (tests/client_net.rs, task 6c), with the SSE2 build under the same two fills;
#   7. two headless clients: one buys a rifle and shoots the other dead through the game's bone setup, and the round
#      ends (tests/combat.rs, S4 M3), with the SSE2 build under the same two fills;
#   8. the first manual playtest's stop: a lone player with the buy menu open survives the round's expiry, then
#      leaves the buy zone and dies, and the game's `slot10` commands reach it (tests/playtest.rs, S4 M3), the same;
#   9. the bomb planted, exploding and defused, and the three grenades (tests/objectives.rs, S4 M3), the same;
#  10. the second manual playtest's stop: knife swings at the air (pfnTraceHull), a knife hit, swings after a plant,
#      and the explosion breaking the site's crates, restored the next round (tests/melee.rs, S4 M3), the same;
#  11. a level change the game asks for with two clients playing: the time limit, the map cycle, the reconnect, both
#      clients playing on the next map (tests/map_change.rs, S4 6e), the same;
#  12. hostages on cs_office: used, following, rescued, killed (tests/hostages.rs, S4 6e), with the game's file system
#      (csrs-fs-stdio, built first), the same;
#  13. where a head aim lands by the target's facing and weapon (tests/head_aim.rs, S4 6e), the same;
#  14. S4 task 9: zBot hosted (tests/bots.rs: two bots per team play a round), the improved hostages followed, rescued
#      and killed (tests/hostages.rs with CSRS_HOSTAGE_AI and their profile), and the C reference sessions with bots
#      and improved hostages compared call for call (tests/zbot_ref.rs: each session under ZBOT_REFS), under the same
#      two fills, with the x87 library of the references; before them, S4-R R6: the pinned mesh with one byte changed
#      is refused (tests/nav_pins_real.rs).
# Every real-library test writes its slot table to target/coverage/m1 (CSRS_COVERAGE_DIR; scripts/coverage.py), named
# after the test plus CSRS_COVERAGE_TAG, so a test run on several inputs (the improved hostages, each zBot session)
# keeps one table per input.
# Writes target/gamedll-m1/ (the logs, the coverage, field and fact tables).
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LIB="${CSRS_GAMEDLL:-$ROOT/target/refs/regamedll-x87/cs_server.so}"
SSE2="${CSRS_GAMEDLL_SSE2:-$ROOT/target/refs/regamedll-sse2/cs_server.so}"
LOG="${CSRS_CALLLOG:-$ROOT/e2e/s05/out/calllog-dust2-v3/calllog.jsonl}"
LEVELS="${CSRS_LEVELS_LOG:-$ROOT/e2e/s05/out/calllog-levels-v1/calllog.jsonl}"
DATA="${GAME_DATA:-}"
fail() { echo "gamedll-m1: $*" >&2; exit 1; }
[ -f "$LIB" ] || fail "no game library at $LIB (CSRS_GAMEDLL; scripts/build-ref.sh builds it)"
[ -f "$SSE2" ] || fail "no SSE2 game library at $SSE2 (CSRS_GAMEDLL_SSE2; scripts/build-ref.sh builds it)"
[ -f "$LOG" ] || fail "no reference call log at $LOG (CSRS_CALLLOG)"
[ -f "$LEVELS" ] || fail "no level-change reference at $LEVELS (CSRS_LEVELS_LOG)"
BOTS_DIR="${BOT_DATA:-$ROOT/private/s9/game-zbot}"
HOST_DIR="${HOSTAGE_DATA:-$ROOT/private/s9/game-hostage-ai}"
BOTHOST_DIR="${BOTHOST_DATA:-$ROOT/private/s9/game-zbot-hostages}"
# S4-R R2: de_dust2 with a game_zone_player and map-placed grenades added (TraceModel, NumberOfEntities); made by
# e2e/s4r/probe-map.py from your own map and the zBot profile.
PROBE_DIR="${PROBE_DATA:-$ROOT/private/s9/probe-zbot}"
ZREFS="${ZBOT_REFS:-$ROOT/private/s9/zbot-ref}"
# The zBot reference sessions and the profile each ran with (reference.txt names it).
SESSIONS="dust2-1 dust2-2 office-hostages-1 office-bots-1 probe-dust2-1 probe-dust2-2 dust2-sse2-1 levels-bots-1"
for d in "$BOTS_DIR" "$HOST_DIR" "$BOTHOST_DIR" "$PROBE_DIR"; do [ -f "$d/game_init.cfg" ] || fail "no profile at $d (configs/README.md)"; done
for z in $SESSIONS; do
  [ -f "$ZREFS/$z/spy/calllog.jsonl" ] && [ -f "$ZREFS/$z/spy/seed.txt" ] || fail "no zBot reference session $z under $ZREFS (e2e/s4/zbot-ref.sh, rng_oracle)"
done
case "$ROOT$BOTS_DIR$HOST_DIR$BOTHOST_DIR$PROBE_DIR$ZREFS" in *[[:space:]]*) fail "the bot inputs' paths must not hold spaces";; esac
for l in "$LOG" "$LEVELS"; do [ -f "$(dirname "$l")/seed.txt" ] || fail "no seed.txt beside $l (rng_oracle recovers it)"; done
# S4-R R10: every recording as pinned (refs/recordings.tsv); the tests check again what they read.
# shellcheck disable=SC2046 # one folder per session, no spaces (checked above)
"$ROOT/scripts/pin-recordings.sh" check "$(dirname "$LOG")" "$(dirname "$LEVELS")" $(for z in $SESSIONS; do echo "$ZREFS/$z"; done) \
  || fail "a recording is not as pinned (refs/recordings.tsv, scripts/pin-recordings.sh)"
[ -n "$DATA" ] && [ -d "$DATA/cstrike/maps" ] || fail "GAME_DATA must name the game data root (with cstrike/maps)"
# The thread cache off (GLIBC_TUNABLES): glibc serves it without the MALLOC_PERTURB_ fill, so a block the game never
# initializes would be zeroed or not by the allocation history (S4-R R3: two more cvars turned a ForceCam on).
run() { perturb=$1; shift
  docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
    -e CARGO_NET_OFFLINE=true -e CSRS_REQUIRE_INPUTS=1 -e MALLOC_PERTURB_="$perturb" -e GLIBC_TUNABLES=glibc.malloc.tcache_count=0 \
    -e CSRS_MOVE_REFERENCE="${MOVE_REF:-strict}" \
    -e CSRS_GAMEDLL=/in/cs_server.so -e CSRS_CALLLOG="/in/ref/$(basename "$LOG")" -e GAME_DATA=/data \
    -e CSRS_LEVELS_LOG="/in/levels/$(basename "$LEVELS")" \
    -e CSRS_FS_STDIO=/src/target/i686-unknown-linux-gnu/release/libcsrs_fs_stdio.so \
    -e CSRS_COVERAGE_DIR=/src/target/coverage/m1 -e CSRS_COVERAGE_TAG="${COV_TAG:-}" -e CSRS_HOSTAGE_AI="${HOSTAGE_AI:-}" \
    ${RUN_BOTS:+-e CSRS_BOT_DATA=/bots --mount type=bind,src=$RUN_BOTS,dst=/bots,readonly} \
    ${RUN_ZREF:+-e CSRS_ZBOT_LOG=/zref/spy/calllog.jsonl --mount type=bind,src=$ZREFS/$RUN_ZREF,dst=/zref,readonly} \
    --mount "type=bind,src=${RUN_LIB:-$LIB},dst=/in/cs_server.so,readonly" --mount "type=bind,src=$(dirname "$LOG"),dst=/in/ref,readonly" \
    --mount "type=bind,src=$(dirname "$LEVELS"),dst=/in/levels,readonly" \
    --mount "type=bind,src=$DATA,dst=/data,readonly" -v "$ROOT:/src" -w /src csrs-rust-i686 \
    sh -c "cargo test -q -p csrs-gamedll --target i686-unknown-linux-gnu $* -- --nocapture"; }
echo "== i686: the game's file system (csrs-fs-stdio), for the hostage test"
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home -e CARGO_NET_OFFLINE=true \
  -v "$ROOT:/src" -w /src csrs-rust-i686 cargo build -q --release --target i686-unknown-linux-gnu -p csrs-fs-stdio
echo "== i686: unit, stand-in, probe and dual-store tests"
run "" --lib --test boundary --test probes --test dual_store --test cmd_buffer --test nav_pins
for p in 255 1; do
  echo "== M1, MALLOC_PERTURB_=$p"
  run "$p" --test map_load
  echo "== two maps, MALLOC_PERTURB_=$p"
  run "$p" --test two_maps
  echo "== level changes against C, MALLOC_PERTURB_=$p"
  run "$p" --test level_changes
done
echo "== a client through the library's PM_Move against the port: strict, SSE2 build (D14)"
RUN_LIB="$SSE2" run 255 --test client_move
echo "== the same with the x87 build: diagnostic (differences counted)"
MOVE_REF=diagnostic run 255 --test client_move
for p in 255 1; do
  echo "== the headless client joins over the engine's network layer and walks (snapshot callbacks), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test client_net
  echo "== two headless clients: a buy, a kill through the game's bones, the round end (S4 M3), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test combat
  echo "== a lone player: the round's expiry, leaving the buy zone, a death; ClientCommand (S4 M3 playtest), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test playtest
  echo "== the bomb (plant, explosion, defusal) and the grenades (S4 M3), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test objectives
  echo "== knife swings at the air and after a plant; the bomb breaks and the round restores crates (S4 M3), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test melee
  echo "== the game ends the map by time; both clients reconnect to the next map (S4 6e), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test map_change
  echo "== hostages on cs_office: used, following, rescued, killed (S4 6e), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test hostages
  echo "== where a head aim lands by the target's facing and weapon (S4 6e, the 6d-6 question), MALLOC_PERTURB_=$p"
  RUN_LIB="$SSE2" run "$p" --test head_aim
done
for p in 255 1; do
  echo "== the pinned de_dust2 mesh with one byte changed is refused before the library reads it (S4-R R6), MALLOC_PERTURB_=$p"
  RUN_BOTS="$BOTS_DIR" RUN_LIB="$SSE2" run "$p" --test nav_pins_real
  echo "== zBot hosted: two bots per team play (S4 task 9), MALLOC_PERTURB_=$p"
  RUN_BOTS="$BOTS_DIR" RUN_LIB="$SSE2" run "$p" --test bots
  echo "== the improved hostages followed, rescued and killed (S4 task 9), MALLOC_PERTURB_=$p"
  HOSTAGE_AI=1 COV_TAG=-improved RUN_BOTS="$HOST_DIR" RUN_LIB="$SSE2" run "$p" --test hostages
  for z in $SESSIONS; do
    prof=$(sed -n 's/^profile=//p' "$ZREFS/$z/reference.txt")
    case $prof in
      game-zbot) dir=$BOTS_DIR ;; game-hostage-ai) dir=$HOST_DIR ;; game-zbot-hostages) dir=$BOTHOST_DIR ;; probe-zbot) dir=$PROBE_DIR ;;
      *) fail "session $z ran with an unknown profile '$prof'" ;;
    esac
    # The library the session was recorded with (S4-R R10; sessions before it name none and used the x87 build); the
    # test checks the hash against the recording's pin.
    case $(sed -n 's/^game_library=//p' "$ZREFS/$z/reference.txt") in regamedll-sse2) zlib=$SSE2 ;; *) zlib=$LIB ;; esac
    echo "== the C reference session $z ($prof, $(basename "$(dirname "$zlib")")) against the Rust-hosted game, call for call (S4 task 9), MALLOC_PERTURB_=$p"
    COV_TAG="-$z" RUN_LIB="$zlib" RUN_BOTS="$dir" RUN_ZREF="$z" run "$p" --test zbot_ref
  done
done
# Each real-library test wrote its slot table (the last fill's); merged into docs/s4-coverage.md by scripts/coverage.py.
echo "slot tables: target/coverage/m1 ($(ls "$ROOT/target/coverage/m1" | wc -l) tests)"
echo "gamedll-m1: all passed"
