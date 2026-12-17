#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 M3 (task 6d): combat on de_dust2, the same session against the Rust server (`csrs-server --game library`, i686)
# or the C reference (SERVER=c), through csrs-capture's proxy, with three headless clients (csrs-probe) and
# mp_friendlyfire 1 (the two counter-terrorists spawn in the same group, in sight of each other, on both servers:
# no teleport is needed):
#   shooter  joins the counter-terrorists, buys an M4A1 at BUY seconds, stands, aims at the nearest other player
#            (the other counter-terrorist) and presses attack (0.2 s every 0.5 s): at its body in the first window,
#            at its head (--aim head) in the second, a round later;
#   victim   joins the counter-terrorists and stands;
#   t        joins the terrorists and stands (the game commences once both teams have a player).
# With mp_roundtime 1 the first round ends when its time runs out, the second likewise; each respawns everyone.
# DUEL=1 (Rust only; the browser duel's arrangement, csrs-server --duel): the server places the victim before the
# shooter in the first round and turns the shooter to it, the other way round in the second; both stand, keep the view
# the server set, and fire in both windows (the shooter buys at BUY, the victim a round later).
# Every message each probe decodes is in probe-<name>.jsonl with its time.
#
# VICTIM_ARGS (S4 6e): more csrs-probe arguments for the victim (`--face`, a purchase); SHOOTER_ARGS: the shooter's aim
# and attack arguments in place of the two windows above (e2e/s4/head-aim.sh sets both).
# SPY=1 (C): the game library behind csrs-spy with its call log (private/s6d/<run>/spy/calllog.jsonl); ANIMTRACE=1
# (Rust): the same records of the players' view and animation state (anim-trace.jsonl, e2e/s4r/r8-trace.py).
# PROBE_ARGS (S4-R R8): more arguments for every probe (`--nodelay`). DEFER_SEND=1 (Rust, experimental, R8): the server
# holds its writes until the next frame begins, as C's WebSocket listener does (CSRS_EXPERIMENT_DEFER_SEND).
# Usage: GAME_DATA=<game-data root> [SERVER=rust|c] [SECONDS_RUN=110] [BUY=8] [FIRE1=12] [FIRE2=80] e2e/s4/combat.sh <run>
# Extra server settings: SERVER_ARGS for the Rust server (e.g. "--cvar sv_unlag=0"; the run directory is /out in its
# container, for --movelog), C_ARGS for C (e.g. "+sv_unlag 0"). PROXY_ARGS: more csrs-capture proxy arguments (S4-R R3:
# "--delay-ms 50" adds 100 ms of round trip to every client, e2e/s4r/lag-combat.sh).
# Output (gitignored): private/s6d/<run>/: capture.cap, probe-*.jsonl, server.log, proxy.log, verify-*.txt,
# reference.txt, stats.txt.
set -eu
RUN="${1:?run name}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
GAME_DATA="${GAME_DATA:?game-data root}"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
OUT="$ROOT/private/s6d/$RUN"
NET=csrs-6d
SECONDS_RUN="${SECONDS_RUN:-110}"
BUY="${BUY:-8}"
FIRE1="${FIRE1:-12}"
FIRE2="${FIRE2:-80}"
SERVER="${SERVER:-rust}"
ENGINE="$(realpath "${ENGINE:-$ROOT/target/refs/engine-sse2/xash}")"
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
# SKIP_BUILD=1 with SERVER_BIN, PROBE and CAPTURE: run binaries built and copied once (e2e/s4r/lag-matrix.sh).
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
    -e CARGO_NET_OFFLINE=true -v "$ROOT:/src" -w /src csrs-rust-i686 \
    cargo build -q --release -p csrs-host --bin csrs-server --target i686-unknown-linux-gnu
  # Both binaries named: a --bin filter applies to every package given, and alone it left csrs-capture's unbuilt.
  "$ROOT/scripts/cargo.sh" build -q --release -p csrs-host -p csrs-capture --bin csrs-probe --bin csrs-capture
fi
SERVER_BIN="$(realpath "${SERVER_BIN:-$ROOT/target/i686-unknown-linux-gnu/release/csrs-server}")"
PROBE="$(realpath "${PROBE:-$ROOT/target/release/csrs-probe}")"
CAPTURE="$(realpath "${CAPTURE:-$ROOT/target/release/csrs-capture}")"
mkdir -p "$OUT"
# The Windows host's free commit (docs/headless-browser-memory.md): refuse to start below HOST_START_MB, and stop the
# clients if it falls below HOST_FLOOR_MB, as e2e/s4/browser.sh does.
# The shared guards (e2e/lib/guard.sh): the sampler runs past the session; a stale sample stops the clients.
. "$ROOT/e2e/lib/guard.sh"
guard_host_start $((SECONDS_RUN + 120))
if [ "$SERVER" = c ]; then SERVER_DESC="C engine $(sha256sum "$ENGINE" | cut -c1-16)"; else SERVER_DESC="csrs-server --game library (i686)"; fi
printf 'server=%s\ngit_head=%s\ngame_library_sha256=%s\nmap=de_dust2\nclients=shooter victim (jointeam 2) t (jointeam 1); buy m4a1 at %s s; fire at the body from %s s, at the head from %s s\nmp_roundtime=1 mp_freezetime=0 mp_friendlyfire=1 mp_startmoney=16000\nhost_free_at_start_mb=%s\nprobe_args=%s\ndefer_send=%s\n' \
  "$SERVER_DESC" "$(git -C "$ROOT" rev-parse --short HEAD)" "$(sha256sum "$GAMELIB" | cut -c1-64)" "$BUY" "$FIRE1" "$FIRE2" "${h:-none}" "${PROBE_ARGS:-}" "${DEFER_SEND:-0}" > "$OUT/reference.txt"

cleanup() {
  set +e
  guard_stop_samplers
  stop_containers csrs-6d-shooter csrs-6d-victim csrs-6d-t csrs-6d-proxy csrs-6d-server
  timeout 30 docker rm -f csrs-6d-server csrs-6d-proxy csrs-6d-shooter csrs-6d-victim csrs-6d-t >/dev/null 2>&1
  timeout 20 docker network rm "$NET" >/dev/null 2>&1
  return 0
}
trap cleanup EXIT
trap 'exit 130' INT TERM
docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
guard_watch_start csrs-6d-shooter csrs-6d-victim csrs-6d-t

if [ "$SERVER" = c ]; then
  # SPY=1: the game library behind the spy (scripts/build-spy.sh) with its engine-call log, in $OUT/spy/calllog.jsonl.
  DLL=/csjs/cs_server.so; SPY_ARGS=""
  if [ "${SPY:-0}" = 1 ]; then
    mkdir -p "$OUT/spy"; DLL=/spy/libcsrs_spy.so
    SPY_ARGS="--mount type=bind,src=$ROOT/target/i686-unknown-linux-gnu/release,dst=/spy,readonly -v $OUT:/out -e CSRS_SPY_OUT=/out/spy -e CSRS_SPY_CALLLOG=1"
  fi
  # shellcheck disable=SC2086 # SPY_ARGS is a list of arguments
  docker run -d --name csrs-6d-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" $SPY_ARGS \
    --mount "type=bind,src=$ENGINE,dst=/csjs/xash,readonly" --mount "type=bind,src=$GAMELIB,dst=/csjs/cs_server.so,readonly" \
    --entrypoint /csjs/xash csjs-public-server \
    -game cstrike -rodir /data -dll "$DLL" -console +hostname s6d +maxplayers 4 \
    +sys_ticrate 100 +mp_freezetime 0 +mp_roundtime 1 +mp_friendlyfire 1 +mp_startmoney 16000 ${C_ARGS:-} +map de_dust2 > /dev/null
else
  # ANIMTRACE=1 (S4-R R8): the players' view and animation state at the think, command and client-data calls, in the
  # spy's call-log format (csrs-gamedll's animtrace), in $OUT/anim-trace.jsonl. (The spy itself, loaded as
  # csrs-server's game library, stopped the server at the first join.)
  TRACE_ARGS=""; [ "${ANIMTRACE:-0}" = 1 ] && TRACE_ARGS="-e CSRS_ANIM_TRACE=/out/anim-trace.jsonl"
  [ "${DEFER_SEND:-0}" = 1 ] && TRACE_ARGS="$TRACE_ARGS -e CSRS_EXPERIMENT_DEFER_SEND=1"
  # shellcheck disable=SC2086 # TRACE_ARGS is a list of arguments
  docker run -d --name csrs-6d-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" $TRACE_ARGS \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$SERVER_BIN,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" -v "$OUT:/out" --entrypoint /csrs-server csrs-rust-i686 \
    --root /data --game library --library /lib/cs_server.so --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --max-edicts 2048 \
    $([ "${DUEL:-0}" = 1 ] && echo --duel 3,2) --cvar hostname=s6d --cvar mp_freezetime=0 --cvar mp_roundtime=1 --cvar mp_friendlyfire=1 --cvar mp_startmoney=16000 --seconds "$((SECONDS_RUN + 15))" ${SERVER_ARGS:-} > /dev/null
fi
docker run -d --name csrs-6d-proxy --network "$NET" -u "$(id -u):$(id -g)" -v "$OUT:/out" \
  --mount "type=bind,src=$CAPTURE,dst=/csrs-capture,readonly" \
  rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-6d-server:27016 -o /out/capture.cap ${PROXY_ARGS:-} >/dev/null
if [ "$SERVER" = c ]; then sleep 8; else sleep 4; fi
# The server's memory and CPU while the session runs.
( while docker inspect csrs-6d-server >/dev/null 2>&1; do
    docker stats --no-stream --format '{{.CPUPerc}} {{.MemUsage}}' csrs-6d-server 2>/dev/null | sed "s/^/$(date +%s) /"; sleep 5
  done ) > "$OUT/stats.txt" 2>/dev/null &
probe() { # name seconds args...
  n="$1"; s="$2"; shift 2
  docker run -d --name "csrs-6d-$n" --network "$NET" --memory 512m -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$PROBE,dst=/csrs-probe,readonly" \
    -v "$OUT:/out" rust:1-bookworm /csrs-probe --connect csrs-6d-proxy:27016 --delta /data/cstrike/delta.lst \
    --root /data --name "$n" --seconds "$s" --out "/out/probe-$n.jsonl" "$@" ${PROBE_ARGS:-} > /dev/null
  # JOIN_GAP: the probes join in launch order (t, victim, shooter), so that runs on the two servers compare: what
  # the game gives a player depends on who is already in (the first terrorist alone spawns with the bomb).
  sleep "${JOIN_GAP:-1}"
}
# The shooter presses attack for 0.2 s every 0.5 s, ten times per window.
ATT=$(awk -v a="$FIRE1" -v b="$FIRE2" 'BEGIN { for (w = 0; w < 2; w++) for (k = 0; k < 10; k++) { t = (w == 0 ? a : b) + k * 0.5; printf " --attack %.1f:%.1f", t, t + 0.2 } }')
probe t "$SECONDS_RUN" --cmd "jointeam 1" --cmd "joinclass 1"
if [ "${DUEL:-0}" = 1 ]; then
  probe victim "$SECONDS_RUN" --cmd "jointeam 2" --cmd "joinclass 1" --cmd-at "$((FIRE2 - 8)):m4a1" $ATT
  probe shooter "$SECONDS_RUN" --cmd "jointeam 2" --cmd "joinclass 1" --cmd-at "$BUY:m4a1" $ATT
else
  # shellcheck disable=SC2086 # VICTIM_ARGS and SHOOTER_ARGS are lists of arguments
  probe victim "$SECONDS_RUN" --cmd "jointeam 2" --cmd "joinclass 1" ${VICTIM_ARGS:-}
  # shellcheck disable=SC2086
  probe shooter "$SECONDS_RUN" --cmd "jointeam 2" --cmd "joinclass 1" --cmd-at "$BUY:m4a1" ${SHOOTER_ARGS:---aim body --aim head:$((FIRE2 - 5)) $ATT}
fi
for n in shooter victim t; do timeout $((SECONDS_RUN + 60)) docker wait "csrs-6d-$n" > "$OUT/exit-$n.txt" 2>&1 || { echo "probe $n did not end: stopping it" >&2; stop_containers "csrs-6d-$n"; }; done
guard_stop_samplers
sleep 1
docker stop -t 2 csrs-6d-proxy >/dev/null 2>&1 || true
docker logs csrs-6d-proxy > "$OUT/proxy.log" 2>&1 || true
docker logs csrs-6d-server > "$OUT/server.log" 2>&1 || true
for n in shooter victim t; do docker logs "csrs-6d-$n" > "$OUT/probe-$n.log" 2>&1 || true; done
for v in netchan msg signon; do
  case $v in
    netchan) args="" ;;
    msg) args="--delta-lst /data/cstrike/delta.lst --messages /src/private/s6d/$RUN/messages.txt" ;;
    signon) args="--delta-lst /data/cstrike/delta.lst --maps /data/cstrike/maps" ;;
  esac
  MOUNT="src=$GAME_DATA,dst=/data,readonly" "$ROOT/scripts/cargo.sh" run -q --release -p "csrs-$v" --example verify_capture -- \
    "/src/private/s6d/$RUN/capture.cap" $args > "$OUT/verify-$v.txt" 2>&1 || echo "verify $v: exit $?" >> "$OUT/verify-$v.txt"
  echo "== verify $v"; tail -n 4 "$OUT/verify-$v.txt" | cut -c1-240
done
for n in shooter victim t; do echo "== $n: $(tail -n 1 "$OUT/probe-$n.jsonl" | cut -c1-200)"; done
