#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# A timeline of the sound-related messages a csrs-probe session received (probe.jsonl): svc_sound, svc_stopsound,
# svc_event, svc_stufftext and the user messages by name, with SendAudio's sender, sentence and pitch decoded.
# Used to compare the Rust server with C around radio calls (S4, after the third manual playtest).
#
# Usage: e2e/s4/timeline.py <probe.jsonl> [from_s] [to_s]
import json
import re
import sys

KEEP = {"Sound", "StopSound", "Event", "EventReliable", "StuffText", "User", "SpawnStaticSound"}
QUIET_USER = {"ScoreInfo", "Money", "StatusValue", "StatusText", "Health", "Battery", "CurWeapon", "AmmoX",
              "HideWeapon", "Crosshair", "ScoreAttrib", "TeamInfo", "TextMsg", "WeaponList", "ItemStatus",
              "BuyClose", "StatusIcon", "Radar", "RoundTime", "ResetHUD", "InitHUD", "ViewMode", "ServerName",
              "MOTD", "VGUIMenu", "ShowMenu", "AllowSpec", "Location", "SpecHealth", "Damage", "FlashBat",
              "Flashlight", "Geiger", "Train", "BarTime", "BarTime2", "TeamScore", "GameMode", "ForceCam",
              "ReceiveW", "BotProgress", "SetFOV", "AmmoPickup", "WeapPickup", "ItemPickup", "HudTextArgs",
              "HudTextPro", "Brass", "ClCorpse", "ScreenShake", "ScreenFade", "BombDrop", "BombPickup",
              "SpecHealth2", "NVGToggle", "Spectator", "DeathMsg", "HLTV", "SayText", "TutorClose"}


def nums(s):
    return [int(x) for x in s.split(",")] if s.strip() else []


def user(debug):
    name = bytes(nums(re.search(r"name: \[([^\]]*)\]", debug).group(1))).decode("latin1")
    m = re.search(r"body: Some\(\[([^\]]*)\]\)", debug)
    body = bytes(nums(m.group(1))) if m else b""
    return name, body


def main():
    path = sys.argv[1]
    lo = float(sys.argv[2]) if len(sys.argv) > 2 else -1e9
    hi = float(sys.argv[3]) if len(sys.argv) > 3 else 1e9
    counts = {}
    for line in open(path):
        j = json.loads(line)
        n, t = j.get("name"), j.get("t")
        if n not in KEEP or t is None or not (lo <= t <= hi):
            continue
        d = j["debug"]
        if n == "User":
            name, body = user(d)
            counts[name] = counts.get(name, 0) + 1
            if name in QUIET_USER:
                continue
            if name == "SendAudio":
                z = body.index(0, 1)
                pitch = int.from_bytes(body[z + 1:z + 3], "little", signed=True)
                print(f"{t:8.3f} SendAudio sender {body[0]} {body[1:z].decode('latin1')!r} pitch {pitch} (seq {j['seq']})")
            else:
                print(f"{t:8.3f} User {name} {body[:24].hex()}")
            continue
        counts[n] = counts.get(n, 0) + 1
        if n == "StuffText":
            b = bytes(nums(re.search(r"bytes: \[([^\]]*)\]", d).group(1)))
            print(f"{t:8.3f} StuffText {b!r}")
        else:
            print(f"{t:8.3f} {d[:260]}")
    print("counts:", ", ".join(f"{k} {v}" for k, v in sorted(counts.items())))


main()
