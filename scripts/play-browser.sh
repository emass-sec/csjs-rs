#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Start a Chromium browser for a manual play session with its console written to a file that outlives a crashed tab
# (S4 M3, second playtest), and keep that file.
#
# With --enable-logging --v=0 and its own --user-data-dir, Chromium writes every console message (log, warn, error,
# uncaught exceptions) to chrome_debug.log in that profile as it happens (verified with the Playwright image's
# Chromium, 2026-12-13). The browser rewrites the file at its next launch, so this script copies it to
# private/play-logs/browser-<time>.log when the browser exits, and first saves a leftover from an earlier launch
# whose copy did not happen (the script was killed, or the browser handed off and returned at once).
# `scripts/play-browser.sh save` copies the current file now, with the browser still open.
#
# The browser: BROWSER (an executable), else Microsoft Edge on the Windows side under WSL (a Chromium build: the
# same flag is inferred to work, not tested here), else google-chrome, chromium or chromium-browser. The profile is
# its own (Windows: %LOCALAPPDATA%\csrs-play-browser; Linux: ~/.cache/csrs-play-browser), so it runs beside your
# usual browser and keeps its IndexedDB game-file cache between sessions. Nothing in the client changes.
# More players on this machine: PLAY_PROFILE=<name> gives a profile of its own (csrs-play-browser-<name>), so a second
# browser process with its own game-file cache and its own console log (browser-<name>-<time>.log). One terminal each.
# Usage: [PLAY_PROFILE=p2] scripts/play-browser.sh [save] [url]     (default url http://localhost:8080/play)
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/private/play-logs"; mkdir -p "$OUT"
SAVE=""; [ "${1:-}" = save ] && { SAVE=1; shift; }
URL="${1:-http://localhost:8080/play}"
SUFFIX="${PLAY_PROFILE:+-$PLAY_PROFILE}"
case "$SUFFIX" in *[!A-Za-z0-9-]*) echo "PLAY_PROFILE: letters, digits and - only" >&2; exit 2 ;; esac
EDGE="/mnt/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"

if [ -n "${BROWSER:-}" ]; then EXE="$BROWSER"
elif [ -x "$EDGE" ]; then EXE="$EDGE"
else EXE="$(command -v google-chrome || command -v chromium || command -v chromium-browser || true)"
fi
[ -n "$EXE" ] || { echo "no Chromium browser found; set BROWSER" >&2; exit 1; }

case "$EXE" in
  /mnt/[a-z]/*)  # a Windows browser: a Windows profile path for it, the same folder through /mnt for the copies
    LOCAL="$(cmd.exe /c 'echo %LOCALAPPDATA%' 2>/dev/null | tr -d '\r')"
    [ -n "$LOCAL" ] || { echo "could not read %LOCALAPPDATA% through cmd.exe" >&2; exit 1; }
    PROFILE_ARG="$LOCAL\\csrs-play-browser$SUFFIX"; PROFILE="$(wslpath -u "$PROFILE_ARG")" ;;
  *) PROFILE="${XDG_CACHE_HOME:-$HOME/.cache}/csrs-play-browser$SUFFIX"; PROFILE_ARG="$PROFILE" ;;
esac
LOG="$PROFILE/chrome_debug.log"

keep() {  # copy the profile's log under a name from its last change, once per content
  [ -s "$LOG" ] || return 0
  dest="$OUT/browser$SUFFIX-$(date -r "$LOG" +%Y%m%d-%H%M%S).log"
  if [ -e "$dest" ] && cmp -s "$LOG" "$dest"; then return 0; fi
  cp "$LOG" "$dest" && echo "browser console kept: ${dest#"$ROOT"/} ($(grep -c 'CONSOLE' "$dest" || true) console lines)"
}

if [ -n "$SAVE" ]; then keep; exit 0; fi
keep  # a leftover from an earlier launch, before the browser overwrites it
mkdir -p "$PROFILE"
echo "browser: $EXE"
echo "profile: $PROFILE_ARG (console log: chrome_debug.log there; copied to private/play-logs/ when the browser exits)"
"$EXE" --user-data-dir="$PROFILE_ARG" --enable-logging --v=0 --no-first-run --new-window "$URL" || true
# A browser that hands off to an existing instance returns at once: keep waiting while the log still grows.
while :; do
  s1="$(stat -c %s "$LOG" 2>/dev/null || echo 0)"; sleep 5; s2="$(stat -c %s "$LOG" 2>/dev/null || echo 0)"
  [ "$s1" = "$s2" ] && break
done
keep
