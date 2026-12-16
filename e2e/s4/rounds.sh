#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 6c part 5: several Counter-Strike rounds on de_dust2, the same session against the Rust server
# (`csrs-server --game library`, i686, as e2e/s4/library-probe.sh starts it) or the C reference (SERVER=c), through
# csrs-capture's proxy, with three headless clients (csrs-probe):
#   t1 and t2  join the terrorists and walk the same pattern from their spawns; with ATTACK=1 t1 also fires (one shot
#              per short press), so t2 should get its weapon events and t1 (cl_lw 1) should not. Off by default:
#              a shot calls pfnTraceTexture, which the Rust adapter does not implement yet (M3), and stops the server;
#   ct         joins the counter-terrorists a few seconds later (the game "commences": a restart), and kills itself
#              at CT_KILL seconds, ending that round by elimination.
# With mp_roundtime 1 the first round ends when its time runs out, the second by the death, the third by time again;
# each new round respawns everyone. Every message each probe decodes is in probe-<name>.jsonl with its time.
#
# Usage: GAME_DATA=<game-data root> [SERVER=rust|c] [SECONDS_RUN=190] [CT_KILL=80] [ATTACK=0|1] e2e/s4/rounds.sh <run>
# Output (gitignored): private/s6c/<run>/: capture.cap, probe-*.jsonl, server.log, proxy.log, verify-*.txt,
# reference.txt, stats.txt (docker stats samples of the server).
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GAME_DATA="${GAME_DATA:?game-data root}"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
OUT="$ROOT/private/s6c/$RUN"
NET=csrs-6c
SECONDS_RUN="${SECONDS_RUN:-190}"
CT_KILL="${CT_KILL:-80}"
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
# The Windows host's free commit (docs/headless-browser-memory.md): refuse to start below HOST_START_MB, and stop the
# clients if it falls below HOST_FLOOR_MB, as e2e/s4/browser.sh does.
# The shared guards (e2e/lib/guard.sh): the sampler runs past the session; a stale sample stops the clients.
. "$ROOT/e2e/lib/guard.sh"
guard_host_start $((SECONDS_RUN + 120))
if [ "$SERVER" = c ]; then SERVER_DESC="C engine $(sha256sum "$ENGINE" | cut -c1-16)"; else SERVER_DESC="csrs-server --game library (i686)"; fi
printf 'server=%s\ngit_head=%s\ngame_library_sha256=%s\nmap=de_dust2\nclients=t1 t2 (jointeam 1) ct (jointeam 2, kill at %s s)\nmp_roundtime=1 mp_freezetime=0\nhost_free_at_start_mb=%s\n' \
  "$SERVER_DESC" "$(git -C "$ROOT" rev-parse --short HEAD)" "$(sha256sum "$GAMELIB" | cut -c1-64)" "$CT_KILL" "${h:-none}" > "$OUT/reference.txt"

cleanup() {
  set +e
  guard_stop_samplers
  stop_containers csrs-6c-t1 csrs-6c-t2 csrs-6c-ct csrs-6c-proxy csrs-6c-server
  timeout 30 docker rm -f csrs-6c-server csrs-6c-proxy csrs-6c-t1 csrs-6c-t2 csrs-6c-ct >/dev/null 2>&1
  timeout 20 docker network rm "$NET" >/dev/null 2>&1
  return 0
}
trap cleanup EXIT
trap 'exit 130' INT TERM
docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
guard_watch_start csrs-6c-t1 csrs-6c-t2 csrs-6c-ct

if [ "$SERVER" = c ]; then
  docker run -d --name csrs-6c-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
    --mount "type=bind,src=$ENGINE,dst=/csjs/xash,readonly" --mount "type=bind,src=$GAMELIB,dst=/csjs/cs_server.so,readonly" \
    --entrypoint /csjs/xash csjs-public-server \
    -game cstrike -rodir /data -dll /csjs/cs_server.so -console +hostname s6c +maxplayers 4 \
    +sys_ticrate 100 +mp_freezetime 0 +mp_roundtime 1 +map de_dust2 > /dev/null
else
  docker run -d --name csrs-6c-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$SERVER_BIN,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" --entrypoint /csrs-server csrs-rust-i686 \
    --root /data --game library --library /lib/cs_server.so --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --max-edicts 2048 \
    --cvar hostname=s6c --cvar mp_freezetime=0 --cvar mp_roundtime=1 --seconds "$((SECONDS_RUN + 15))" ${SERVER_ARGS:-} > /dev/null
fi
docker run -d --name csrs-6c-proxy --network "$NET" -u "$(id -u):$(id -g)" -v "$OUT:/out" \
  --mount "type=bind,src=$ROOT/target/release/csrs-capture,dst=/csrs-capture,readonly" \
  rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-6c-server:27016 -o /out/capture.cap >/dev/null
if [ "$SERVER" = c ]; then sleep 8; else sleep 4; fi
# The server's memory and CPU while the session runs.
( while docker inspect csrs-6c-server >/dev/null 2>&1; do
    docker stats --no-stream --format '{{.CPUPerc}} {{.MemUsage}}' csrs-6c-server 2>/dev/null | sed "s/^/$(date +%s) /"; sleep 5
  done ) > "$OUT/stats.txt" 2>/dev/null &
probe() { # name seconds args...
  n="$1"; s="$2"; shift 2
  docker run -d --name "csrs-6c-$n" --network "$NET" --memory 512m -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$PROBE,dst=/csrs-probe,readonly" \
    -v "$OUT:/out" rust:1-bookworm /csrs-probe --connect csrs-6c-proxy:27016 --delta /data/cstrike/delta.lst \
    --root /data --name "$n" --walk --seconds "$s" --out "/out/probe-$n.jsonl" "$@" > /dev/null
}
# t1 presses attack for 0.2 s every 0.5 s, in three bursts (one per round).
ATT=""; [ "${ATTACK:-0}" = 1 ] && ATT=$(awk 'BEGIN { for (b = 0; b < 3; b++) for (k = 0; k < 6; k++) { t = (b == 0 ? 15 : b == 1 ? 95 : 140) + k * 0.5; printf " --attack %.1f:%.1f", t, t + 0.2 } }')
probe t1 "$SECONDS_RUN" --cmd "jointeam 1" --cmd "joinclass 1" $ATT
probe t2 "$SECONDS_RUN" --cmd "jointeam 1" --cmd "joinclass 1"
sleep 3
probe ct "$((SECONDS_RUN - 3))" --cmd "jointeam 2" --cmd "joinclass 1" --cmd-at "$CT_KILL:kill"
for n in t1 t2 ct; do timeout $((SECONDS_RUN + 60)) docker wait "csrs-6c-$n" > "$OUT/exit-$n.txt" 2>&1 || { echo "probe $n did not end: stopping it" >&2; stop_containers "csrs-6c-$n"; }; done
guard_stop_samplers
sleep 1
docker stop -t 2 csrs-6c-proxy >/dev/null 2>&1 || true
docker logs csrs-6c-proxy > "$OUT/proxy.log" 2>&1 || true
docker logs csrs-6c-server > "$OUT/server.log" 2>&1 || true
for n in t1 t2 ct; do docker logs "csrs-6c-$n" > "$OUT/probe-$n.log" 2>&1 || true; done
for v in netchan msg signon; do
  case $v in
    netchan) args="" ;;
    msg) args="--delta-lst /data/cstrike/delta.lst" ;;
    signon) args="--delta-lst /data/cstrike/delta.lst --maps /data/cstrike/maps" ;;
  esac
  MOUNT="src=$GAME_DATA,dst=/data,readonly" "$ROOT/scripts/cargo.sh" run -q --release -p "csrs-$v" --example verify_capture -- \
    "/src/private/s6c/$RUN/capture.cap" $args > "$OUT/verify-$v.txt" 2>&1 || echo "verify $v: exit $?" >> "$OUT/verify-$v.txt"
  echo "== verify $v"; tail -n 4 "$OUT/verify-$v.txt" | cut -c1-240
done
for n in t1 t2 ct; do echo "== $n: $(tail -n 1 "$OUT/probe-$n.jsonl" | cut -c1-200)"; done
