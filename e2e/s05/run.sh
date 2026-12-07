#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S0.5 scripted session: the unmodified engine loads the spy (crates/csrs-spy) in place of the
# Metamod -> ReGameDLL chain (engine -> spy -> ReGameDLL, the minimal server), and two headless
# browsers (the A0 harness: e2e/a0/{drive.mjs,page.html,work}) play one T and one CT: join, buy,
# walk, jump, duck, shoot, reload, and stay until the round has ended by time and the next one started.
# Everything runs on an --internal Docker network, all containers --rm.
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... e2e/s05/run.sh [run-name]
# Needs: scripts/build-spy.sh, e2e/a0/prepare.sh, target/release/csrs-assets, a staged asset tree.
# Output: e2e/s05/out/<run-name>/ (gitignored): the spy's census.tsv, usermsgs.tsv, messages.jsonl,
# pmove.bin, spy.log; server.log; the two clients' logs.
set -e
{ # one block: sh parses the whole script before running it, so editing it mid-run is safe
: "${GAME_DATA:?}"; : "${STAGE:?}"; : "${VALVE_ZIP:?}"
RUN="${1:-session}"
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../.." && pwd)"; A0="$ROOT/e2e/a0"
OUT="$HERE/out/$RUN"; NET=csrs-s05; SPY="$ROOT/target/i686-unknown-linux-gnu/release"
STAY="${STAY:-120}"; BROWSER_MEM="${BROWSER_MEM:-4500m}"
[ -f "$SPY/libcsrs_spy.so" ] || { echo "build the spy first: scripts/build-spy.sh" >&2; exit 1; }
rm -rf "$OUT"; mkdir -p "$OUT/spy"
docker network inspect "$NET" >/dev/null 2>&1 || docker network create --internal "$NET" >/dev/null
cleanup() { docker stop -t 3 csrs-s05-terrorist csrs-s05-counter csrs-s05-server csrs-s05-assets >/dev/null 2>&1 || true; docker network rm "$NET" >/dev/null 2>&1 || true; }
trap cleanup EXIT
trap 'exit 130' INT TERM

docker run -d -i --rm --name csrs-s05-server --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" --mount "type=bind,src=$SPY,dst=/spy,readonly" \
  -v "$OUT/spy:/out" --entrypoint /csjs/xash csjs-public-server \
  -game cstrike -rodir /data -dll /spy/libcsrs_spy.so -console +hostname s05 +maxplayers 4 +map de_dust2 >/dev/null
server_cmd() { docker exec csrs-s05-server sh -c 'printf "%s\n" "$1" > /proc/1/fd/0' _ "$1"; }
sleep 6
server_cmd "mp_startmoney 16000"; server_cmd "mp_roundtime 1"; server_cmd "mp_freezetime 2"
server_cmd "mp_autoteambalance 0"; server_cmd "mp_limitteams 0"; server_cmd "sv_restart 1"

docker run -d --rm --name csrs-s05-assets --network "$NET" -u "$(id -u):$(id -g)" \
  --mount "type=bind,src=$STAGE,dst=/stage,readonly" \
  --mount "type=bind,src=$ROOT/target/release/csrs-assets,dst=/csrs-assets,readonly" \
  rust:1-bookworm /csrs-assets serve /stage --listen 0.0.0.0:8081 >/dev/null
sleep 2

# player <name> <team key> <buy commands>: one browser, its own profile.
player() {
  name="$1"; team="$2"; buy="$3"
  # Movement and attack are real key and mouse input (default binds, cstrike/gfx/shell/kb_def.lst);
  # buys go through the console (con:). See e2e/a0/drive.mjs for the verbs.
  # The "Game Commencing" restart (3 s after both teams have a player) resets money and inventory,
  # and the buy zone is left within seconds of walking, so buys come 10 s after the class choice
  # (after the restart's respawn) and before any movement (runs 2 and 3). fps_max lowers the
  # software-rendering load of two browsers on one machine.
  actions="wait:4 key:$team wait:2 key:5 wait:10 $buy con:fps_max%2030 wait:1 hold:KeyW:3 key:Space
    hold:ControlLeft:2 hold:KeyA:2 mouse:2 hold:KeyS:2 hold:KeyD:2 mouse:1 key:KeyR wait:3 hold:KeyW:2
    key:Space wait:1 mouse:3 mark:actions_done"
  mkdir -p "$OUT/$name"
  docker run --rm --name "csrs-s05-$name" --network "$NET" -u "$(id -u):$(id -g)" -e HOME=/tmp \
    --memory "$BROWSER_MEM" --memory-swap "$BROWSER_MEM" --shm-size 1g \
    -e VISIT="$name" -e QUERY="ws=ws://csrs-s05-server:27016/ws&assets=http://csrs-s05-assets:8081/&name=$name" \
    -e ACTIONS="$(echo $actions)" -e STAY="$STAY" -e DEADLINE="$((STAY + 240))" -e PROFILE=/out/profile \
    -v "$A0:/harness:ro" -v "$A0/work:/work:ro" -v "$VALVE_ZIP:/zip/valve.zip:ro" -v "$OUT/$name:/out" \
    mcr.microsoft.com/playwright:v1.65.1-noble node /harness/drive.mjs > "$OUT/$name.jsonl" 2> "$OUT/$name.err" || true
}
player terrorist 1 "con:ak47 con:vesthelm con:primammo" & P1=$!
sleep 5
player counter 2 "con:m4a1 con:vesthelm con:primammo" & P2=$!
wait $P1 $P2
sleep 3   # at least one more StartFrame flush after the clients leave
docker logs csrs-s05-server 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$OUT/server.log" || true
grep -h '"visit-playable"\|"visit-end"\|"mark"\|"kind":"error"\|start-failed\|pageerror' "$OUT"/*.jsonl | cut -c1-240 || true
tail -1 "$OUT/spy/census.tsv"; tail -1 "$OUT/spy/usermsgs.tsv"
exit
}
