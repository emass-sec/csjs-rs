#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Public-repo hygiene check for staged changes (BUILD-PLAN.md section 2, rule 4).
# Flags: personal paths, e-mail addresses, IPv4 addresses other than loopback,
# 0.0.0.0, the RFC 5737 documentation ranges and two checked ReGameDLL versions (5.30.0.0, the reference's own;
# 5.30.0.814, the pinned release tag; docs/zbot-audit.md), private keys, cloud key prefixes, .env/.tfvars files, game-file
# extensions, large or binary files, and (staged mode) a commit identity that is not a GitHub no-reply address or a missing push guard. Extra private patterns (hostnames,
# project ids) are read from private/hygiene-patterns.txt, which is gitignored,
# so the patterns themselves are never committed.
# Usage: scripts/hygiene.sh            (staged changes)
#        scripts/hygiene.sh --all      (every tracked file)
set -u
cd "$(dirname "$0")/.."
if [ "${1:-}" = --all ]; then FILES=$(git ls-files); ADDED=$(git ls-files -z | xargs -0 cat 2>/dev/null)
else FILES=$(git diff --cached --name-only --diff-filter=AM); ADDED=$(git diff --cached -U0 | grep '^+' | grep -v '^+++'); fi
fail=0
flag() { echo "HYGIENE: $1"; fail=1; }
printf '%s\n' "$ADDED" | grep -nE '/home/[a-z]|/Users/[A-Za-z]|C:\\Users' && flag "personal path"
printf '%s\n' "$ADDED" | grep -noE '[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}' | grep -vE 'noreply@anthropic\.com|@zip\.js|@csjs/|sourceengine@valvesoftware\.com' && flag "e-mail address"
printf '%s\n' "$ADDED" | grep -oE '\b([0-9]{1,3}\.){3}[0-9]{1,3}\b' | grep -vE '^(127\.0\.0\.1|0\.0\.0\.0|192\.0\.2\.[0-9]+|198\.51\.100\.[0-9]+|203\.0\.113\.[0-9]+|5\.30\.0\.0|5\.30\.0\.814)$' | sort -u | sed 's/^/  ip-like: /' | grep . && flag "IPv4-like string (check it is a version number)"
printf '%s\n' "$ADDED" | grep -nE 'BEGIN [A-Z ]*PRIVATE KEY|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{20,}|xox[bp]-|sk-[A-Za-z0-9]{20,}' && flag "secret-like token"
if [ -f private/hygiene-patterns.txt ]; then
  printf '%s\n' "$ADDED" | grep -niF -f private/hygiene-patterns.txt && flag "private pattern"
fi
# The identity of the commit about to be made: GitHub no-reply addresses only (history rewrite of 2026-12-18,
# docs/publication-audit.md section 8). The address itself is never printed.
if [ "${1:-}" != --all ]; then
  for v in GIT_AUTHOR_IDENT GIT_COMMITTER_IDENT; do
    git var "$v" 2>/dev/null | sed 's/.*<\(.*\)>.*/\1/' | grep -qE '^[0-9]+\+[A-Za-z0-9-]+@users\.noreply\.github\.com$' ||
      flag "$v is not a GitHub no-reply address (git config user.email)"
  done
  # Git never installs hooks on clone: refuse commits until the push guard is in place in this clone.
  hook=$(git rev-parse --git-path hooks/pre-push)
  [ "$(git config core.hooksPath)" = scripts/git-hooks ] || cmp -s "$hook" scripts/git-hooks/pre-push ||
    flag "push guard not installed or outdated: cp scripts/git-hooks/pre-push $hook"
fi
for f in $FILES; do
  case "$f" in
    *.env|.env*|*.tfvars) flag "env/tfvars file: $f" ;;
    *.bsp|*.wad|*.mdl|*.spr|*.wav|*.zip|*.pcap|*.dem) flag "game/capture file type: $f" ;;
  esac
  [ -f "$f" ] || continue
  size=$(wc -c < "$f"); [ "$size" -gt 524288 ] && flag "large file ($size B): $f"
  case "$f" in Cargo.lock|*/Cargo.lock|LICENSE|licenses/*) continue ;; esac
  grep -qI . "$f" || flag "binary file: $f"
done
[ $fail = 0 ] && echo "hygiene: clean ($(printf '%s\n' "$FILES" | grep -c .) files)"
exit $fail
