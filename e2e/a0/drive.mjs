// SPDX-License-Identifier: GPL-3.0-or-later
// One visit in headless Chromium with a persistent profile (IndexedDB and HTTP cache
// survive between visits). Env: VISIT (name), PROFILE (dir), QUERY (page query string),
// ACTIONS (space-separated: wait:<s> key:<Key> hold:<Key>[+<Key>..]:<s> mouse:<s> (hold the left button)
// move:<x0>,<y0>,<x1>,<y1>,<steps> (move the mouse across the 800x600 canvas in steps, 0.1 s apart),
// cmd:<console command> (only works while the console is open) con:<console command> (opens the
// in-game menu and the console, submits, closes both) mark:<text>; "_" in commands becomes a space unless the command contains "%", then it is URI-decoded),
// shot:<name> (screenshot to /out/<name>.png), pred:<label> (prediction report so far, PREDICTION=1), mem:<label> (wasm memory sizes; PREDICTION=1 captures them),
// STAY (seconds to stay after the actions), DEADLINE (hard stop in seconds), FIND (comma-separated file names to look for in the
// browser's filesystem at the end, e.g. files the engine downloaded itself).
// METRICS=1 (S4 6c part 5): every 5 s a "metrics" line: wasm memory sizes, the JS heap, Chromium's performance
// counters, rendered frames per second (requestAnimationFrame), the longest event-loop lag and long tasks; and
// "page-crash", "page-close" and "browser-disconnected" lines when they happen.
// Asset bytes are counted in the browser (responses under the page's assets= URL), so runs
// against R2 are measured the same way as runs against the local asset server.
// Writes one JSON object per line to stdout.
import { chromium } from "/work/node_modules/playwright/index.mjs";
import { serve } from "/harness/serve.mjs";

const out = obj => console.log(JSON.stringify({ visit: process.env.VISIT, ...obj }));
let zipBytes = 0;
const server = await serve(8080, size => { zipBytes += size; out({ kind: "valve-zip-served", bytes: size }); });
// VIEWPORT (WxH, default 800x600), CHROME_ARGS (extra Chromium flags, space-separated) and IGNORE_DEFAULT_ARGS (Playwright's
// default flags to leave out, space-separated): S4 6c part 5's memory tests.
const ignore = (process.env.IGNORE_DEFAULT_ARGS ?? "").split(" ").filter(Boolean);
const [vw, vh] = (process.env.VIEWPORT || "800x600").split("x").map(Number);
const context = await chromium.launchPersistentContext(process.env.PROFILE, {
  viewport: { width: vw, height: vh },
  ...(ignore.length ? { ignoreDefaultArgs: ignore } : {}),
  args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", ...(process.env.CHROME_LOG === "1" ? ["--enable-logging=stderr", "--v=0"] : []),
    ...(process.env.CHROME_ARGS ?? "").split(" ").filter(Boolean)],
});
const page = context.pages()[0] ?? await context.newPage();
// PREDICTION=1: keep a handle on the wasm memory. This client build does not export HEAPU8 (reading it
// aborts the engine), so the instance's exported memory is captured as the page instantiates it; the
// client itself is not changed.
if (process.env.PREDICTION === "1" || process.env.METRICS === "1") await page.addInitScript(() => {
  const mems = globalThis.__csrsMemories = [];
  const keep = r => { const inst = r?.instance ?? r; for (const v of Object.values(inst?.exports ?? {})) if (v instanceof WebAssembly.Memory) mems.push(v); return r; };
  const inst = WebAssembly.instantiate, stream = WebAssembly.instantiateStreaming;
  WebAssembly.instantiate = function (...a) { return inst.apply(this, a).then(keep); };
  if (stream) WebAssembly.instantiateStreaming = function (...a) { return stream.apply(this, a).then(keep); };
});
// METRICS=1 or CONSOLE_MUTE=1 (S4 6c part 5): wrap the page's console methods before its scripts run, so the calls
// and characters are counted (in the metrics lines); with CONSOLE_MUTE=1 they do nothing once the page is playable,
// and no console message reaches the DevTools protocol. Wrapping, not replacing later, also catches the client's own
// saved references to console.log.
if (process.env.METRICS === "1" || process.env.CONSOLE_MUTE === "1") await page.addInitScript(() => {
  const c = globalThis.__csrsConsole = { calls: 0, chars: 0, muted: 0, mute: false };
  for (const k of ["log", "info", "warn", "error", "debug", "trace"]) {
    const orig = console[k];
    console[k] = function (...a) {
      c.calls++; for (const x of a) c.chars += typeof x === "string" ? x.length : 16;
      if (c.mute) { c.muted++; return; }
      return orig.apply(this, a);
    };
  }
});
if (process.env.METRICS === "1") {
  // Its own clock: `started` is set after the page loads.
  const metricsStart = Date.now();
  await page.addInitScript(() => {
    const m = globalThis.__csrsMetrics = { frames: 0, lagMax: 0, longTasks: 0, longTaskMs: 0 };
    const f = () => { m.frames++; requestAnimationFrame(f); }; requestAnimationFrame(f);
    let last = performance.now();
    setInterval(() => { const n = performance.now(); m.lagMax = Math.max(m.lagMax, n - last - 100); last = n; }, 100);
    try { new PerformanceObserver(l => { for (const e of l.getEntries()) { m.longTasks++; m.longTaskMs += e.duration; } }).observe({ entryTypes: ["longtask"] }); } catch { }
  });
  page.on("crash", () => out({ kind: "page-crash", at: +((Date.now() - metricsStart) / 1000).toFixed(1) }));
  page.on("close", () => out({ kind: "page-close", at: +((Date.now() - metricsStart) / 1000).toFixed(1) }));
  context.on("close", () => out({ kind: "browser-disconnected", at: +((Date.now() - metricsStart) / 1000).toFixed(1) }));
  const cdp = await context.newCDPSession(page);
  await cdp.send("Performance.enable").catch(() => { });
  let prev = null;
  setInterval(async () => {
    const at = (Date.now() - metricsStart) / 1000;
    const timeout = new Promise(r => setTimeout(() => r({ timeout: true }), 4000));
    const page_ = page.evaluate(() => {
      const m = globalThis.__csrsMetrics ?? {}; const r = { ...m, console: { ...(globalThis.__csrsConsole ?? {}) }, wasm: (globalThis.__csrsMemories ?? []).map(x => x.buffer.byteLength), jsHeap: performance.memory?.usedJSHeapSize };
      m.lagMax = 0; return r;
    }).catch(e => ({ error: String(e) }));
    const perf = cdp.send("Performance.getMetrics").then(r => Object.fromEntries(r.metrics.filter(x => ["JSHeapUsedSize", "JSHeapTotalSize", "Nodes", "TaskDuration", "ScriptDuration", "LayoutCount"].includes(x.name)).map(x => [x.name, x.value]))).catch(e => ({ error: String(e) }));
    const [p, c] = await Promise.all([Promise.race([page_, timeout]), Promise.race([perf, timeout])]);
    const fps = prev && p.frames !== undefined ? +((p.frames - prev.frames) / (at - prev.at)).toFixed(1) : null;
    if (p.frames !== undefined) prev = { frames: p.frames, at };
    out({ kind: "metrics", at: +at.toFixed(1), fps, page: p, cdp: c });
  }, 5000).unref();
}
let playable = false, failed = false, playableCount = 0;
const assetBase = new URLSearchParams(process.env.QUERY ?? "").get("assets");
// Per URL: the bytes that came over the network (0 for responses served from the browser cache,
// for which Playwright reports a negative body size), so repeat requests are not counted twice.
const assetResponses = new Map();
let assetFailures = 0;
page.on("requestfinished", async (request) => {
  if (!assetBase || !request.url().startsWith(assetBase)) return;
  const response = await request.response();
  if (!response || response.status() >= 400) { assetFailures++; return; }
  const size = (await request.sizes().catch(() => ({ responseBodySize: 0 }))).responseBodySize;
  const url = request.url();
  assetResponses.set(url, Math.max(assetResponses.get(url) ?? 0, size > 0 ? size : 0));
});
const assetBytes = () => {
  const totals = { objects: 0, objectBytes: 0, manifests: 0, manifestBytes: 0, cachedResponses: 0, failed: assetFailures };
  for (const [url, size] of assetResponses) {
    const path = url.slice(assetBase.length);
    if (size === 0) { totals.cachedResponses++; continue; }
    if (path.startsWith("a/")) { totals.objects++; totals.objectBytes += size; }
    else { totals.manifests++; totals.manifestBytes += size; }
  }
  return totals;
};
page.on("requestfailed", (request) => { if (assetBase && request.url().startsWith(assetBase)) assetFailures++; });
page.on("console", msg => {
  const text = msg.text();
  if (!text.startsWith("E2E ")) return;
  const ev = JSON.parse(text.slice(4));
  if (ev.kind === "console" && process.env.CONSOLE_ALL !== "1" && !/asset|manifest|game files|valve\.zip|resource|cache|Evicted|download|SHA-256|map/i.test(ev.line)) return;
  out(ev);
  if (ev.kind === "playable") { playable = true; playableCount++; }
  if (["error", "start-failed"].includes(ev.kind)) failed = true;
});
page.on("pageerror", e => out({ kind: "pageerror", message: String(e) }));
const sleep = s => new Promise(r => setTimeout(r, s * 1000));
// DEADLINE (seconds since start): exit even if a Playwright call never returns (seen when the page's
// renderer is killed for memory, docs/headless-browser-memory.md).
if (process.env.DEADLINE) setTimeout(() => { out({ kind: "deadline", seconds: Number(process.env.DEADLINE) }); process.exit(3); }, Number(process.env.DEADLINE) * 1000).unref();
// Console command from an action argument: "%" means URI-encoded ("fps_max%2030"), else "_" is a space.
const command = a => a.includes("%") ? decodeURIComponent(a) : a.replaceAll("_", " ");
const started = Date.now();
await page.goto(`http://localhost:8080/?${process.env.QUERY}`);
while (!playable && !failed && Date.now() - started < 300_000) await sleep(0.5);
out({ kind: "visit-playable", ok: playable, seconds: +((Date.now() - started) / 1000).toFixed(1) });
// PREDICTION=1: record the client's prediction corrections (S1). With cl_showerror 1 and developer 1
// the engine writes each one to an on-screen notify slot, not to the console log
// (engine/client/dll_int/cl_pmove.c:211-222: slots 10-13 in turn, text "^1prediction error:^7 %.3f units"
// above 0.5 units, "^3player teleported:^7 ..." above 64). The recorder finds those slots in the wasm heap
// once the first line has been written (notify_t is 268 bytes: a 256-byte string, the float expiry time,
// rgba, int; engine/client/console.c:133-139), then polls them every 10 ms. A slot whose expiry time
// changed holds a new line. Lines written before the slots were found are lost, except the last four.
async function startPredictionRecorder() {
  await page.evaluate(() => {
    const mem = globalThis.__csrsMemories?.at(-1);
    const m = { get HEAPU8() { return new Uint8Array(mem.buffer); } };
    if (!mem) throw new Error("no wasm memory captured");
    const rec = globalThis.__csrsPred = { found: null, foundAt: null, scans: 0, events: [], lastExpire: new Map(), polls: 0, burst4: 0, frames: 0 };
    const t0 = performance.now();
    const SLOT = 268, line = /^\^([13])(prediction error|player teleported):\^7 ([0-9.]+) units/;
    const text = (h, a) => { let e = a; while (e < a + 256 && h[e]) e++; return new TextDecoder().decode(h.subarray(a, e)); };
    // Incremental scan: 4 MB per 20 ms tick, so the engine's frames are never held up; after a full
    // pass without a hit, the next pass starts 5 s later. Time spent is recorded (scanMs, maxTickMs).
    const CHUNK = 4 << 20;
    let pos = 0;
    rec.scanMs = 0; rec.maxTickMs = 0; rec.heapBytes = 0;
    const tick = () => {
      if (rec.found) return;
      const s0 = performance.now();
      const h = m.HEAPU8; rec.heapBytes = h.length;
      const end = Math.min(h.length, pos + CHUNK);
      const dv = new DataView(h.buffer);
      const sub = h.subarray(pos, end); // bounded search: indexOf never runs past this chunk
      for (let k = sub.indexOf(0x5e); k !== -1; k = sub.indexOf(0x5e, k + 1)) {
        const i = pos + k;
        if ((h[i + 1] === 0x31 || h[i + 1] === 0x33) && h[i + 2] === 0x70 && i + 260 < h.length) {
          const x = dv.getFloat32(i + 256, true);
          // A notify slot is followed by a plausible expiry time (engine seconds, a few ahead).
          if (x > 0 && x < 1e6 && line.test(text(h, i))) {
            const all = []; for (let j = -3; j <= 3; j++) all.push(i + j * SLOT);
            rec.found = all; rec.foundAt = +((performance.now() - t0) / 1000).toFixed(1);
            break;
          }
        }
      }
      const dt = performance.now() - s0; rec.scanMs += dt; rec.maxTickMs = Math.max(rec.maxTickMs, dt);
      if (rec.found) return;
      if (end >= h.length) { pos = 0; rec.scans++; setTimeout(tick, 5000); } else { pos = end; setTimeout(tick, 20); }
    };
    const poll = () => {
      if (!rec.found) return;
      const h = m.HEAPU8, dv = new DataView(h.buffer); rec.polls++;
      let changed = 0;
      for (const a of rec.found) {
        const t = text(h, a), mm = line.exec(t);
        if (!mm) continue;
        const exp = dv.getFloat32(a + 256, true);
        if (rec.lastExpire.get(a) === exp) continue;
        rec.lastExpire.set(a, exp); changed++;
        rec.events.push({ t: +((performance.now() - t0) / 1000).toFixed(2), kind: mm[1] === "1" ? "error" : "teleport", units: Number(mm[3]), expire: exp });
      }
      if (changed >= 4) rec.burst4++; // four new lines between two polls: some may have been overwritten
    };
    const frame = () => { rec.frames++; requestAnimationFrame(frame); }; requestAnimationFrame(frame);
    setTimeout(tick, 20);
    setInterval(poll, 10);
  });
}
// pred:<label> reports the lines since the previous report (segment) and all lines so far (total).
async function predictionReport() {
  return page.evaluate(() => {
    const r = globalThis.__csrsPred; if (!r) return { recorder: "absent" };
    const stats = evs => {
      const errs = evs.filter(e => e.kind === "error").map(e => e.units).sort((a, b) => a - b);
      const q = p => errs.length ? errs[Math.min(errs.length - 1, Math.floor(p * errs.length))] : null;
      return { errors: errs.length, teleports: evs.filter(e => e.kind === "teleport").length,
        over1: errs.filter(u => u > 1).length, over4: errs.filter(u => u > 4).length, over16: errs.filter(u => u > 16).length,
        p50: q(0.5), p95: q(0.95), max: errs.length ? errs[errs.length - 1] : null, sum: +errs.reduce((a, b) => a + b, 0).toFixed(3) };
    };
    const from = r.reported ?? 0; r.reported = r.events.length;
    const framesFrom = r.framesReported ?? 0; r.framesReported = r.frames;
    return { slotsFound: !!r.found, foundAt: r.foundAt, scans: r.scans, scanMs: Math.round(r.scanMs), maxTickMs: +r.maxTickMs.toFixed(1),
      heapBytes: r.heapBytes, polls: r.polls, frames: r.frames, burst4: r.burst4,
      segment: { frames: r.frames - framesFrom, ...stats(r.events.slice(from)), events: r.events.slice(from, from + 2000) },
      total: stats(r.events) };
  }).catch(e => ({ error: String(e) }));
}
if (playable) {
  await page.click("canvas").catch(() => undefined);
  if (process.env.CONSOLE_MUTE === "1") out({ kind: "console-mute", ...(await page.evaluate(() => { const c = globalThis.__csrsConsole; c.mute = true; return { calls: c.calls, chars: c.chars }; }).catch(e => ({ error: String(e) }))) });
  if (process.env.PREDICTION === "1") await startPredictionRecorder().catch(e => out({ kind: "prediction-recorder-failed", error: String(e) }));
  for (const action of (process.env.ACTIONS ?? "").split(" ").filter(Boolean)) {
    out({ kind: "action", action, at: +((Date.now() - started) / 1000).toFixed(1) });
    const [verb, ...rest] = action.split(":");
    const arg = rest.join(":");
    if (verb === "wait") await sleep(Number(arg));
    else if (verb === "key") { await page.keyboard.press(arg); await sleep(1); }
    else if (verb === "hold") { const [key, s] = arg.split(":"); const keys = key.split("+"); for (const k of keys) await page.keyboard.down(k); await sleep(Number(s)); for (const k of keys.reverse()) await page.keyboard.up(k); }
    else if (verb === "move") {
      const [x0, y0, x1, y1, steps] = arg.split(",").map(Number);
      const box = await Promise.race([
        page.evaluate(() => { const r = document.getElementById("canvas")?.getBoundingClientRect(); return r ? { x: r.x, y: r.y } : null; }),
        sleep(5).then(() => "timeout"),
      ]).catch(e => String(e));
      if (!box || typeof box === "string") out({ kind: "move-failed", error: box ?? "no canvas" });
      else {
        for (let i = 0; i <= steps; i++) {
          const ok = await Promise.race([page.mouse.move(box.x + x0 + (x1 - x0) * i / steps, box.y + y0 + (y1 - y0) * i / steps).then(() => true), sleep(5).then(() => false)]);
          if (!ok) { out({ kind: "move-failed", error: `mouse.move timed out at step ${i}` }); break; }
          await sleep(0.1);
        }
      }
    }
    else if (verb === "mark") out({ kind: "mark", text: arg.replaceAll("_", " ") });
    else if (verb === "shot") await page.screenshot({ path: `/out/${arg}.png` }).catch(e => out({ kind: "shot-failed", error: String(e) }));
    else if (verb === "mem") out({ kind: "mem", label: arg, ...(await page.evaluate(() => ({ wasm: (globalThis.__csrsMemories ?? []).map(m => m.buffer.byteLength), jsHeap: performance.memory?.usedJSHeapSize })).catch(e => ({ error: String(e) }))) });
    else if (verb === "stack") {
      // Debugging a hung page: pause it through the DevTools protocol and log the call stack (function names and
      // script locations only), then resume.
      const cdp = await context.newCDPSession(page);
      const paused = new Promise(r => cdp.once("Debugger.paused", r));
      await cdp.send("Debugger.enable");
      await cdp.send("Debugger.pause");
      const ev = await Promise.race([paused, sleep(20).then(() => null)]);
      out({ kind: "stack", label: arg, frames: ev ? ev.callFrames.slice(0, 40).map(f => `${f.functionName || "?"} @${f.url.split("/").pop()}:${f.location.lineNumber}:${f.location.columnNumber}`) : "pause timed out" });
      await cdp.send("Debugger.resume").catch(() => undefined);
      await cdp.detach().catch(() => undefined);
    }
    else if (verb === "pred") out({ kind: "prediction", label: arg, ...(await predictionReport()) });
    else if (verb === "audio") out({ kind: "audio", label: arg, ...(await page.evaluate(() => {
      const a = globalThis.__csrs.audio; if (!a) return { error: "page without audio=1" };
      const blocks = a.blocks.splice(0); return { rate: a.rate, nodes: a.nodes, blocks };
    }).catch(e => ({ error: String(e) }))) });
    else if (verb === "mouse") { await page.mouse.down(); await sleep(Number(arg)); await page.mouse.up(); }
    else if (verb === "cmd" || verb === "con") {
      // CSJS_ConsoleEdit does nothing while the console is closed (engine/client/console.c), so
      // "visible" probes it first: an unknown action only copies the text into the input line.
      const result = await page.evaluate(async ([command, open]) => {
        const m = globalThis.__csrs.module;
        const menu = a => m.ccall("CSJS_MenuAction", "string", ["string"], [a]);
        const edit = (a, t) => m.ccall("CSJS_ConsoleEdit", "string", ["string", "string"], [a, t]);
        const tick = () => new Promise(r => setTimeout(r, 150));
        if (open) { menu("open"); await tick(); menu("console"); await tick(); }
        const visible = edit("probe", "probe") === "probe";
        if (visible) edit("submit", command);
        if (open) { await tick(); edit("close", ""); await tick(); menu("resume"); await tick(); }
        return { visible };
      }, [command(arg), verb === "con"]).catch(e => ({ error: String(e) }));
      out({ kind: "cmd", command: arg, ...result });
    }
    if (failed) break;
  }
  await sleep(Number(process.env.STAY ?? 10));
  if (process.env.PREDICTION === "1") out({ kind: "prediction", label: "end", ...(await predictionReport()) });
}
const find = (process.env.FIND ?? "").split(",").filter(Boolean);
if (find.length) {
  const found = await page.evaluate((names) => {
    const FS = globalThis.__csrs?.module?.FS; const hits = [];
    const walk = (dir, depth) => {
      if (depth > 8) return;
      for (const name of FS.readdir(dir)) {
        if (name === "." || name === "..") continue;
        const path = (dir === "/" ? "" : dir) + "/" + name;
        if (["/proc", "/dev", "/sys"].includes(path)) continue;
        let stat; try { stat = FS.stat(path); } catch { continue; }
        if (FS.isDir(stat.mode)) walk(path, depth + 1);
        else if (names.includes(name.toLowerCase())) hits.push({ path, size: stat.size });
      }
    };
    if (FS) walk("/", 0);
    return hits;
  }, find.map((n) => n.toLowerCase())).catch((e) => [{ error: String(e) }]);
  out({ kind: "found", names: find, files: found });
}
const opened = await page.evaluate(() => [...globalThis.__csrs?.opened ?? []]).catch(() => []);
if (opened.length) out({ kind: "opened", files: opened });
const failedOpens = await page.evaluate(() => [...globalThis.__csrs?.failed ?? []]).catch(() => []);
if (failedOpens.length) out({ kind: "failed-opens", files: failedOpens });
out({ kind: "visit-end", ok: playable && !failed, playableCount, assetBytes: assetBase ? assetBytes() : undefined, zipBytes, seconds: +((Date.now() - started) / 1000).toFixed(1) });
await context.close();
server.close();
