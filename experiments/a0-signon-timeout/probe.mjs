// SPDX-License-Identifier: GPL-3.0-or-later
// Drives headless Chromium: load the client copy, connect, hold sign-on in
// onMapResources for HOLD seconds, and record what happens. One JSON object
// per line on stdout (events, plus WebSocket frame counts per 5 s window).
import { chromium } from "/work/node_modules/playwright/index.mjs";
import { serve } from "/probe/serve.mjs";

const hold = Number(process.env.HOLD ?? "0");
const ws = process.env.WS_URL;
const out = obj => console.log(JSON.stringify(obj));
const server = await serve(8080);
const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"] });
const page = await browser.newPage({ viewport: { width: 800, height: 600 } });

let hookAt = null, playableAt = null, endAt = null, finished;
const done = new Promise(r => (finished = r));
const frames = { sent: 0, recv: 0 };
page.on("websocket", sock => {
  out({ kind: "ws-open", url: sock.url() });
  sock.on("framesent", () => frames.sent++);
  sock.on("framereceived", () => frames.recv++);
  sock.on("close", () => { out({ kind: "ws-close", t: Date.now() }); });
});
page.on("console", msg => {
  const text = msg.text();
  if (!text.startsWith("PROBE ")) return;
  const ev = JSON.parse(text.slice(6));
  out(ev);
  if (ev.kind === "hook-called") hookAt = ev.t;
  if (ev.kind === "playable") playableAt = ev.t;
  if (["error", "exit", "start-failed"].includes(ev.kind) && endAt === null) endAt = Date.now() + 5000;
});
page.on("pageerror", e => out({ kind: "pageerror", message: String(e) }));

const ticker = setInterval(() => {
  out({ kind: "frames", window_s: 5, sent: frames.sent, recv: frames.recv, sinceHook: hookAt !== null });
  frames.sent = frames.recv = 0;
}, 5000);
const started = Date.now();
const watchdog = setInterval(() => {
  const now = Date.now();
  if (endAt !== null && now > endAt) finished("ended-by-event");
  if (playableAt !== null && endAt === null) endAt = now + 20000; // stay 20 s to see it stays connected
  if (now - started > (360 + hold + 60) * 1000) finished("probe-timeout");
}, 500);

await page.goto(`http://localhost:8080/?hold=${hold}&ws=${encodeURIComponent(ws)}`);
const reason = await done;
clearInterval(ticker); clearInterval(watchdog);
out({ kind: "probe-end", reason, hold, hookAt, playableAt });
await browser.close();
server.close();
