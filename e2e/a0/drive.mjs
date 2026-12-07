// SPDX-License-Identifier: GPL-3.0-or-later
// One visit in headless Chromium with a persistent profile (IndexedDB and HTTP cache
// survive between visits). Env: VISIT (name), PROFILE (dir), QUERY (page query string),
// ACTIONS (space-separated: wait:<s> key:<Key> hold:<Key>:<s> mouse:<s> (hold the left button)
// cmd:<console command> (only works while the console is open) con:<console command> (opens the
// in-game menu and the console, submits, closes both) mark:<text>; "_" in commands becomes a space unless the command contains "%", then it is URI-decoded),
// STAY (seconds to stay after the actions), DEADLINE (hard stop in seconds), FIND (comma-separated file names to look for in the
// browser's filesystem at the end, e.g. files the engine downloaded itself).
// Asset bytes are counted in the browser (responses under the page's assets= URL), so runs
// against R2 are measured the same way as runs against the local asset server.
// Writes one JSON object per line to stdout.
import { chromium } from "/work/node_modules/playwright/index.mjs";
import { serve } from "/harness/serve.mjs";

const out = obj => console.log(JSON.stringify({ visit: process.env.VISIT, ...obj }));
let zipBytes = 0;
const server = await serve(8080, size => { zipBytes += size; out({ kind: "valve-zip-served", bytes: size }); });
const context = await chromium.launchPersistentContext(process.env.PROFILE, {
  viewport: { width: 800, height: 600 },
  args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
});
const page = context.pages()[0] ?? await context.newPage();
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
  if (ev.kind === "console" && !/asset|manifest|game files|valve\.zip|resource|cache|Evicted|download|SHA-256|map/i.test(ev.line)) return;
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
if (playable) {
  await page.click("canvas").catch(() => undefined);
  for (const action of (process.env.ACTIONS ?? "").split(" ").filter(Boolean)) {
    out({ kind: "action", action, at: +((Date.now() - started) / 1000).toFixed(1) });
    const [verb, ...rest] = action.split(":");
    const arg = rest.join(":");
    if (verb === "wait") await sleep(Number(arg));
    else if (verb === "key") { await page.keyboard.press(arg); await sleep(1); }
    else if (verb === "hold") { const [key, s] = arg.split(":"); await page.keyboard.down(key); await sleep(Number(s)); await page.keyboard.up(key); }
    else if (verb === "mark") out({ kind: "mark", text: arg.replaceAll("_", " ") });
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
out({ kind: "visit-end", ok: playable && !failed, playableCount, assetBytes: assetBase ? assetBytes() : undefined, zipBytes, seconds: +((Date.now() - started) / 1000).toFixed(1) });
await context.close();
server.close();
