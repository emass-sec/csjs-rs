#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Splits the spy's pmove.bin into maps (server time goes back at a level change) and summarises the
player's movement on each: PM_Move calls, distance moved, jumps (on ground -> off ground with the jump
button), ducked calls, top horizontal speed, and the stuck-check / zero-frametime cases.

Usage: pm-segments.py <spy dir>   (record layout: crates/csrs-spy/src/record.rs, `pm` and `pm_record`)
"""
import math
import struct
import sys
from pathlib import Path

HEAD = 592
CMD_SIZE = 52
PHYSINFO = 256
MOVEVARS = 160
HULLS = 96
BEFORE = 12
CMD = BEFORE + HEAD
AFTER = CMD + CMD_SIZE + 8 + PHYSINFO + MOVEVARS + HULLS
H_ORIGIN, H_VELOCITY, H_FLAGS = 56, 92, 184
C_BUTTONS = 30
IN_JUMP, IN_DUCK = 1 << 1, 1 << 2
FL_DUCKING = 1 << 14
FL_ONGROUND = 1 << 9


def main():
    data = (Path(sys.argv[1]) / "pmove.bin").read_bytes()
    assert data[:8] == b"CSRSPM01", "not a pmove.bin"
    size = struct.unpack_from("<I", data, 8)[0]
    recs = [data[12 + i * size: 12 + (i + 1) * size] for i in range((len(data) - 12) // size)]
    maps, cur, last_t = [], [], None
    for r in recs:
        t = struct.unpack_from("<f", r, 8)[0]
        if last_t is not None and t + 5 < last_t:
            maps.append(cur)
            cur = []
        cur.append(r)
        last_t = t
    maps.append(cur)
    print("| map | PM_Move calls | server time | distance moved | jumps | ducked calls | top speed |")
    print("|---|---:|---|---:|---:|---:|---:|")
    for n, m in enumerate(maps, 1):
        dist, jumps, ducked, top = 0.0, 0, 0, 0.0
        for r in m:
            ob = struct.unpack_from("<3f", r, BEFORE + H_ORIGIN)
            oa = struct.unpack_from("<3f", r, AFTER + H_ORIGIN)
            va = struct.unpack_from("<3f", r, AFTER + H_VELOCITY)
            d = math.dist(ob, oa)
            if d < 64:  # a teleport (spawn, ent_fire control) is not movement
                dist += d
            # onground itself is -1 before every call in multiplayer (sv_pmove.c:549); FL_ONGROUND is kept.
            on = struct.unpack_from("<i", r, BEFORE + H_FLAGS)[0] & FL_ONGROUND
            btn = struct.unpack_from("<H", r, CMD + C_BUTTONS)[0]
            # A jump: jump held, on ground before, moving up after (the spy's `jump` tag also checks that the
            # button was newly pressed; this count can include a held button's first call only, as PM_Jump
            # refuses a held one).
            if on and btn & IN_JUMP and va[2] > 0:
                jumps += 1
            if struct.unpack_from("<i", r, AFTER + H_FLAGS)[0] & FL_DUCKING:
                ducked += 1
            top = max(top, math.hypot(va[0], va[1]))
        t0 = struct.unpack_from("<f", m[0], 8)[0]
        t1 = struct.unpack_from("<f", m[-1], 8)[0]
        print(f"| {n} | {len(m)} | {t0:.1f}-{t1:.1f} s | {dist:.0f} | {jumps} | {ducked} | {top:.0f} |")


if __name__ == "__main__":
    main()
