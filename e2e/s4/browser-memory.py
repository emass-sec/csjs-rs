#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""S4 6c part 5: summarize browser sessions of e2e/s4/browser.sh (e2e/s4/browser-memory.sh): memory growth *rates*
(least-squares slopes, MB/s) per kind of browser process before and after the player spawns, the cgroup's peak, events
and pressure, how the session ended, the page's frame rate, wasm and JS memory and console volume, and the server's CPU,
memory and send cadence (the interval between server-to-client messages at the capture proxy, both servers alike).

Usage: python3 -I e2e/s4/browser-memory.py <run-dir>... [--json]
"""
import json
import re
import statistics
import struct
import sys


def slope(pts):
    """Least-squares slope of (t, y) points, or None with fewer than 3."""
    if len(pts) < 3:
        return None
    n = len(pts)
    mt = sum(t for t, _ in pts) / n
    my = sum(y for _, y in pts) / n
    d = sum((t - mt) ** 2 for t, _ in pts)
    return sum((t - mt) * (y - my) for t, y in pts) / d if d else None


def metrics(path):
    rows = []
    for line in open(path):
        f = line.split()
        if len(f) < 4 or f[1] != "cg":
            continue
        r = {"t": int(f[0])}
        try:
            r["cur"], r["max"] = int(f[2]), (None if f[3] == "max" else int(f[3]))
        except ValueError:
            continue
        head = line.split("|")[0].split()[4:]
        for k, v in zip(head[::2], head[1::2]):
            try:
                # memory.events keys (low, high, max, oom, ...) get a prefix: "max" is also the limit's field.
                r[k if k in ("anon", "file", "shmem", "psi_some", "psi_full") else "ev_" + k] = float(v)
            except ValueError:
                pass
        kinds = line.split("|")[1] if "|" in line else ""
        r["kinds"] = {k: int(m) for k, m in re.findall(r"(\w+) (\d+)/\d+", kinds)}
        ba = re.search(r"browser_anon (\d+)", kinds)
        if ba:
            r["browser_anon"] = int(ba.group(1))
        sv = next((seg.split() for seg in line.split("|") if seg.split()[:1] == ["server"]), [])
        if len(sv) >= 3 and sv[1].endswith("%"):
            r["server_cpu"] = float(sv[1][:-1])
            r["server_mem"] = sv[2]
        cpu = next((seg.split()[1:] for seg in line.split("|") if seg.split()[:1] == ["cpu"]), None)
        if cpu:
            r["cpu"] = {k: int(v) for k, v in zip(cpu[::2], cpu[1::2])}
        rows.append(r)
    return rows


def capture_cadence(path):
    """Server-to-client binary message intervals (ms) at the proxy, per connection; the client's connection with most."""
    try:
        b = open(path, "rb").read()
    except OSError:
        return None
    if b[:8] != b"CSRSCAP\0":
        return None
    p, times = 12, {}
    while p + 18 <= len(b):
        kind, d, conn, t_us, n = struct.unpack_from("<BBIQI", b, p)
        p += 18 + n
        if kind == 2 and d == 1:
            times.setdefault(conn, []).append(t_us)
    if not times:
        return None
    ts = max(times.values(), key=len)
    gaps = sorted((b2 - a) / 1000 for a, b2 in zip(ts, ts[1:]))
    if not gaps:
        return None
    return {"messages": len(ts), "median_ms": round(statistics.median(gaps), 1), "p99_ms": round(gaps[int(len(gaps) * 0.99)], 1),
            "max_ms": round(gaps[-1], 1), "over_200ms": sum(g > 200 for g in gaps)}


def summarize(d):
    s = {"run": d.rstrip("/").split("/")[-1]}
    try:
        cfg = dict(l.rstrip("\n").split("=", 1) for l in open(d + "/run.txt") if "=" in l)
    except OSError:
        cfg = {}
    s["server"] = "rust" if "csrs-server" in cfg.get("server", "") else "c" if cfg.get("server", "").startswith("C engine") else "?"
    for k in ("browser_mem", "prediction", "page_metrics", "console_mute", "proxy", "pw_debug", "frame_dump", "deadline"):
        s[k] = cfg.get(k)
    events = []
    for line in open(d + "/client.jsonl", errors="replace"):
        try:
            events.append(json.loads(line))
        except ValueError:
            pass
    acts = {e["action"]: e["at"] for e in events if e.get("kind") == "action"}
    cmds = [e for e in events if e.get("kind") == "cmd"]
    s["verbose"] = any("developer" in c.get("command", "") for c in cmds)
    spawned_at = acts.get("shot:spawned")
    playable = next((e["seconds"] for e in events if e.get("kind") == "visit-playable"), None)
    try:
        wd = [l.split(" ", 1)[1].strip() for l in open(d + "/watchdog.log")]
    except OSError:
        wd = []
    end = next((e for e in events if e.get("kind") == "visit-end"), None)
    crash = [e["kind"] for e in events if e.get("kind") in ("page-crash", "browser-disconnected", "deadline")]
    s["outcome"] = wd[0][:110] if wd else ("completed" if end else ",".join(crash) or "ended early")
    rows = metrics(d + "/metrics.log")
    if not rows:
        return s
    t0 = rows[0]["t"]
    # drive.mjs's clocks start about 3 s after the container (node and Chromium start first).
    spawn = t0 + 3 + spawned_at if spawned_at is not None else None
    lobby_from = t0 + 3 + (playable or 0) + 5
    mx = rows[0]["max"]
    sat = next((r["t"] for r in rows if mx and r.get("anon", 0) >= 0.85 * mx), None)
    game = [r for r in rows if spawn and r["t"] >= spawn + 5 and (sat is None or r["t"] < sat)]
    lobby = [r for r in rows if lobby_from <= r["t"] < (spawn or 0)]
    s["samples"] = len(rows)
    s["seconds"] = rows[-1]["t"] - t0
    s["spawn_s"] = (spawn - t0) if spawn else None
    s["saturated_s"] = (sat - t0) if sat else None
    rate = lambda pts, k: (lambda v: round(v, 2) if v is not None else None)(slope([(r["t"], r["kinds"].get(k, 0)) for r in pts]))
    s["rate_lobby"] = {k: rate(lobby, k) for k in ("browser",)}
    s["rate_game"] = {k: rate(game, k) for k in ("browser", "renderer", "gpu", "node", "utility")}
    s["rate_game_anon"] = (lambda v: round(v / 1048576, 2) if v is not None else None)(slope([(r["t"], r.get("anon", 0)) for r in game]))
    # The browser main process's rate in successive 60 s windows of the game (linear, accelerating, or levelling off).
    win = []
    if spawn:
        w0 = spawn + 5
        while True:
            pts = [(r["t"], r["kinds"].get("browser", 0)) for r in rows if w0 <= r["t"] < w0 + 60 and (sat is None or r["t"] < sat)]
            if len(pts) < 3:
                break
            win.append(round(slope(pts), 1))
            w0 += 60
    s["rate_browser_60s_windows"] = win
    # CPU in cores (clock ticks are 1/100 s) per kind of process over the game window.
    gc = [r for r in game if "cpu" in r]
    if len(gc) >= 2:
        dt = gc[-1]["t"] - gc[0]["t"]
        s["cpu_cores_game"] = {k: round((gc[-1]["cpu"].get(k, 0) - gc[0]["cpu"].get(k, 0)) / 100 / dt, 2) for k in gc[-1]["cpu"]}
    s["peak"] = {k: max(r["kinds"].get(k, 0) for r in rows) for k in ("browser", "renderer", "gpu", "node")}
    s["peak_cgroup_mb"] = max(r["cur"] for r in rows) // 1048576
    s["limit_mb"] = mx // 1048576 if mx else None
    last = rows[-1]
    s["events"] = {k: int(last.get("ev_" + k, 0)) for k in ("max", "oom", "oom_kill")}
    s["psi_full_max"] = max(r.get("psi_full", 0) for r in rows)
    sc = [r["server_cpu"] for r in rows if "server_cpu" in r]
    s["server_cpu_median"] = round(statistics.median(sc), 1) if sc else None
    s["server_mem_last"] = next((r["server_mem"] for r in reversed(rows) if "server_mem" in r), None)
    pm = [e for e in events if e.get("kind") == "metrics"]
    gm = [e for e in pm if spawned_at is not None and e["at"] >= spawned_at + 5]
    fps = [e["fps"] for e in gm if e.get("fps") is not None]
    s["fps_game_median"] = statistics.median(fps) if fps else None
    s["fps_game_min"] = min(fps) if fps else None
    s["lag_max_ms"] = max((e["page"].get("lagMax", 0) for e in gm if isinstance(e.get("page"), dict)), default=None)
    wasm = [sum(e["page"]["wasm"]) for e in pm if isinstance(e.get("page"), dict) and e["page"].get("wasm")]
    s["wasm_mb_first_last"] = (wasm[0] >> 20, wasm[-1] >> 20) if wasm else None
    js = [e["cdp"]["JSHeapUsedSize"] for e in pm if isinstance(e.get("cdp"), dict) and "JSHeapUsedSize" in e["cdp"]]
    s["js_heap_mb_first_last"] = (round(js[0] / 1048576, 1), round(js[-1] / 1048576, 1)) if js else None
    con = [(e["at"], e["page"]["console"]) for e in gm if isinstance(e.get("page"), dict) and isinstance(e["page"].get("console"), dict) and "calls" in e["page"]["console"]]
    if len(con) >= 2:
        dt = con[-1][0] - con[0][0]
        s["console_game_per_s"] = {"calls": round((con[-1][1]["calls"] - con[0][1]["calls"]) / dt, 1),
                                   "chars": round((con[-1][1]["chars"] - con[0][1]["chars"]) / dt, 1)}
    try:
        st = [l for l in open(d + "/server.log") if l.startswith("t ") and "frames" in l]
        fr = [int(re.search(r"frames (\d+)", l).group(1)) for l in st]
        gp = [float(re.search(r"max_gap_ms ([\d.]+)", l).group(1)) for l in st]
        if fr:
            s["rust_server_frames_per_s"] = {"min": min(fr), "median": statistics.median(fr), "max_gap_ms": max(gp)}
    except (OSError, AttributeError):
        pass
    s["cadence"] = capture_cadence(d + "/capture.cap")
    vs = {}
    for v in ("netchan", "msg", "signon"):
        try:
            t = open(d + f"/verify-{v}.txt").read()
            m = re.findall(r"^mismatches: (.*)$", t, re.M)
            vs[v] = m[-1] if m else "no result"
        except OSError:
            pass
    s["verifiers"] = vs
    return s


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    out = [summarize(d) for d in args]
    if "--json" in sys.argv:
        print(json.dumps(out, indent=1))
        return
    for s in out:
        print(f"== {s['run']}: server {s['server']}, verbose {s.get('verbose')}, limit {s.get('browser_mem')}, page metrics {s.get('page_metrics')}, "
              f"console mute {s.get('console_mute')}, proxy {s.get('proxy')}")
        for k in ("outcome", "seconds", "spawn_s", "saturated_s", "rate_lobby", "rate_game", "rate_game_anon", "rate_browser_60s_windows", "cpu_cores_game", "peak",
                  "peak_cgroup_mb", "events", "psi_full_max", "fps_game_median", "fps_game_min", "lag_max_ms", "wasm_mb_first_last",
                  "js_heap_mb_first_last", "console_game_per_s", "server_cpu_median", "server_mem_last", "rust_server_frames_per_s", "cadence", "verifiers"):
            if k in s:
                print(f"  {k}: {s[k]}")


main()
