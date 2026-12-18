#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S1 golden-message check: compares the eight HUD messages of two spy recordings.

Usage: golden-check.py <rust spy dir> <reference spy dir> [<more reference spy dirs>...]
Each dir holds the spy's usermsgs.tsv and messages.jsonl (e2e/s1/run.sh with SPY=1, or S0.5 runs).
Prints Markdown. Exit status 1 if any message fails.

Per message:
- id and registered size must be equal in both recordings;
- payloads are compared as wire bytes (a byte argument of -1 and of 255 are the same 0xff);
- every distinct payload the Rust library sent (destination and arguments) is classed as
  "exact" (the reference sent the same), "same shape" (same argument types, other values: a different
  situation, such as another player index or team), or "MISMATCH" (other argument types or count);
- WeaponList: the signon list (destination INIT) must be identical, in order.
A message passes when the ids and sizes agree, it was sent, and it has no MISMATCH payload.
"""
import json
import sys
from pathlib import Path

SLICE = ["ResetHUD", "InitHUD", "Health", "CurWeapon", "WeaponList", "SetFOV", "TeamInfo", "ScoreInfo"]
DEST = {0: "BROADCAST", 1: "ONE", 2: "ALL", 3: "INIT", 4: "PVS", 5: "PAS", 8: "ONE_UNRELIABLE"}


def load(d):
    d = Path(d)
    regs = {}
    for line in (d / "usermsgs.tsv").read_text().splitlines()[1:]:
        f = line.split("\t")
        if len(f) >= 3 and f[0].lstrip("-").isdigit():
            regs[f[1]] = (int(f[0]), int(f[2]))
    msgs = [json.loads(l) for l in (d / "messages.jsonl").read_text().splitlines() if l.strip()]
    return regs, msgs


def wire(a):
    """An argument as the engine writes it (docs/golden-messages.md, wire encoding): byte and char cut
    to 8 bits, short and entity to 16, long to 32; angle and coord as recorded."""
    kind, v = a
    if kind in ("byte", "char"):
        return (kind, int(v) & 0xFF)
    if kind in ("short", "entity"):
        return (kind, int(v) & 0xFFFF)
    if kind == "long":
        return (kind, int(v) & 0xFFFFFFFF)
    return (kind, v)


def key(m):
    return (m["dest"], tuple(wire(a) for a in m["args"]))


def shape(m):
    return tuple(a[0] for a in m["args"])


def fmt(k):
    dest, args = k
    return f"{DEST.get(dest, dest)} [{', '.join(repr(a[1]) for a in args)}]"


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    regs, msgs = load(sys.argv[1])
    refs = [load(d) for d in sys.argv[2:]]
    ref_regs = refs[0][0]
    ref_msgs = [m for _, ms in refs for m in ms]
    failed = False
    print("| message | id (rust / ref) | size (rust / ref) | sent (rust / ref) | distinct payloads (rust) | exact | same shape | mismatch | result |")
    print("|---|---|---|---|---:|---:|---:|---:|---|")
    details = []
    for name in SLICE:
        ours = [m for m in msgs if m["name"] == name]
        theirs = [m for m in ref_msgs if m["name"] == name]
        rid, rsize = regs.get(name, (None, None))
        cid, csize = ref_regs.get(name, (None, None))
        ref_keys = {key(m) for m in theirs}
        ref_shapes = {shape(m) for m in theirs}
        distinct = {}
        for m in ours:
            distinct.setdefault(key(m), m)
        exact = [k for k in distinct if k in ref_keys]
        same = [k for k, m in distinct.items() if k not in ref_keys and shape(m) in ref_shapes]
        bad = [k for k, m in distinct.items() if k not in ref_keys and shape(m) not in ref_shapes]
        ok = rid == cid and rsize == csize and ours and not bad
        if name == "WeaponList":
            a = [key(m) for m in ours if m["dest"] == 3]
            b = [key(m) for m in refs[0][1] if m["name"] == name and m["dest"] == 3]
            # One signon list per map: compare the first.
            a, b = a[:29], b[:29]
            same_list = a == b
            ok = ok and same_list
            details.append(f"- WeaponList signon list ({len(a)} entries): {'identical to the reference, in order' if same_list else 'DIFFERS from the reference'}")
        failed |= not ok
        print(f"| {name} | {rid} / {cid} | {rsize} / {csize} | {len(ours)} / {len(theirs)} | {len(distinct)} | {len(exact)} | {len(same)} | {len(bad)} | {'pass' if ok else 'FAIL'} |")
        for k in same:
            details.append(f"- {name}: same shape, other values: {fmt(k)}")
        for k in bad:
            details.append(f"- {name}: **MISMATCH**: {fmt(k)}")
    print()
    for d in details:
        print(d)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
