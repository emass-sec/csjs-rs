#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 M3 (task 6d): what a two-browser duel session (e2e/s4/browser-duel.sh) decoded, from verify_capture's
messages.txt: per connection, the purchases (Money), the hits taken (Damage: health taken), each DeathMsg (killer,
victim, headshot flag, weapon) and each round end (TextMsg). Times are capture seconds.

Usage: duel-summary.py <run dir>
"""
import sys

ROUND_ENDS = ("#CTs_Win", "#Terrorists_Win", "#Target_Saved", "#Target_Bombed", "#Round_Draw", "#Game_Commencing")


def lines(run):
    for line in open(f"{run}/messages.txt"):
        f = line.rstrip("\n").split(" ", 4)
        if len(f) < 4 or f[2] != "user":
            continue
        rest = f[4] if len(f) > 4 else ""
        text, _, hexbody = rest.rpartition(" | ") if " | " in rest else (rest, "", "")
        yield float(f[0]), int(f[1]), f[3], text, bytes.fromhex(hexbody)


def main(run):
    money, hits, deaths, rounds = {}, {}, [], []
    for t, conn, name, text, body in lines(run):
        if name == "Money" and len(body) >= 4:
            m = int.from_bytes(body[:4], "little", signed=True)
            if not money.get(conn) or money[conn][-1] != m:
                money.setdefault(conn, []).append(m)
        elif name == "Damage" and len(body) >= 2 and body[1] > 0:
            hits.setdefault(conn, []).append(body[1])
        elif name == "DeathMsg":
            weapon = body[3:body.index(0, 3)].decode("latin1")
            d = (body[0], body[1], body[2], weapon)
            if not deaths or deaths[-1][1] != d:
                deaths.append((t, d))
        elif name == "TextMsg" and any(r in text for r in ROUND_ENDS):
            r = next(r for r in ROUND_ENDS if r in text)
            if not rounds or rounds[-1][1] != r or t - rounds[-1][0] > 1:
                rounds.append((t, r))
    print(f"== {run}")
    for conn in sorted(money):
        print(f"  connection {conn}: money {' -> '.join(map(str, money[conn]))}; hits taken {hits.get(conn, [])}")
    for t, (k, v, hs, w) in deaths:
        print(f"  {t:8.2f} DeathMsg killer {k} victim {v} headshot {hs} weapon {w}")
    for t, r in rounds:
        print(f"  {t:8.2f} {r}")


if __name__ == "__main__":
    main(sys.argv[1])
