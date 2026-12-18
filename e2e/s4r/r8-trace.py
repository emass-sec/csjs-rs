#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# S4-R R8: the victim's view and animation state around its respawn, from a combat run (e2e/s4/combat.sh,
# head-aim.sh) with SPY=1 on C (the spy's call log, spy/calllog.jsonl) or ANIMTRACE=1 on Rust (csrs-gamedll's
# animtrace, anim-trace.jsonl, the same records): each PlayerPreThink (state before), CmdStart (state before,
# and the command's msec and view angles), PlayerPostThink (state after) and UpdateClientData (state when its client's
# frame is built, after the engine wrote svc_setangle and reset fixangle), with the server frame number and time.
# The spawns are the records where fixangle turns on with the player alive (Spawn sets it), or it jumps while alive; RESPAWN picks one (default
# 2: the first is the spawn after joining a team, the second the round restart when the game commences, the one the
# earlier blend reports looked at). Two runs side by side (C first, then Rust) print the first record where the two
# differ in any compared field.
# Usage: [RESPAWN=2] [BEFORE=6] [AFTER=40] e2e/s4r/r8-trace.py <run dir> [<run dir>]
import json
import os
import re
import struct
import sys

BEFORE = int(os.environ.get('BEFORE', 6))
AFTER = int(os.environ.get('AFTER', 40))
FNS = {'dll.PlayerPreThink': 'a', 'dll.CmdStart': 'a', 'dll.PlayerPostThink': 'r', 'dll.UpdateClientData': 'a'}
SHORT = {'dll.PlayerPreThink': 'pre', 'dll.CmdStart': 'cmd', 'dll.PlayerPostThink': 'post', 'dll.UpdateClientData': 'ucd'}


def victim_number(run):
    for line in open(os.path.join(run, 'probe-victim.jsonl')):
        r = json.loads(line)
        if r.get('name') == 'ServerData':
            return int(re.search(r'playernum: (\d+)', r['debug']).group(1)) + 1
    raise SystemExit(f'{run}: no ServerData in probe-victim.jsonl')


def cmd_fields(hexs):
    """usercmd_t (i386, crates/csrs-delta/src/layout.rs): msec at 2, view angles at 4."""
    b = bytes.fromhex(hexs)
    return b[2], struct.unpack_from('<3f', b, 4)


def records(run, player=None):
    """(frame, time, call, state, (msec, view angles) or None) for the victim (or entity `player`), in log order."""
    me = f'{player or victim_number(run)}.'
    out, frame, t, post = [], None, None, None
    path = os.path.join(run, 'spy', 'calllog.jsonl')
    for line in open(path if os.path.exists(path) else os.path.join(run, 'anim-trace.jsonl')):
        if line.startswith('{"k":"frame"'):
            j = json.loads(line)
            frame, t = j['n'], j['t']
            continue
        if '"dll.Player' not in line and '"dll.CmdStart"' not in line and '"dll.UpdateClientData"' not in line:
            continue
        j = json.loads(line)
        fn, k = j.get('fn'), j['k']
        if fn not in FNS:
            continue
        mine = str(j.get('a', {}).get('e', '')).startswith(me)
        if fn == 'dll.PlayerPostThink':
            # The state after: on the exit line of a call with nested calls (matched by depth), else on the call line.
            if k == 'enter':
                post = j['d'] if mine else None
                continue
            if k == 'exit' and post != j['d']:
                continue
            if k == 'call' and not mine:
                continue
            post = None
            an = j.get('r', {}).get('an')
        else:
            if k == 'exit' or not mine:
                continue
            an = j['a'].get('an')
        if an is None:
            continue
        cmd = cmd_fields(j['a']['cmd']) if fn == 'dll.CmdStart' and 'cmd' in j['a'] else None
        out.append((frame, t, SHORT[fn], an, cmd))
    return out


def spawns(recs):
    """The records where the player spawned: fixangle turns on with it alive, or (when fixangle was set and cleared
    between two of its records, as at a round restart on the Rust server) it is alive and moved more than 32 units, or
    its sequence was reset to 1."""
    def jump(i):
        a, b = recs[i][3], recs[i - 1][3]
        return a['dead'] == 0 and b['dead'] == 0 and max(abs(x - y) for x, y in zip(a['org'], b['org'])) > 32
    def reset(i):
        # Spawn resets the sequence (to 1 here; 19 while standing with a weapon), also on the same spot.
        a, b = recs[i][3], recs[i - 1][3]
        return a['seq'] == 1 and b['seq'] != 1 and b['dead'] == 0
    return [i for i in range(1, len(recs))
            if recs[i][3]['dead'] == 0 and ((recs[i][3]['fix'] and not recs[i - 1][3]['fix']) or jump(i) or reset(i))]


def respawn(recs):
    found = spawns(recs)
    k = int(os.environ.get('RESPAWN', 2))
    if len(found) < k:
        raise SystemExit(f'only {len(found)} spawns in the trace')
    return found[k - 1]


def fmt(r, f0):
    frame, t, fn, an, cmd = r
    c = f' cmd msec {cmd[0]:3} view [{cmd[1][0]:.2f},{cmd[1][1]:.2f}]' if cmd else ''
    return (f'f{frame - f0:+4d} t={t:9.4f} {fn:4} fix {an["fix"]} ang [{an["ang"][0]:.2f},{an["ang"][1]:.2f}] '
            f'vang [{an["vang"][0]:.2f},{an["vang"][1]:.2f}] gait {an["gait"]} seq {an["seq"]} bl0 {an["bl0"]:3} '
            f'dead {an["dead"]} org [{an["org"][0]:.1f},{an["org"][1]:.1f},{an["org"][2]:.1f}]{c}')


def window(run):
    recs = records(run)
    at = respawn(recs)
    print(f'{run}: spawns at ' + ', '.join(f'frame {recs[i][0]} t={recs[i][1]:.3f}' for i in spawns(recs)))
    return recs[max(0, at - BEFORE):at + AFTER], recs[at][0]


def key(r):
    """What two servers are compared on: the call, fixangle, angles, v_angle, gait, sequence, blend, deadflag and the
    command's view angles (frames, times and origins are left out: the spawn need not fall on the same frame)."""
    frame, t, fn, an, cmd = r
    return (fn, an['fix'], tuple(round(x, 2) for x in an['ang']), tuple(round(x, 2) for x in an['vang']), an['gait'], an['seq'],
            an['bl0'], an['dead'], tuple(round(x, 2) for x in cmd[1]) if cmd else None)


if __name__ == '__main__':
    assert cmd_fields('64000a00' + struct.pack('<3f', 1.0, 90.0, 0.0).hex() + '00' * 36) == (10, (1.0, 90.0, 0.0))
    wins = []
    for run in sys.argv[1:]:
        w, f0 = window(run)
        wins.append(w)
        print(f'== {run}: victim entity {victim_number(run)}, respawn at frame {f0} (frames below relative to it)')
        for r in w:
            print('  ' + fmt(r, f0))
    if len(wins) == 2:
        # Aligned at the respawn record (index BEFORE in each window).
        for k, (a, b) in enumerate(zip(wins[0], wins[1])):
            if key(a) != key(b):
                print(f'first difference at record {k - BEFORE:+d} from the respawn:\n  {sys.argv[1]}: {key(a)}\n  {sys.argv[2]}: {key(b)}')
                break
        else:
            print('no difference in the window')
