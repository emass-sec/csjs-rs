#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4-R R2: a probe profile for engine slots 35 (TraceModel) and 105 (NumberOfEntities).

Reads your own de_dust2.bsp and writes a copy whose entity lump gains three kinds of entity; nothing else changes:
- a trigger_multiple on the first buy zone's brush, firing every second while touched, whose target is
- a game_zone_player on the same brush: when used, ReGameDLL counts the players inside it, one TraceModel per player
  (UTIL_CountPlayersInBrushVolume, dlls/util.cpp:1814-1839);
- a map-placed weapon_hegrenade on every spawn point: a player who spawns there picks it up, and the game asks
  NumberOfEntities before the grenade may respawn (FlWeaponTryRespawn, dlls/multiplay_gamerules.cpp:4225-4235).

The output is a bot profile folder (the zBot profile hard-linked, plus maps/de_dust2.bsp), for
e2e/s4/zbot-ref.sh (PROFILE=...) and the Rust-hosted comparison (CSRS_BOT_DATA). The map keeps its name, so the
pinned navigation mesh applies. Game files stay private: the output goes under private/, which is gitignored.

Usage: e2e/s4r/probe-map.py <game data root> <zBot profile folder> <output profile folder>
(scripts/gamedll-m1.sh expects the output at private/s9/probe-zbot, or PROBE_DATA.)
"""
import os
import re
import shutil
import struct
import sys

HEADER = struct.Struct("<i" + "ii" * 15)


def entities(text):
    return [dict(re.findall(r'"([^"]*)"\s+"([^"]*)"', block)) for block in re.findall(r"\{([^{}]*)\}", text)]


def block(kv):
    return "{\n" + "".join(f'"{k}" "{v}"\n' for k, v in kv.items()) + "}\n"


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    data, profile, out = sys.argv[1:]
    src = os.path.join(data, "cstrike", "maps", "de_dust2.bsp")
    raw = open(src, "rb").read()
    h = list(HEADER.unpack_from(raw))
    if h[0] != 30:
        sys.exit(f"{src}: not a version 30 BSP")
    off, length = h[1], h[2]
    text = raw[off:off + length].split(b"\0", 1)[0].decode("latin-1")
    ents = entities(text)
    zone = next((e["model"] for e in ents if e.get("classname") == "func_buyzone" and e.get("model", "").startswith("*")), None)
    spawns = [e["origin"] for e in ents if e.get("classname") in ("info_player_start", "info_player_deathmatch") and "origin" in e]
    if zone is None or not spawns:
        sys.exit("no buy zone brush or no spawn points in the map")
    added = [
        {"classname": "trigger_multiple", "model": zone, "target": "csrs_probe_zone", "wait": "1"},
        {"classname": "game_zone_player", "targetname": "csrs_probe_zone", "model": zone},
    ]
    for o in spawns:
        x, y, z = (float(v) for v in o.split())
        added.append({"classname": "weapon_hegrenade", "origin": f"{x:g} {y:g} {z:g}"})
    new = (text.rstrip("\n") + "\n" + "".join(block(e) for e in added)).encode("latin-1") + b"\0"
    # The new lump goes at the end of the file (4-byte aligned); every other lump keeps its bytes and offset.
    body = raw + b"\0" * (-len(raw) % 4)
    h[1], h[2] = len(body), len(new)
    bsp = HEADER.pack(*h) + body[HEADER.size:] + new

    # The profile hard-linked (no copies of the game files; links into the host would not resolve in a container).
    shutil.copytree(profile, out, copy_function=os.link)
    target = os.path.join(out, "maps", "de_dust2.bsp")
    if os.path.exists(target):
        os.unlink(target)
    open(target, "wb").write(bsp)
    print(f"{out}: de_dust2.bsp with {len(added)} entities added (zone brush {zone}, {len(spawns)} grenades)")


main()
