#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 M3 playtest fix: the commands the game sends a client to run (pfnClientCommand -> svc_stufftext), the Rust server
# against C, in the conditions of the first manual playtest. One probe joins the counter-terrorists and opens the buy
# menu (`buy`, which leaves `m_iMenu` at `Menu_Buy` until the server hears otherwise; the browser's VGUI menu can
# close without telling it). Then, by scenario:
#   expiry  stands until the round expires (mp_roundtime 1) and the next round starts: the playtest's "single human
#           client surviving round expiration";
#   kill    dies by `kill` (CBasePlayer::Killed clears the buy zone icon);
#   walk    walks (forward, turning, back) and may leave the buy zone;
#   nudge   (Rust only) the server lifts the player out of the buy zone (csrs-server --nudge);
#   knife   (the second playtest's stop) takes the knife and swings for 2 s, with the spawn's view: a swing whose line
#           hits nothing asks a hull trace (`pfnTraceHull`). Also counts the events the probe read while swinging.
#   radio   (the third playtest's truncated radio) three radio commands 2 s apart, then buys an HE grenade and throws
#           it ("Fire in the hole"); the timeline of sounds, SendAudio and events is in timeline.txt (timeline.py).
#   freeze  the round-start radio: mp_freezetime 3, a death by `kill` at 6 s, then the next round's freeze end; the
#           probe walks from 2 s so the freeze end's movement and sounds are in the timeline.
#   office  (S4 6e) a hostage map: cs_office with its four classic hostages (hostage_ai_enable 0); the probe joins
#           the counter-terrorists and walks.
#   mapchange (S4 6e) the game ends the map by time: mp_timelimit 0.25 (15 s), mp_chattime 1, and a map cycle of
#           de_inferno (with minplayers/maxplayers rules) then de_dust2, the same on both servers (C: the test's
#           server.cfg and mapcycle.txt over the image's own in /csjs/cstrike; Rust: --game-dir and --cvar). The
#           probe follows the level change's reconnect, joins again, and must be playing on de_inferno.
# Prints each svc_stufftext the probe received (probe seconds) and the server's state at the end. Both servers run
# with an init process, so a fail-stop shows as exit 134 (SIGABRT), not 139 (as PID 1, a self-raised SIGABRT is
# ignored and glibc's abort() falls back to a faulting instruction).
#
# Usage: GAME_DATA=... e2e/s4/stufftext.sh <c|rust> <expiry|kill|walk|nudge|knife|radio|freeze|office|mapchange> <run>
# Output: private/s6d/stufftext/<run>/ (gitignored): probe.jsonl, probe.out, server.log, result.txt.
set -e
SERVER="${1:?c or rust}"; SCEN="${2:?scenario}"; RUN="${3:?run name}"
: "${GAME_DATA:?}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"
OUT="$ROOT/private/s6d/stufftext/$RUN"; NAME=csrs-st-server; PORT="${PORT:-27018}"
[ -e "$OUT" ] && { echo "$OUT exists" >&2; exit 1; }
mkdir -p "$OUT"
GAMELIB="$(realpath "${GAMELIB:-$ROOT/target/refs/regamedll-sse2/cs_server.so}")"
ENGINE="$(realpath "$ROOT/target/refs/engine-sse2/xash")"
SERVER_BIN="$ROOT/target/i686-unknown-linux-gnu/release/csrs-server"
cleanup() { timeout 30 docker rm -f "$NAME" >/dev/null 2>&1 || true; }
trap cleanup EXIT
trap 'exit 130' INT TERM
cleanup
FREEZE=0
MAP=de_dust2
case "$SCEN" in
  expiry) SECS=80; PROBE_ARGS="--cmd-at 3:buy"; EXTRA="" ;;
  kill)   SECS=15; PROBE_ARGS="--cmd-at 3:buy --cmd-at 6:kill"; EXTRA="" ;;
  walk)   SECS=20; PROBE_ARGS="--cmd-at 1:buy --walk"; EXTRA="" ;;
  knife)  SECS=12; PROBE_ARGS="--cmd-at 3:weapon_knife --attack 5:7"; EXTRA="" ;;
  radio)  SECS=16; PROBE_ARGS="--cmd-at 3:roger --cmd-at 5:go --cmd-at 7:coverme --cmd-at 9:hegren \
            --cmd-at 10:weapon_hegrenade --attack 11:11.5"; EXTRA="" ;;
  freeze) SECS=30; FREEZE=3; PROBE_ARGS="--cmd-at 6:kill --walk"; EXTRA="" ;;
  office) SECS=20; MAP=cs_office; PROBE_ARGS="--walk"; EXTRA="" ;;
  mapchange) SECS=40; PROBE_ARGS="--walk"; EXTRA="--game-dir /game --cvar mp_timelimit=0.25 --cvar mp_chattime=1 \
            --cvar sv_lan=1 --cvar sv_connect_timeout=180" ;;
  nudge)  [ "$SERVER" = rust ] || { echo "nudge is Rust only" >&2; exit 2; }
          SECS=15; PROBE_ARGS="--cmd-at 3:buy"; EXTRA="--nudge 12:400" ;;
  *) echo "unknown scenario $SCEN" >&2; exit 2 ;;
esac
# The test's own game folder files: the CSJS server.cfg's settings with the scenario's, and a map cycle.
mkdir -p "$OUT/game"
printf 'de_dust2\n' > "$OUT/game/mapcycle.txt"
printf 'sv_lan 1\nmp_timelimit 0\nsv_connect_timeout 180\n' > "$OUT/game/server.cfg"
if [ "$SCEN" = mapchange ]; then
  printf 'de_inferno "\\minplayers\\0\\maxplayers\\8"\nde_dust2\n' > "$OUT/game/mapcycle.txt"
  printf 'sv_lan 1\nmp_timelimit 0.25\nmp_chattime 1\nsv_connect_timeout 180\n' > "$OUT/game/server.cfg"
fi
if [ "$SERVER" = c ]; then
  docker run -d --init --name "$NAME" -p "127.0.0.1:$PORT:27016" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
    --mount "type=bind,src=$OUT/game/mapcycle.txt,dst=/csjs/cstrike/mapcycle.txt,readonly" \
    --mount "type=bind,src=$OUT/game/server.cfg,dst=/csjs/cstrike/server.cfg,readonly" \
    --mount "type=bind,src=$ENGINE,dst=/csjs/xash,readonly" --mount "type=bind,src=$GAMELIB,dst=/csjs/cs_server.so,readonly" \
    --entrypoint /csjs/xash csjs-public-server \
    -game cstrike -rodir /data -dll /csjs/cs_server.so -console +hostname st +maxplayers 4 \
    +sys_ticrate 100 +mp_freezetime $FREEZE +mp_roundtime 1 +map "$MAP" > /dev/null
  sleep 8
else
  # shellcheck disable=SC2086 # EXTRA is a list of arguments
  docker run -d --init --name "$NAME" -p "127.0.0.1:$PORT:27016" --memory 1g -u "$(id -u):$(id -g)" \
    --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$SERVER_BIN,dst=/csrs-server,readonly" \
    --mount "type=bind,src=$GAMELIB,dst=/lib/cs_server.so,readonly" --mount "type=bind,src=$OUT/game,dst=/game,readonly" \
    --mount "type=bind,src=$ROOT/target/i686-unknown-linux-gnu/release/libcsrs_fs_stdio.so,dst=/lib/libcsrs_fs_stdio.so,readonly" \
    --entrypoint /csrs-server csrs-rust-i686 \
    --root /data --game library --library /lib/cs_server.so --fs-stdio /lib/libcsrs_fs_stdio.so --map "$MAP" --listen 0.0.0.0:27016 --maxplayers 4 \
    --max-edicts 2048 --cvar mp_freezetime=$FREEZE --cvar mp_roundtime=1 $EXTRA > /dev/null
  sleep 4
fi
# shellcheck disable=SC2086 # PROBE_ARGS is a list of arguments
timeout $((SECS + 30)) "$ROOT/target/release/csrs-probe" --connect "127.0.0.1:$PORT" --delta "$GAME_DATA/cstrike/delta.lst" \
  --root "$GAME_DATA" --seconds "$SECS" --name st --cmd "jointeam 2" --cmd "joinclass 1" $PROBE_ARGS \
  --out "$OUT/probe.jsonl" > "$OUT/probe.out" 2>&1 || echo "probe: exit $?" >> "$OUT/probe.out"
sleep 1
timeout 30 docker logs "$NAME" > "$OUT/server.log" 2>&1 || true
{
  echo "server $SERVER, scenario $SCEN: $(timeout 10 docker inspect -f '{{.State.Status}} exit {{.State.ExitCode}}' "$NAME")"
  grep -h "stopping\|stuff\|Error" "$OUT/server.log" | head -5 || true
  python3 - "$OUT/probe.jsonl" <<'EOF'
import json, re, sys
n = 0
for line in open(sys.argv[1]):
    j = json.loads(line)
    if j.get("name") == "StuffText":
        m = re.search(r"bytes: \[([^\]]*)\]", j["debug"])
        b = bytes(int(x) for x in m.group(1).split(",")) if m and m.group(1).strip() else b""
        print(f"  stufftext at {j.get('t')}: {b!r}")
        n += 1
print(f"  {n} stufftext")
ev = 0
for line in open(sys.argv[1]):
    j = json.loads(line)
    if j.get("name") in ("Event", "EventReliable") and 4.5 <= (j.get("t") or 0) <= 8.0:
        ev += 1
print(f"  {ev} event messages from 4.5 to 8 s")
EOF
} | tee "$OUT/result.txt"
python3 "$HERE/timeline.py" "$OUT/probe.jsonl" > "$OUT/timeline.txt" || true
