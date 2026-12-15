#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Finds known WAV files in the audio output a drive.mjs session recorded (page audio=1, `audio:<label>` records), and
# says for each occurrence whether the whole clip was heard: the recorded level envelope (RMS per rendered block) is
# compared with the clip's own envelope at the same block length. A clip cut short shows as recorded blocks near
# silence where the clip is loud. Other sounds mixed in only add level, so they cannot hide a cut.
#
# Usage: e2e/s4/audio-match.py <client.jsonl> <label> <file.wav>...
# Reads only the WAV headers and samples given on the command line (local game files; nothing is written).
import json
import math
import os
import struct
import sys


def wav_env(path, dt):
    b = open(path, "rb").read()
    i, fmt, data = 12, None, b""
    while i + 8 <= len(b):
        cid, n = b[i:i + 4], struct.unpack("<I", b[i + 4:i + 8])[0]
        if cid == b"fmt ":
            fmt = struct.unpack("<HHIIHH", b[i + 8:i + 24])
        elif cid == b"data":
            data = b[i + 8:i + 8 + n]
        i += 8 + n + (n & 1)
    ch, rate, bits = fmt[1], fmt[2], fmt[5]
    if bits == 8:
        x = [(v - 128) / 128 for v in data[::ch]]
    else:
        x = [v / 32768 for v in struct.unpack("<%dh" % (len(data) // 2), data)[::ch]]
    blk = max(1, int(rate * dt))
    return [math.sqrt(sum(v * v for v in x[k:k + blk]) / len(x[k:k + blk])) for k in range(0, len(x), blk)]


def main():
    path, label, wavs = sys.argv[1], sys.argv[2], sys.argv[3:]
    blocks = None
    for line in open(path):
        try:
            j = json.loads(line)
        except ValueError:
            continue
        if j.get("kind") == "audio" and j.get("label") == label:
            blocks = j["blocks"]
    if not blocks:
        sys.exit(f"no audio record {label}")
    dt = (blocks[-1][0] - blocks[0][0]) / (len(blocks) - 1)
    t = [b[0] for b in blocks]
    r = [b[2] for b in blocks]
    for w in wavs:
        e = wav_env(w, dt)
        loud = [k for k, v in enumerate(e) if v >= 0.25 * max(e)]
        n = len(e)
        hits = []
        for off in range(0, len(r) - n):
            seg = r[off:off + n]
            num = sum(a * b for a, b in zip(seg, e))
            den = math.sqrt(sum(a * a for a in seg) * sum(b * b for b in e)) + 1e-12
            c = num / den
            if c >= 0.85 and (not hits or off - hits[-1][1] > n):
                hits.append((c, off))
            elif hits and off - hits[-1][1] <= n and c > hits[-1][0]:
                hits[-1] = (c, off)
        name = os.path.basename(w)
        if not hits:
            print(f"{name}: not found (clip {n * dt:.2f} s)")
            continue
        for c, off in hits:
            seg = r[off:off + n]
            gain = sorted(seg[k] / e[k] for k in loud)[len(loud) // 2]
            cut = [k for k in loud if seg[k] < 0.2 * gain * e[k]]
            heard = "whole clip" if not cut else f"silent from {cut[0] * dt:.2f} s ({len(cut)} of {len(loud)} loud blocks)"
            print(f"{name}: at {t[off]:.3f} s, corr {c:.3f}, clip {n * dt:.2f} s, {heard}")


main()
