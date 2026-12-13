#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 6c part 5: the round-relevant messages each probe of e2e/s4/rounds.sh decoded, as one timeline per probe, and
the C and Rust sessions compared kind by kind (times differ between any two live sessions; order and content are
compared).

Per probe: events (svc_event, svc_event_reliable, by event script name from the resource list, with every argument
sent), svc_roomtype, svc_setangle, and the user messages that mark rounds, deaths and respawns (TextMsg, SendAudio,
RoundTime, ResetHUD, DeathMsg, TeamScore, StatusIcon, BombDrop, BombPickup).

Two comparisons: the exact sequence (order included), and per round (the timeline cut at each
events/decal_reset.sc, which every new round plays) the multiset of rows. Within a round the order of reliable and
unreliable messages depends on the netchan (a reliable message waits while another is unacknowledged), so the
multiset is the comparison that holds between two live sessions. It masks only what is random or clock-dependent:
the round-start radio line (ReGameDLL picks one at random) and RoundTime values other than a full round.

Usage: e2e/s4/rounds-compare.py <rust run dir> <c run dir> [--show]
"""
import collections
import json
import re
import sys

USER = {"TextMsg", "SendAudio", "RoundTime", "ResetHUD", "DeathMsg", "TeamScore", "BombDrop", "BombPickup"}


def text(nums):
    return bytes(int(x) for x in nums.split(",") if x.strip()).decode("latin-1")


def strings(body):
    """The NUL-terminated strings and stray bytes of a user message body."""
    out, cur = [], bytearray()
    for b in body:
        if b == 0:
            out.append(cur.decode("latin-1"))
            cur = bytearray()
        else:
            cur.append(b)
    if cur:
        out.append("+" + cur.hex())
    return out


def timeline(path):
    events, users, rows = {}, {}, []
    for line in open(path):
        d = json.loads(line)
        if "name" not in d:
            continue
        n, dbg, t = d["name"], d["debug"], d.get("t")
        if n == "ResourceList":
            for m in re.finditer(r"Resource \{ kind: 5, name: Text \{ bytes: \[([0-9, ]*)\], terminated: true \}, index: (\d+)", dbg):
                events[int(m.group(2))] = text(m.group(1))
        elif n == "RegisterUserMessage":
            m = re.search(r"id: (\d+), size: (-?\d+), name: Text \{ bytes: \[([0-9, ]*)\]", dbg)
            users[int(m.group(1))] = text(m.group(3))
        elif n == "EventReliable":
            m = re.search(r"index: (\d+), delay: (\w+(?:\(\d+\))?), args: \[(.*)\] \}", dbg)
            rows.append((t, "event-reliable", f"{events.get(int(m.group(1)), m.group(1))} delay {m.group(2)} args [{m.group(3)}]"))
        elif n == "Event":
            for m in re.finditer(r"QueuedEvent \{ index: (\d+), packet: (.*?), delay: (\w+(?:\(\d+\))?) \}", dbg):
                rows.append((t, "event", f"{events.get(int(m.group(1)), m.group(1))} packet {m.group(2)} delay {m.group(3)}"))
        elif n == "RoomType":
            rows.append((t, "roomtype", dbg))
        elif n == "SetAngle":
            rows.append((t, "setangle", ""))
        elif n == "User":
            m = re.search(r"id: (\d+), name: \[([0-9, ]*)\], size: [^,]*, body: Some\(\[([0-9, ]*)\]\)", dbg)
            if not m:
                continue
            name = text(m.group(2))
            if name in USER:
                body = [int(x) for x in m.group(3).split(",") if x.strip()]
                if name in ("TextMsg", "SendAudio"):
                    detail = " ".join(s for s in strings(body[1:]) if s)
                elif name == "DeathMsg":
                    detail = f"killer {body[0]} victim {body[1]} hs {body[2]} {' '.join(strings(body[3:]))}"
                else:
                    detail = bytes(body).hex()
                rows.append((t, name, detail))
    return rows


START_RADIO = {"%!MRAD_GO", "%!MRAD_LOCKNLOAD", "%!MRAD_LETSGO", "%!MRAD_MOVEOUT"}


def norm(kind, detail):
    if kind == "SendAudio" and detail.split(" ")[0] in START_RADIO:
        return (kind, "start radio (random)")
    if kind == "RoundTime" and detail != "3c00":
        return (kind, "(time-dependent)")
    return (kind, detail)


def rounds(rows):
    out, cur = [], collections.Counter()
    for _, k, v in rows:
        if k == "event-reliable" and "decal_reset" in v:
            out.append(cur)
            cur = collections.Counter()
        cur[norm(k, v)] += 1
    out.append(cur)
    return out


def main():
    rust, c = sys.argv[1], sys.argv[2]
    show = "--show" in sys.argv
    ok = True
    for probe in ("t1", "t2", "ct"):
        a, b = timeline(f"{rust}/probe-{probe}.jsonl"), timeline(f"{c}/probe-{probe}.jsonl")
        ka, kb = [(k, v) for _, k, v in a], [(k, v) for _, k, v in b]
        same = ka == kb
        ok &= same
        print(f"== {probe}: Rust {len(ka)} rows, C {len(kb)} rows: {'same sequence' if same else 'DIFFERENT'}")
        if show or not same:
            w = max(len(a), len(b))
            for i in range(w):
                ra = a[i] if i < len(a) else (None, "", "")
                rb = b[i] if i < len(b) else (None, "", "")
                mark = " " if (ra[1], ra[2]) == (rb[1], rb[2]) else "*"
                print(f"{mark} {str(ra[0]):>8} {ra[1]:<15} {ra[2][:60]:<60} | {str(rb[0]):>8} {rb[1]:<15} {rb[2][:60]}")
    print("all probes: same sequences" if ok else "sequences differ (order; see the per-round comparison)")
    rok = True
    for probe in ("t1", "t2", "ct"):
        ra, rb = rounds(timeline(f"{rust}/probe-{probe}.jsonl")), rounds(timeline(f"{c}/probe-{probe}.jsonl"))
        print(f"== {probe} per round: Rust {len(ra)} segments, C {len(rb)} segments")
        rok &= len(ra) == len(rb)
        for i in range(max(len(ra), len(rb))):
            a = ra[i] if i < len(ra) else collections.Counter()
            b = rb[i] if i < len(rb) else collections.Counter()
            same = a == b
            rok &= same
            ends = [v for (k, v) in b if k == "TextMsg" and v.startswith(("#Target", "#Terror", "#CTs", "#Round", "#Game_C"))]
            print(f"   round {i}: {sum(a.values())} rows / {sum(b.values())} rows {'same' if same else 'DIFFERENT'} {ends}")
            if not same:
                for key in sorted(set(a) | set(b)):
                    if a[key] != b[key]:
                        print(f"      {key[0]} {key[1][:70]}: Rust {a[key]}, C {b[key]}")
    print("all probes, every round: same messages" if rok else "per-round messages differ")


if __name__ == "__main__":
    main()
