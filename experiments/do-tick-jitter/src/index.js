// SPDX-License-Identifier: GPL-3.0-or-later
// Throwaway experiment: how regular is a fixed-rate tick inside a Durable Object?
// GET /?hz=100&seconds=10&mode=interval|timeout|alarm runs one measurement in a
// single Durable Object and returns tick-interval statistics as JSON.
// In production, Date.now() is frozen while code runs and advances between
// events, so the gap between two timer callbacks is still observable.
import { DurableObject } from "cloudflare:workers";

function stats(deltas, targetMs) {
  const s = [...deltas].sort((a, b) => a - b);
  const q = (p) => s[Math.min(s.length - 1, Math.floor(p * s.length))];
  const mean = s.reduce((a, b) => a + b, 0) / s.length;
  const jitter = s.reduce((a, b) => a + Math.abs(b - targetMs), 0) / s.length;
  return { ticks: s.length, target_ms: targetMs, mean_ms: +mean.toFixed(3), p50: q(0.5), p90: q(0.9),
           p99: q(0.99), max: s[s.length - 1], mean_abs_jitter_ms: +jitter.toFixed(3),
           late_over_2x: s.filter((d) => d > 2 * targetMs).length };
}

export class Ticker extends DurableObject {
  async run(hz, seconds, mode) {
    const target = 1000 / hz, n = Math.round(hz * seconds), deltas = [];
    if (mode === "alarm") {
      // One alarm at a time; reschedule from the handler (see alarm()).
      this.alarmState = { deltas, n, target, last: Date.now() };
      await this.ctx.storage.setAlarm(Date.now() + target);
      await new Promise((r) => (this.alarmDone = r));
      return stats(deltas, target);
    }
    await new Promise((resolve) => {
      let last = Date.now();
      const tick = () => {
        const now = Date.now(); deltas.push(now - last); last = now;
        if (deltas.length >= n) { if (mode === "interval") clearInterval(h); resolve(); }
        else if (mode === "timeout") setTimeout(tick, target);
      };
      const h = mode === "interval" ? setInterval(tick, target) : setTimeout(tick, target);
    });
    return stats(deltas, target);
  }
  async alarm() {
    const st = this.alarmState; if (!st) return;
    const now = Date.now(); st.deltas.push(now - st.last); st.last = now;
    if (st.deltas.length >= st.n) { this.alarmDone(); return; }
    await this.ctx.storage.setAlarm(Date.now() + st.target);
  }
}

export default {
  async fetch(req, env) {
    const u = new URL(req.url);
    const hz = Math.min(200, Math.max(1, +(u.searchParams.get("hz") || 100)));
    const seconds = Math.min(30, Math.max(1, +(u.searchParams.get("seconds") || 10)));
    const mode = ["interval", "timeout", "alarm"].includes(u.searchParams.get("mode")) ? u.searchParams.get("mode") : "interval";
    const stub = env.TICKER.get(env.TICKER.idFromName("jitter-" + mode));
    return Response.json({ mode, hz, seconds, ...(await stub.run(hz, seconds, mode)) });
  },
};
