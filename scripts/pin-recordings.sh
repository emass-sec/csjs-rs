#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R10 (review M6): the recordings the comparisons rest on, pinned. refs/recordings.tsv lists every file of each
# pinned recording folder: its path in the repository, size and SHA-256, and the C engine and game library that made
# it (the folder's reference.txt: engine_sha256, game_library_sha256; "unrecorded" where it names none). The rows
# carry names and hashes only; the recordings stay private (gitignored).
#
#   scripts/pin-recordings.sh add <path>...    pin new recordings: a folder (every file in it) or single files (a
#                                              recording folder that also holds other things, such as a browser
#                                              profile); a path already pinned is refused (pins are never rewritten:
#                                              a changed recording is a new recording)
#   scripts/pin-recordings.sh check <path>...  a folder: every file in it pinned and equal, every pin under it
#                                              present; a file: pinned and equal. Exit 1 otherwise
#
# Readers check what they read: the real-library tests by hash (crates/csrs-gamedll/tests/calllog/mod.rs `pinned`),
# scripts/gamedll-m1.sh, s3-replay.sh and s4-replay.sh with `check` before they start.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PINS="$ROOT/refs/recordings.tsv"
mode=${1:?usage: pin-recordings.sh add|check <folder>...}
shift
cd "$ROOT"
rel() { d=$(cd "$1" && pwd); case $d in "$ROOT"/*) echo "${d#"$ROOT"/}";; *) echo "pin-recordings: $1 is not in the repository" >&2; exit 2;; esac; }
field() { v=$(sed -n "s/^$1=//p" "$2/reference.txt" 2>/dev/null | head -1); echo "${v:-unrecorded}"; }
[ -f "$PINS" ] || printf '# path\tsize\tsha256\tengine_sha256\tgame_library_sha256\n' > "$PINS"
bad=0
for f in "$@"; do
  if [ -f "$f" ]; then d="$(rel "$(dirname "$f")")/$(basename "$f")"; ref=$(dirname "$d"); key="^$d	"
  elif [ -d "$f" ]; then d=$(rel "$f"); ref=$d; key="^$d/"
  else echo "pin-recordings: no file or folder $f" >&2; exit 2; fi
  case $mode in
    add)
      if grep -q "$key" "$PINS"; then echo "pin-recordings: $d is already pinned" >&2; exit 1; fi
      eng=$(field engine_sha256 "$ref"); lib=$(field game_library_sha256 "$ref")
      find "$d" -type f | LC_ALL=C sort | while read -r p; do
        printf '%s\t%s\t%s\t%s\t%s\n' "$p" "$(stat -c %s "$p")" "$(sha256sum "$p" | cut -c1-64)" "$eng" "$lib"
      done >> "$PINS"
      echo "pinned $d ($(grep -c "$key" "$PINS") files; engine $eng, library $lib)" ;;
    check)
      grep -q "$key" "$PINS" || { echo "pin-recordings: $d is not pinned" >&2; bad=1; continue; }
      for p in $(find "$d" -type f | LC_ALL=C sort); do
        grep -q "^$p	" "$PINS" || { echo "pin-recordings: $p is not pinned" >&2; bad=1; }
      done
      grep "$key" "$PINS" | while IFS='	' read -r p size sum _; do
        if [ ! -f "$p" ]; then echo "pin-recordings: $p is missing" >&2; echo x
        elif [ "$(stat -c %s "$p")" != "$size" ] || [ "$(sha256sum "$p" | cut -c1-64)" != "$sum" ]; then
          echo "pin-recordings: $p differs from its pin" >&2; echo x
        fi
      done | grep -q x && bad=1
      [ $bad = 0 ] && echo "recording $d: as pinned" ;;
    *) echo "usage: pin-recordings.sh add|check <folder>..." >&2; exit 2 ;;
  esac
done
exit $bad
