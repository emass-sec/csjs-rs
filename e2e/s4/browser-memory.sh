#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4 6c part 5: the long headless browser session, run in several configurations one after another (e2e/s4/browser.sh
# with its guards), to compare the browser's memory growth between the C reference and the Rust server, with the client's
# verbose diagnostics on and off, and with a 4000 MB (baseline) or 8000 MB browser memory limit.
#
# Each configuration is server:verbose:memory[:knob=value,...]:
#   server   c (the Xash engine hosting ReGameDLL) or rust (csrs-server --game library)
#   verbose  v1: developer 1, cl_showerror 1 and the prediction recorder (PREDICTION=1, a pred: report each cycle);
#            v0: none of them (the same console action sets only fps_max 60)
#   memory   the browser container's limit, e.g. 4000m or 8000m
#   knobs    extra browser.sh settings, e.g. CONSOLE_MUTE=1, PAGE_METRICS=0, PROXY=0, PW_DEBUG=pw:protocol, FRAME_DUMP=1;
#            VIEWPORT=WxH, CHROME_ARGS=<flag> (one flag; knobs are split at commas);
#            and, handled here: IDLE=<seconds> (no input after the spawn, only a wait of that long, instead of the walking
#            cycles), FPS=<n> (fps_max n instead of 60), CON=<URI-encoded console commands> (added to the console action)
# Both servers run with mp_roundtime 1 (a round ends every minute) and mp_freezetime 0. The session joins the
# counter-terrorists and then, CYCLES times, walks forward 2 s, turns 1 s and waits 8 s.
#
# Usage: GAME_DATA=... STAGE=... VALVE_ZIP=... [DEADLINE=330] [CYCLES=14] e2e/s4/browser-memory.sh <prefix> <config>...
# Runs: private/s4/net/<prefix>-<server>-<verbose>-<memory>[-<n>]/ (see browser.sh); summary: e2e/s4/browser-memory.py.
set -eu
PREFIX="${1:?prefix}"; shift
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEADLINE="${DEADLINE:-330}"; CYCLES="${CYCLES:-14}"
n=0
for cfg in "$@"; do
  n=$((n + 1))
  server=$(echo "$cfg" | cut -d: -f1); verbose=$(echo "$cfg" | cut -d: -f2); mem=$(echo "$cfg" | cut -d: -f3)
  knobs=$(echo "$cfg" | cut -d: -f4- | tr ',' ' ')
  idle=""; fps=60; con=""; rest=""
  for w in $knobs; do
    case "$w" in IDLE=*) idle="${w#IDLE=}" ;; FPS=*) fps="${w#FPS=}" ;; CON=*) con="%3B${w#CON=}" ;; *) rest="$rest $w" ;; esac
  done
  tag=$knobs; knobs=$rest
  case "$server" in c) game=c; sargs="+mp_roundtime 1" ;; rust) game=library; sargs="--cvar mp_roundtime=1" ;;
    *) echo "server is c or rust: $cfg" >&2; exit 1 ;; esac
  case "$verbose" in v1) cvars="developer%201%3Bcl_showerror%201%3Bfps_max%20$fps$con"; pred=1 ;; v0) cvars="fps_max%20$fps$con"; pred=0 ;;
    *) echo "verbose is v1 or v0: $cfg" >&2; exit 1 ;; esac
  a="wait:4 shot:joined key:Escape wait:1 con:$cvars wait:2 shot:team-menu key:Digit2 wait:2 key:Digit1 wait:3 shot:spawned"
  [ "$pred" = 1 ] && a="$a pred:join"
  k=1; while [ -z "$idle" ] && [ "$k" -le "$CYCLES" ]; do
    a="$a hold:KeyW:2 hold:ArrowRight:1"; [ "$pred" = 1 ] && a="$a pred:p$k"; a="$a wait:8"; k=$((k + 1))
  done
  [ -z "$idle" ] || a="$a wait:$idle"
  a="$a shot:end"
  run="$PREFIX-$server-$verbose-$mem"; [ -z "$tag" ] || run="$run-$n"
  echo "== $(date +%T) $run ($cfg)"
  # shellcheck disable=SC2086 # knobs are NAME=value words
  env GAME="$game" SERVER_ARGS="$sargs" PREDICTION="$pred" METRICS=1 BROWSER_MEM="$mem" DEADLINE="$DEADLINE" STAY=5 \
    ACTIONS="$a" $knobs "$ROOT/e2e/s4/browser.sh" "$run" 2>&1 | grep -E "^== verify|mismatches|watchdog|session-watch|visit-|deadline|exit|min " || true
done
