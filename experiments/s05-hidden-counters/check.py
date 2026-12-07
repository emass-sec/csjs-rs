#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Offline check of the reconstruction model for ReGameDLL's two unreadable movement statics against
format v2 recordings (docs/pmove-format.md). Reads only query metadata: no game data is printed.

rgStuckCheckTime[player][server] (pm_shared.cpp:1723): set to the Sys_FloatTime result when a stuck check
passes its 0.05 s throttle; a passed check is visible as a PM_StuckTouch query after the Sys_FloatTime query.
iSkipStep (pm_shared.cpp:173): one process-wide counter for wading steps; a wading step is a RandomLong(0,1)
query followed by a pl_wade sound, or by no sound when the step was skipped.

Usage: check.py <pmove-v2.bin>...  (each file is one server process, so both statics start at 0)."""
import struct
import sys

TPP, SYSTIME, STUCKTOUCH, POINTCONTENTS, RANDOMLONG, PLAYSOUND = 3, 7, 8, 9, 14, 24
F32 = struct.Struct('<f')


def to_f32(x):
    return F32.unpack(F32.pack(x))[0]


def calls(path):
    b = open(path, 'rb').read()
    assert b[:8] == b'CSRSPM02', path
    i, cur = 8, None
    while i + 6 <= len(b):
        k, n = struct.unpack_from('<HI', b, i)
        p = b[i + 6:i + 6 + n]
        i += 6 + n
        if k == 0x10:
            cur = {'entry': p[4], 'player': struct.unpack_from('<i', p, 13)[0], 'q': []}
        elif k == 0x11 and cur:
            cur['server'] = struct.unpack_from('<i', p, 4)[0]
            cur['waterlevel'] = struct.unpack_from('<i', p, 228)[0]
        elif k == 0x20 and cur:
            fn, depth = struct.unpack_from('<HB', p, 4)
            al = struct.unpack_from('<H', p, 12)[0]
            args = p[14:14 + al]
            rl = struct.unpack_from('<H', p, 14 + al)[0]
            res = p[16 + al:16 + al + rl]
            cur['q'].append((fn, args, res))
        elif k == 0x3F and cur:
            if cur['entry'] == 1:
                yield cur
            cur = None


def check(path):
    last = {}  # (player, server) -> float stored by the game
    stuck = ok_f32 = ok_f64 = 0
    wade = []
    for c in calls(path):
        q = c['q']
        fns = [x[0] for x in q]
        if SYSTIME in fns:
            t = struct.unpack('<d', q[fns.index(SYSTIME)][2][:8])[0]
            passed = STUCKTOUCH in fns
            key = (c['player'], c['server'])
            prev = last.get(key, 0.0)
            # The game's local fTime is real_t (float); with x87 excess precision it may stay a double.
            pred_f32 = not (prev >= to_f32(t) - 0.05)
            pred_f64 = not (prev >= t - 0.05)
            stuck += 1
            ok_f32 += pred_f32 == passed
            ok_f64 += pred_f64 == passed
            if passed:
                last[key] = to_f32(t)
        # A footstep is the RandomLong(0, 1) in PM_PlayStepSound (its only use with that range). The step type is
        # chosen from the waterlevel PM_CategorizePosition computed in the same call, so it is read from what follows:
        # a pl_wade sound is a played wading step, no sound at all a skipped one (only wading steps are skipped when
        # footsteps are on), any other sound a step of another type.
        for j, (fn, args, res) in enumerate(q):
            if fn == RANDOMLONG and struct.unpack_from('<ii', args) == (0, 1):
                nxt = q[j + 1] if j + 1 < len(q) else (None, b'', b'')
                if nxt[0] == RANDOMLONG:
                    continue  # the tile step's extra RandomLong(0, 4) (pm_shared.cpp:251): not a wading step
                if nxt[0] != PLAYSOUND:
                    wade.append(False)
                elif b'pl_wade' in nxt[1]:
                    wade.append(True)
    # Model: counter 0 skips and becomes 1; 1 and 2 play and count up; 3 plays and resets to 0.
    n, mism = 0, 0
    for played in wade:
        expect = n != 0
        mism += expect != played
        n = 0 if n == 3 else n + 1
    print(f'{path}: stuck checks {stuck}: throttle model matches {ok_f32} (fTime as float) / {ok_f64} (as double); '
          f'wading steps {len(wade)}: skip pattern mismatches {mism}')


for p in sys.argv[1:]:
    check(p)
