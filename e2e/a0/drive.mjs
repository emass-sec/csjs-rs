// SPDX-License-Identifier: GPL-3.0-or-later
// One visit in headless Chromium with a persistent profile (IndexedDB and HTTP cache
// survive between visits). Env: VISIT (name), PROFILE (dir), QUERY (page query string),
// ACTIONS (space-separated: wait:<s> key:<Key> hold:<Key>:<s> cmd:<console command> mark:<text>),
// STAY (seconds to stay after the actions). Writes one JSON object per line to stdout.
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
let playable = false, failed = false;
page.on("console", msg => {
  const text = msg.text();
  if (!text.startsWith("E2E ")) return;
  const ev = JSON.parse(text.slice(4));
  if (ev.kind === "console" && !/asset|manifest|game files|valve\.zip|resource|cache|Evicted|download|SHA-256|map/i.test(ev.line)) return;
  out(ev);
  if (ev.kind === "playable") playable = true;
  if (["error", "start-failed"].includes(ev.kind)) failed = true;
});
page.on("pageerror", e => out({ kind: "pageerror", message: String(e) }));
const sleep = s => new Promise(r => setTimeout(r, s * 1000));
const started = Date.now();
await page.goto(`http://localhost:8080/?${process.env.QUERY}`);
while (!playable && !failed && Date.now() - started < 300_000) await sleep(0.5);
out({ kind: "visit-playable", ok: playable, seconds: +((Date.now() - started) / 1000).toFixed(1) });
if (playable) {
  await page.click("canvas").catch(() => undefined);
  for (const action of (process.env.ACTIONS ?? "").split(" ").filter(Boolean)) {
    const [verb, ...rest] = action.split(":");
    const arg = rest.join(":");
    if (verb === "wait") await sleep(Number(arg));
    else if (verb === "key") { await page.keyboard.press(arg); await sleep(1); }
    else if (verb === "hold") { const [key, s] = arg.split(":"); await page.keyboard.down(key); await sleep(Number(s)); await page.keyboard.up(key); }
    else if (verb === "mark") out({ kind: "mark", text: arg.replaceAll("_", " ") });
    else if (verb === "cmd") {
      const result = await page.evaluate((command) => {
        const m = globalThis.__csrs.module;
        m.ccall("CSJS_ConsoleEdit", "string", ["string", "string"], ["submit", command]);
        return true;
      }, arg.replaceAll("_", " ")).catch(e => String(e));
      out({ kind: "cmd", command: arg, result });
    }
    if (failed) break;
  }
  await sleep(Number(process.env.STAY ?? 10));
}
const opened = await page.evaluate(() => [...globalThis.__csrs?.opened ?? []]).catch(() => []);
if (opened.length) out({ kind: "opened", files: opened });
out({ kind: "visit-end", ok: playable && !failed, zipBytes, seconds: +((Date.now() - started) / 1000).toFixed(1) });
await context.close();
server.close();
