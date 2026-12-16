#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The PT phase 2 bot session (docs/playtest-pt2.md): scripts/play-local.sh on the Rust server with the unmodified
# ReGameDLL and its zBot. On de_dust2, with the bots filling and balancing the teams by themselves (bot_quota,
# auto-team join, mp_autoteambalance), $16,000 start money, a short freeze time, lag compensation on, and no duel
# placement. The game files come from this machine: the zBot stage (standard radio and the bot chatter) with the
# standard stage's objects behind it. Recording, metrics, the console and the end-of-session report are play-local's.
# Env: BOTS (default 8), BOT_DIFFICULTY (0 easy, 1 normal, 2 hard, 3 expert; default 1), MAXPLAYERS (default 16:
# bots and people share the slots, and zBot keeps one free for a joining player, so BOTS + people + 1 must fit),
# FREEZETIME (seconds, default 1), UNLAG (sv_unlag, default 1), PLAY_GAME_DIR (default private/s9/game-zbot), and
# play-local.sh's own: CAPTURE=1 (the proxy's capture of both directions), PLAY_MAX_S.
# SERVER=c (default rust): the same session on the original C image (play-local.sh), for the movement comparison
# (docs/playtest-pt2.md, "Movement anomaly"). C has no recording, metrics or move log; CAPTURE=1 gives both servers
# the same view from the network. The image's own server.cfg also sets sv_lan 1 (address checks and the authid text
# only, sv_client.c:268, :809), which the Rust session does not.
# During the session (scripts/play-console.sh "<line>"): "bot_quota 6" changes the count; "bot_difficulty 2" then
# "bot_kick" replaces the bots at the new difficulty (zBot reads it when a bot is added).
# Usage: [BOTS=8] [BOT_DIFFICULTY=1] scripts/play-pt2.sh
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BOTS="${BOTS:-8}"; BOT_DIFFICULTY="${BOT_DIFFICULTY:-1}"; MAXPLAYERS="${MAXPLAYERS:-16}"; FREEZETIME="${FREEZETIME:-1}"
UNLAG="${UNLAG:-1}"; SERVER="${SERVER:-rust}"
case "$SERVER" in rust|c) ;; *) echo "SERVER is rust or c" >&2; exit 2 ;; esac
case "$BOTS$BOT_DIFFICULTY$MAXPLAYERS$FREEZETIME$UNLAG" in *[!0-9]*) echo "BOTS, BOT_DIFFICULTY, MAXPLAYERS, FREEZETIME, UNLAG: numbers" >&2; exit 2 ;; esac
[ "$BOT_DIFFICULTY" -le 3 ] || { echo "BOT_DIFFICULTY is 0 to 3" >&2; exit 2; }
[ "$MAXPLAYERS" -le 32 ] && [ $((BOTS + 2)) -le "$MAXPLAYERS" ] || { echo "MAXPLAYERS ($MAXPLAYERS, at most 32) must hold BOTS ($BOTS), one player and zBot's free slot" >&2; exit 2; }
export PLAY_GAME_DIR="${PLAY_GAME_DIR:-$ROOT/private/s9/game-zbot}"
[ -f "$PLAY_GAME_DIR/game_init.cfg" ] && [ -f "$PLAY_GAME_DIR/BotProfile.db" ] || { echo "no zBot profile folder at $PLAY_GAME_DIR (configs/README.md)" >&2; exit 1; }
[ -f "$ROOT/csrs-a0-stage-zbot/m/latest.json" ] || { echo "no zBot stage at csrs-a0-stage-zbot" >&2; exit 1; }
export PLAY_MOVELOG="${PLAY_MOVELOG-1}"
export SERVER STAGE="$ROOT/csrs-a0-stage-zbot" ASSET_OBJECTS="$ROOT/csrs-a0-stage" PLAY_MAXPLAYERS="$MAXPLAYERS"
# The profile folder has no server.cfg, so these stand (the engine runs server.cfg after them, host.c:1450).
export PLAY_CVARS="--cvar mp_startmoney=16000 --cvar mp_freezetime=$FREEZETIME --cvar mp_timelimit=0 --cvar mp_autoteambalance=1 \
--cvar sv_unlag=$UNLAG --cvar bot_quota=$BOTS --cvar bot_difficulty=$BOT_DIFFICULTY --cvar bot_join_after_player=0 \
--cvar bot_join_team=any --cvar bot_chatter=normal ${PLAY_CVARS:-}"
# C sleeps while no person is connected (host.c:463), so its bots would wait; the Rust engine has no such mode. And C
# prints the game's log lines (joins, hits, rounds: the monitor's) only with logging on (sv_log.c:104-128); no file.
[ "$SERVER" = c ] && PLAY_CVARS="$PLAY_CVARS --cvar sv_hibernate_when_empty=0 --cvar mp_logfile=0 --cvar log=on"
exec "$ROOT/scripts/play-local.sh" local de_dust2
