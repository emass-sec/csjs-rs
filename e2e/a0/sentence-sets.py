#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Which words of the game's sentence table a manifest delivers before play (sets.base + sets.global + a map set).
# The client resolves a sentence (`!NAME`: radio calls, map sentences) to its word files itself, so those files are
# in no server resource list and must be in a set (S4, the third playtest's radio). Prints, per sentence-name
# prefix, how many words are delivered, in the manifest but not delivered, or absent.
#
# Usage: e2e/a0/sentence-sets.py <manifest.json> <game-data>/cstrike/sound/sentences.txt [map]
# Reads the sentence table from local game data; prints file names only.
import collections
import json
import re
import sys

man = json.load(open(sys.argv[1]))
mp = sys.argv[3] if len(sys.argv) > 3 else "de_dust2"
have = set(man["sets"]["base"]) | set(man["sets"]["global"]) | set(man["maps"].get(mp, {}).get("files", []))
words = collections.defaultdict(set)  # word path -> sentence prefixes
for line in open(sys.argv[2], encoding="latin1"):
    line = line.split("//")[0].strip()
    if not line:
        continue
    name, *rest = line.split()
    prefix = re.match(r"[A-Za-z]+", name).group(0).upper() if re.match(r"[A-Za-z]", name) else name
    folder = None
    for tok in rest:
        tok = re.sub(r"\([^)]*\)", "", tok).strip(",.")
        if not tok:
            continue
        if "/" in tok:
            folder, w = tok.rsplit("/", 1)[0], tok
        else:
            w = f"{folder or 'vox'}/{tok}"
        words[w].add(prefix)
table = collections.defaultdict(collections.Counter)
for w, prefixes in words.items():
    path = next((f"{r}/sound/{w}.wav" for r in ("cstrike", "valve") if f"{r}/sound/{w}.wav" in man["files"]), None)
    state = "absent" if not path else "delivered" if path in have else "not delivered"
    for p in prefixes:
        table[p][state] += 1
for p in sorted(table, key=lambda k: -sum(table[k].values())):
    c = table[p]
    print(f"{p:8s} delivered {c['delivered']:4d}  not delivered {c['not delivered']:4d}  absent {c['absent']:3d}")
