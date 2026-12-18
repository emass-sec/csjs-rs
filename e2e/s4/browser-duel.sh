#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 M3 (task 6d): two UNMODIFIED browser clients buy, shoot, damage and kill each other on the Rust server
# (`csrs-server --game library`, ReGameDLL hosted by the Rust engine), and the rounds end. Both connect through
# csrs-capture's proxy, so S3's verifiers read both connections afterwards.
#
#   browser a ─┐
#              ├─ ws://csrs-s4-proxy:27016/ws ── csrs-capture proxy ── csrs-s4-server:27016 (csrs-server --game library --duel 1,2)
#   browser b ─┘
#
# Browser a joins the counter-terrorists, browser b the terrorists (the number keys on the team and class menus, as a
# player does); the game commences once both have. Each then buys a rifle by console command (a: m4a1, b: ak47) and
# fires in short bursts (`+attack`/`-attack` by console command) for the rest of the session, standing. Headless
# browsers cannot aim at each other, so the server arranges each duel, as an operator would (csrs-server --duel: once
# a round, one player at the spawn point nearest the other and that other's view turned to it; player 1 shoots
# first, the roles swap after a death). Everything else is the game's own: the bullets, the damage, the deaths, the
# round ends, and what each client shows.
#
# The memory guards of e2e/s4/browser.sh, per browser: an independent watchdog each (e2e/lib/session-watch.sh, its
# files in a/ and b/), the VM and host floors and the 8000 MB host start check (e2e/lib/guard.sh). BROWSER_MEM is each
# browser's limit (4000m, the routine setting, D30).
#
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... [GAMELIB=...] [BUY_AT=20] [BURSTS=45] [DEADLINE=240] [PREDICTION=1] e2e/s4/browser-duel.sh <run>
# PREDICTION=1: each browser records its own prediction corrections (cl_showerror 1, e2e/a0/drive.mjs) in client-{a,b}.jsonl.
# Needs what e2e/s4/browser.sh GAME=library needs.
# Output: private/s4/net/<run>/ (gitignored): capture.cap, server.log, proxy.log, client-{a,b}.jsonl/.err,
#         client-{a,b}/*.png, {a,b}/metrics.log, mem.log, hostmem.log, run.txt, verify-{netchan,msg,signon}.txt,
#         messages.txt (every server message, user messages with their bodies in hex).
set -e
{
: "${GAME_DATA:?}"; : "${STAGE:?}"; : "${VALVE_ZIP:?}"
RUN="${1:?run name}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"; A0="$ROOT/e2e/a0"
OUT="$ROOT/private/s4/net/$RUN"; NET=csrs-s4d; BIN="$ROOT/target/release"
BROWSER_MEM="${BROWSER_MEM:-4000m}"; DEADLINE="${DEADLINE:-240}"; DEADLINE_GRACE="${DEADLINE_GRACE:-60}"
BUY_AT="${BUY_AT:-20}"; BURSTS="${BURSTS:-45}"
. "$ROOT/e2e/lib/guard.sh"
[ -e "$OUT" ] && { echo "$OUT exists: choose another run name" >&2; exit 1; }
for b in csrs-capture csrs-assets; do [ -x "$BIN/$b" ] || { echo "build first: $b" >&2; exit 1; }; done
LIB_SERVER="$ROOT/target/i686-unknown-linux-gnu/release/csrs-server"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
[ -x "$LIB_SERVER" ] || { echo "build the i686 server first (see e2e/s4/browser.sh)" >&2; exit 1; }
[ -f "$GAMELIB" ] || { echo "no game library at $GAMELIB" >&2; exit 1; }
mkdir -p "$OUT/client-a" "$OUT/client-b" "$OUT/a" "$OUT/b"
guard_host_start $((DEADLINE + DEADLINE_GRACE + 180))
printf 'server=csrs-server --game library --duel 1,2 (i686), game library sha256 %s\ngit_head=%s\nbrowser_mem=%s (each of two)\nhost_free_at_start_mb=%s\ndeadline=%s+%s\nbuy_at=%s\nbursts=%s\n' \
  "$(sha256sum "$GAMELIB" | cut -c1-64)" "$(git -C "$ROOT" rev-parse --short HEAD)" "$BROWSER_MEM" "${h:-none}" "$DEADLINE" "$DEADLINE_GRACE" "$BUY_AT" "$BURSTS" > "$OUT/run.txt"

docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
CONTAINERS="csrs-s4-client-a csrs-s4-client-b csrs-s4-proxy csrs-s4-server csrs-s4-assets"
cleanup() {
  set +e
  guard_stop_samplers
  for p in ${SWA:-} ${SWB:-} ${CPA:-} ${CPB:-}; do kill "$p" 2>/dev/null; done
  stop_containers $CONTAINERS
  timeout 20 docker rm -f csrs-s4-server >/dev/null 2>&1
  left=$(timeout 10 docker ps -a --format '{{.Names}}' | grep -x -F "$(echo $CONTAINERS | tr ' ' '\n')")
  [ -z "$left" ] || guard_log "cleanup: containers still present: $left"
  timeout 20 docker network rm "$NET" >/dev/null 2>&1
  return 0
}
trap cleanup EXIT
trap 'exit 130' INT TERM
guard_watch_start csrs-s4-client-a csrs-s4-client-b

docker run -d --name csrs-s4-server --network "$NET" --memory 1g -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$LIB_SERVER,dst=/csrs-server,readonly" \
  --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" --entrypoint /csrs-server csrs-rust-i686 \
  --root /data --map de_dust2 --listen 0.0.0.0:27016 --maxplayers 4 --max-edicts 2048 --game library \
  --library /lib/cs_server.so --cvar mp_freezetime=0 --cvar mp_startmoney=16000 --cvar mp_roundtime=2 --duel 1,2 >/dev/null
docker run -d --rm --name csrs-s4-proxy --network "$NET" -u "$(id -u):$(id -g)" -v "$OUT:/out" \
  --mount "type=bind,src=$BIN/csrs-capture,dst=/csrs-capture,readonly" \
  rust:1-bookworm /csrs-capture proxy --listen 0.0.0.0:27016 --upstream csrs-s4-server:27016 -o /out/capture.cap >/dev/null
docker run -d --rm --name csrs-s4-assets --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$STAGE,dst=/stage,readonly" --mount "type=bind,src=$BIN/csrs-assets,dst=/csrs-assets,readonly" \
  rust:1-bookworm /csrs-assets serve /stage --listen 0.0.0.0:8081 >/dev/null
sleep 2
# Bursts: `+attack` held for one console round trip (the console stalls the client's frame), then released; a
# screenshot every tenth.
bursts() { awk -v n="$BURSTS" -v who="$1" 'BEGIN { for (k = 0; k < n; k++) { printf " con:+attack wait:0.3 con:-attack wait:0.8"; if (k % 10 == 9) printf " shot:%s-burst%d", who, k + 1 } }'; }
# Team and class by the number keys (the console does not open while the team menu is up, e2e/s4/browser.sh).
# PREDICTION=1: developer 1 and cl_showerror 1 first, after Escape (as e2e/s4/browser-memory.sh v1); without them
# the client writes no correction for the recorder to find.
PRED=""; [ "${PREDICTION:-0}" = 1 ] && PRED=" key:Escape wait:1 con:developer%201%3Bcl_showerror%201 wait:2"
ACTIONS_A="wait:4 shot:a-joined$PRED key:Digit2 wait:2 key:Digit1 wait:3 shot:a-spawned wait:$BUY_AT con:m4a1 wait:2 shot:a-bought$(bursts a) mark:a-done"
ACTIONS_B="wait:4 shot:b-joined$PRED key:Digit1 wait:2 key:Digit1 wait:3 shot:b-spawned wait:$BUY_AT con:ak47 wait:2 shot:b-bought$(bursts b) mark:b-done"
client() { # name actions
  docker run --rm --name "csrs-s4-client-$1" --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
    --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g \
    -e VISIT="client-$1" -e QUERY="ws=ws://csrs-s4-proxy:27016/ws&assets=http://csrs-s4-assets:8081/&name=duel$1" \
    -e ACTIONS="$2" -e STAY=5 -e DEADLINE="$DEADLINE" -e PROFILE=/out/profile -e PREDICTION="${PREDICTION:-0}" \
    -v "$A0:/harness:ro" -v "$A0/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT/client-$1:/out" \
    mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/client-$1.jsonl" 2> "$OUT/client-$1.err"
}
# Browser a starts first so that it is usually player 1, the first shooter; either order works.
client a "$ACTIONS_A" & CPA=$!
sh "$ROOT/e2e/lib/session-watch.sh" csrs-s4-client-a "$OUT/a" $((DEADLINE + DEADLINE_GRACE)) "$CPA" csrs-s4-server & SWA=$!
sleep 8
client b "$ACTIONS_B" & CPB=$!
sh "$ROOT/e2e/lib/session-watch.sh" csrs-s4-client-b "$OUT/b" $((DEADLINE + DEADLINE_GRACE)) "$CPB" csrs-s4-server & SWB=$!
wait "$CPA" || echo "client a: exit $?" >> "$OUT/run.txt"
wait "$CPB" || echo "client b: exit $?" >> "$OUT/run.txt"
CPA=""; CPB=""
for w in SWA SWB; do eval p=\$$w; i=0; while kill -0 "$p" 2>/dev/null && [ "$i" -lt 45 ]; do sleep 1; i=$((i + 1)); done; kill "$p" 2>/dev/null || true; done
SWA=""; SWB=""
guard_stop_samplers
sleep 2
timeout 30 docker logs csrs-s4-proxy > "$OUT/proxy.log" 2>&1 || true
timeout 60 docker logs csrs-s4-server > "$OUT/server.log" 2>&1 || true
echo "server: $(timeout 10 docker inspect -f '{{.State.Status}} exit {{.State.ExitCode}}' csrs-s4-server 2>/dev/null)" | tee -a "$OUT/run.txt"
rm -rf "$OUT/client-a/profile" "$OUT/client-b/profile"
for v in netchan msg signon; do
  case $v in
    netchan) args="" ;;
    msg) args="--delta-lst /data/cstrike/delta.lst --messages /src/private/s4/net/$RUN/messages.txt" ;;
    signon) args="--delta-lst /data/cstrike/delta.lst --maps /data/cstrike/maps" ;;
  esac
  MOUNT="src=$GAME_DATA,dst=/data,readonly" "$ROOT/scripts/cargo.sh" run -q --release -p "csrs-$v" --example verify_capture -- \
    "/src/private/s4/net/$RUN/capture.cap" $args > "$OUT/verify-$v.txt" 2>&1 || echo "verify $v: exit $?" >> "$OUT/verify-$v.txt"
  echo "== verify $v"; tail -n 5 "$OUT/verify-$v.txt" | cut -c1-240
done
grep "^duel" "$OUT/server.log" || true
for c in a b; do grep -h '"visit-playable"\|"visit-end"\|"mark"\|"kind":"error"\|start-failed\|pageerror\|"deadline"' "$OUT/client-$c.jsonl" | cut -c1-200 || true; done
python3 "$HERE/duel-summary.py" "$OUT" || true
cat "$OUT/a/watchdog.log" "$OUT/b/watchdog.log" 2>/dev/null || true
echo "min host free commit (MB): $(awk '$3 != "-"' "$OUT/mem.log" | sort -k3 -n | head -1 | cut -d' ' -f3)"
exit
}
