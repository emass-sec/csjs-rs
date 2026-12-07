#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Play locally in your own browser with one of three asset paths:
#   zip    the stock path: the whole valve.zip (NEXT_PUBLIC_CSJS_ASSET_DELIVERY=archive)
#   local  on-demand files from `csrs-assets serve` on this machine (http://127.0.0.1:8081/)
#   r2     on-demand files from R2 behind the assets host (URL from private/play.env)
# Usage: scripts/play-local.sh <zip|local|r2> [map]     then open http://localhost:8080/play
# Starts: the unmodified game server (csjs-public-server, WebSocket on 127.0.0.1:27016),
# for `local` the asset server, and the fork clone's website (Next dev) on 127.0.0.1:8080.
# Port 8080 matters for r2: the bucket's CORS rules allow http://localhost:8080. Open the page
# as localhost (not 127.0.0.1), or the origin will not match.
# Ctrl-C stops everything this script started.
# Env (optional): GAME_DATA, VALVE_ZIP, STAGE, CLONE, CSRS_R2_ASSET_URL.
set -euo pipefail
MODE="${1:?usage: scripts/play-local.sh <zip|local|r2> [map]}"; MAP="${2:-de_dust2}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GAME_DATA="${GAME_DATA:-$HOME/code/csjs/website/public/game-data}"
VALVE_ZIP="${VALVE_ZIP:-$HOME/code/csjs/website/public/valve.zip}"
STAGE="${STAGE:-$HOME/csrs-a0-stage}"
CLONE="${CLONE:-$ROOT/private/csjs-fork}"
[ -f "$ROOT/private/play.env" ] && . "$ROOT/private/play.env"

case "$MODE" in
  zip)   DELIVERY=archive;  ASSETS="/assets/" ;;
  local) DELIVERY=manifest; ASSETS="http://127.0.0.1:8081/" ;;
  r2)    DELIVERY=manifest; ASSETS="${CSRS_R2_ASSET_URL:?set CSRS_R2_ASSET_URL in private/play.env (https://<assets-host>/)}" ;;
  *) echo "unknown mode $MODE (zip, local or r2)" >&2; exit 2 ;;
esac
[ -f "$GAME_DATA/cstrike/maps/$MAP.bsp" ] || { echo "no $MAP.bsp in $GAME_DATA" >&2; exit 1; }

# valve.zip: needed for zip, and kept as the fallback (D6) in the other modes. The clone's
# website/public/valve.zip is gitignored; a symlink avoids a second 422 MB copy.
[ -e "$CLONE/website/public/valve.zip" ] || ln -s "$VALVE_ZIP" "$CLONE/website/public/valve.zip"
# Website dependencies and the client package (website imports @csjs/client from game/client/dist).
[ -d "$CLONE/website/node_modules" ] || (cd "$CLONE" && pnpm install --frozen-lockfile)
[ -f "$CLONE/game/client/dist/index.js" ] || (cd "$CLONE/game/client" && pnpm build)

PIDS=()
cleanup() {
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
  docker stop -t 2 csrs-play-server >/dev/null 2>&1 || true
}
trap cleanup EXIT INT TERM

docker run -d -i --rm --name csrs-play-server -p 127.0.0.1:27016:27016 \
  --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" csjs-public-server \
  +hostname csrs-local +maxplayers 4 +map "$MAP" >/dev/null
echo "server: ws://localhost:27016/ws ($MAP); logs: docker logs -f csrs-play-server"

if [ "$MODE" = local ]; then
  [ -f "$STAGE/m/latest.json" ] || { echo "no staged tree in $STAGE (csrs-assets stage)" >&2; exit 1; }
  "$ROOT/target/release/csrs-assets" serve "$STAGE" --listen 127.0.0.1:8081 --log "$ROOT/private/play-assets.log" &
  PIDS+=($!)
  echo "assets: $ASSETS (request log: private/play-assets.log)"
fi

echo "website: http://localhost:8080/play  (mode $MODE, assets $ASSETS)"
cd "$CLONE/website"
NEXT_PUBLIC_CSJS_SERVER_URL=ws://localhost:27016/ws \
NEXT_PUBLIC_CSJS_ASSET_DELIVERY="$DELIVERY" NEXT_PUBLIC_CSJS_ASSET_URL="$ASSETS" \
  pnpm exec next dev --hostname 127.0.0.1 --port 8080 &
PIDS+=($!)
wait "${PIDS[-1]}"
