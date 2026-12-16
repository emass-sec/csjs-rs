#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 task 6c (M2): ReGameDLL hosted by the Rust engine (`csrs-server --game library`, the i686 build) served over
# WebSocket to the headless client (`csrs-probe`, S3's client-side code), which signs on, picks a team and a class,
# and walks. The browser-free half of the M2 join: the same listener, protocol and game the browser gets. Every
# WebSocket message passes through csrs-capture's byte-transparent proxy, so the session can be checked afterwards
# with S3's three verifiers (netchan, messages strictly, sign-on), which this script runs.
#
#   csrs-probe ── ws://csrs-6c-proxy:27016/ws ── csrs-capture proxy ── csrs-6c-server:27016
#                                                (csrs-server --game library, i686: csrs-gamedll + ReGameDLL)
#
# Both servers get the same settings: 4 players, 2048 edicts (the C image's own gameinfo.txt), hostname s6c,
# sys_ticrate 100, mp_freezetime 0.
# With SERVER=c the same session runs against the C reference instead (the Xash engine of target/refs/engine-sse2
# hosting the same game library, as e2e/s4/rng-real-client.sh starts it, without the spy): the C side of the
# sign-on comparison (crates/csrs-host/examples/signon_pair.rs).
#
# SERVER_ARGS adds arguments to the Rust server (for example --cvar mp_roundtime=1).
# Usage: GAME_DATA=<game-data root> [GAMELIB=target/refs/regamedll-sse2/cs_server.so] [SERVER=rust|c]
#        [ENGINE=target/refs/engine-sse2/xash] e2e/s4/library-probe.sh <run>
# Output (gitignored): private/s6c/<run>/: capture.cap, probe.jsonl, server.log, proxy.log, verify-*.txt,
# reference.txt. Builds the i686 server (csrs-rust-i686 image), the native probe, proxy and verifiers first.
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GAME_DATA="${GAME_DATA:?game-data root}"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
OUT="$ROOT/private/s6c/$RUN"
NET=csrs-6c
SECONDS_RUN="${SECONDS_RUN:-20}"
SERVER="${SERVER:-rust}"
ENGINE="$(realpath "${ENGINE:-$ROOT/target/refs/engine-sse2/xash}")"
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-i686 \
  cargo build -q --release -p csrs-host --bin csrs-server --target i686-unknown-linux-gnu
"$ROOT/scripts/cargo.sh" build -q --release -p csrs-host -p csrs-capture --bin csrs-probe --bin csrs-capture
SERVER_BIN="$ROOT/target/i686-unknown-linux-gnu/release/csrs-server"
PROBE="$ROOT/target/release/csrs-probe"
mkdir -p "$OUT"
if [ "$SERVER" = c ]; then SERVER_DESC="C engine $(sha256sum "$ENGINE" | cut -c1-16)"; else SERVER_DESC="csrs-server --game library (i686)"; fi
printf 'server=%s\ngit_head=%s\ngame_library_sha256=%s\nmap=de_dust2\nclient=csrs-probe, jointeam 2, joinclass 1, walking\n' \
  "$SERVER_DESC" "$(git -C "$ROOT" rev-parse --short HEAD)" "$(sha256sum "$GAMELIB" | cut -c1-64)" > "$OUT/reference.txt"

cleanup() {
  docker rm -f csrs-6c-server csrs-6c-proxy csrs-6c-probe >/dev/null 2>&1 || true
  docker network rm "$NET" >/dev/null 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' INT TERM
docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null

if [ "$SERVER" = c ]; then
  docker run -d --name csrs-6c-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
    --mount "type=bind,src=$ENGINE,dst=/csjs/xash,readonly" --mount "type=bind,src=$GAMELIB,dst=/csjs/cs_server.so,readonly" \
    --entrypoint /csjs/xash csjs-public-server \
    -game cstrike -rodir /data -dll /csjs/cs_server.so -console +hostname s6c +maxplayers 4 \
    +sys_ticrate 100 +mp_freezetime 0 +map de_dust2 > /dev/null
else
  docker run -d --name csrs-6c-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$SERVER_BIN,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" --entrypoint /csrs-server csrs-rust-i686 \
    --root /data --game library --library /lib/cs_server.so --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --max-edicts 2048 \
    --cvar hostname=s6c --cvar mp_freezetime=0 --seconds "$((SECONDS_RUN + 10))" ${SERVER_ARGS:-} > /dev/null
fi
docker run -d --name csrs-6c-proxy --network "$NET" -u "$(id -u):$(id -g)" -v "$OUT:/out" \
  --mount "type=bind,src=$ROOT/target/release/csrs-capture,dst=/csrs-capture,readonly" \
  rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-6c-server:27016 -o /out/capture.cap >/dev/null
if [ "$SERVER" = c ]; then sleep 8; else sleep 4; fi
docker run --rm --name csrs-6c-probe --network "$NET" --memory 512m -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$PROBE,dst=/csrs-probe,readonly" \
  -v "$OUT:/out" rust:1-bookworm /csrs-probe --connect csrs-6c-proxy:27016 --delta /data/cstrike/delta.lst \
  --root /data --name probe --walk --seconds "$SECONDS_RUN" --out /out/probe.jsonl \
  --cmd "jointeam 2" --cmd "joinclass 1" > /dev/null
sleep 1
docker stop -t 2 csrs-6c-proxy >/dev/null 2>&1 || true
docker logs csrs-6c-proxy > "$OUT/proxy.log" 2>&1 || true
docker logs csrs-6c-server > "$OUT/server.log" 2>&1 || true
# The verifiers run in scripts/cargo.sh's container: the repository at /src, the game data at /data.
for v in netchan msg signon; do
  case $v in
    netchan) args="" ;;
    msg) args="--delta-lst /data/cstrike/delta.lst" ;;
    signon) args="--delta-lst /data/cstrike/delta.lst --maps /data/cstrike/maps" ;;
  esac
  MOUNT="src=$GAME_DATA,dst=/data,readonly" "$ROOT/scripts/cargo.sh" run -q --release -p "csrs-$v" --example verify_capture -- \
    "/src/private/s6c/$RUN/capture.cap" $args > "$OUT/verify-$v.txt" 2>&1 || echo "verify $v: exit $?" >> "$OUT/verify-$v.txt"
  echo "== verify $v"; tail -n 6 "$OUT/verify-$v.txt" | cut -c1-240
done
tail -n 1 "$OUT/probe.jsonl" | cut -c1-600
grep -c "" "$OUT/server.log"
grep -E "^t " "$OUT/server.log" | tail -n 3 | cut -c1-300
