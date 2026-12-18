#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 M3 (task 6d): the combat a session of e2e/s4/combat.sh decoded, from its probes' logs, for comparing the Rust
server with the C reference.

Usage: combat-summary.py <run dir> [<run dir>...]

Per run: the shooter's purchase (Money), each hit the victim took (its Health after the hit and the Damage message's
health taken), each DeathMsg (killer, victim, headshot flag, weapon, ReGameDLL's extended fields), the shooter's
friendly-fire messages, and each round's end (TextMsg and TeamScore). Times are seconds after the probe was in the
game. Bodies are decoded as ReGameDLL writes them (`player.cpp`, `gamerules.h`, `multiplay_gamerules.cpp`).
"""
import json
import re
import sys

BODY = re.compile(r"name: \[([0-9, ]*)\], size: [^,]*, body: Some\(\[([0-9, ]*)\]\)")


def user_messages(path):
    """(t, name, body bytes) for every user message the probe read."""
    out = []
    for line in open(path):
        r = json.loads(line)
        if r.get("name") != "User":
            continue
        m = BODY.search(r["debug"])
        if not m:
            continue
        name = bytes(int(x) for x in m.group(1).split(",") if x.strip()).decode("latin1")
        body = bytes(int(x) for x in m.group(2).split(",") if x.strip())
        out.append((r["t"], name, body))
    return out


def cstr(b, at):
    end = b.index(0, at)
    return b[at:end].decode("latin1"), end + 1


def i32(b, at):
    return int.from_bytes(b[at:at + 4], "little", signed=True)


def death(b):
    """DeathMsg: killer, victim, headshot, weapon; then ReGameDLL's flags and the fields they announce."""
    weapon, at = cstr(b, 3)
    d = {"killer": b[0], "victim": b[1], "headshot": b[2], "weapon": weapon}
    if at + 4 <= len(b):
        flags = i32(b, at)
        at += 4
        d["flags"] = flags
        if flags & 1:  # PLAYERDEATH_POSITION: three coords
            d["position"] = [int.from_bytes(b[at + 2 * k:at + 2 * k + 2], "little", signed=True) / 8 for k in range(3)]
            at += 6
        if flags & 2:  # PLAYERDEATH_ASSISTANT
            d["assistant"] = b[at]
            at += 1
        if flags & 4:  # PLAYERDEATH_KILLRARITY
            d["rarity"] = i32(b, at)
            at += 4
    return d


def summary(run):
    shooter = user_messages(f"{run}/probe-shooter.jsonl")
    victim = user_messages(f"{run}/probe-victim.jsonl")
    s = {"money": [], "hits": [], "deaths": [], "ff": [], "rounds": []}
    for t, n, b in shooter:
        if n == "Money":
            s["money"].append((t, i32(b, 0)))
        elif n == "DeathMsg":
            s["deaths"].append((t, death(b)))
        elif n == "TextMsg" and len(b) > 1:
            text, _ = cstr(b, 1)
            if "teammate" in text.lower() or "Killed_Teammate" in text:
                s["ff"].append((t, text))
            elif text.endswith("_Win") or text in ("#Target_Saved", "#Target_Bombed", "#Round_Draw"):
                s["rounds"].append((t, text))
    health = None
    for t, n, b in victim:
        if n == "Health":
            health = b[0]
        elif n == "Damage" and len(b) >= 2 and b[1] > 0:
            # armour, health taken, damage bits (long), origin
            s["hits"].append((t, b[1], health))
    return s


def show(run, s):
    print(f"== {run}")
    money = [m for _, m in s["money"]]
    print(f"  shooter money: {' -> '.join(str(m) for i, m in enumerate(money) if i == 0 or m != money[i - 1])}")
    print(f"  victim hits (health taken): {[h for _, h, _ in s['hits']]}")
    for t, d in s["deaths"]:
        print(f"  {t:7.2f} DeathMsg {d}")
    print(f"  friendly-fire messages: {sorted(set(x for _, x in s['ff']))}")
    for t, r in s["rounds"]:
        print(f"  {t:7.2f} round end {r}")


if __name__ == "__main__":
    for run in sys.argv[1:]:
        show(run, summary(run))
