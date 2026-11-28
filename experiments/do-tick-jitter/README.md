# do-tick-jitter (optional target: Cloudflare Durable Objects)

**Question.** A game server needs a steady tick (Xash3D's dedicated default is `sys_ticrate` 100,
`~/code/csjs/game/engine/engine/common/host.c:195`). How regular is a fixed-rate tick inside a Durable Object, using
`setInterval`, chained `setTimeout`, or the Alarms API?

**What it does.** `src/index.js` defines one Durable Object class `Ticker`. `GET /?hz=100&seconds=10&mode=interval|timeout|alarm`
records the gap between consecutive tick callbacks with `Date.now()` and returns p50/p90/p99/max, the mean absolute deviation from
the target, and the count of ticks later than 2× the target. On the edge, `Date.now()` is frozen *during* execution but
advances between events (Cloudflare "Performance and timers" docs, dateModified 2026-10-27), so gaps between callbacks stay
measurable.

**Command (local only, what I ran):**
```sh
./run-local.sh   # node:22-slim, --rm; ca-certificates and wrangler@4 installed inside the container only; no Cloudflare account
```

**Result, local workerd via `wrangler dev` (2026-11-28, WSL2 host):**
| Mode | Target | Mean | p50 | p99 | Max | Mean abs. jitter | > 2× target |
|---|---|---|---|---|---|---|---|
| `setInterval` 100 Hz | 10 ms | 11.119 ms | 11 | 12 | 14 | 1.119 ms | 0 of 1000 |
| chained `setTimeout` 100 Hz | 10 ms | 11.116 ms | 11 | 12 | 14 | 1.116 ms | 0 of 1000 |
| chained alarms 100 Hz | 10 ms | 10.432 ms | 10 | 11 | 12 | 0.432 ms | 0 of 1000 |
| `setInterval` 20 Hz | 50 ms | 51.08 ms | 51 | 52 | 52 | 1.08 ms | 0 of 200 |

**Reading (local only).** Timers fire about 1 ms late each time, so a naive "one sim step per callback" loop runs at about 90 Hz
instead of 100. A Rust server in a DO must use a **fixed-timestep accumulator** (step the simulation by elapsed time, not by
callback count), which is the design in `docs/legacy-to-modern.md` row 5 anyway. **Local timers are not edge timers**: Cloudflare
documents that timer behaviour differs in local development. These numbers prove only that the code path works.

**Edge measurement (not run, requires your Cloudflare account; I may not touch Cloudflare):**
```sh
npx wrangler deploy        # from this folder, with your own account; creates one Worker + one DO class
curl "https://do-tick-jitter.<your-subdomain>.workers.dev/?hz=100&seconds=10&mode=interval"
npx wrangler delete        # remove it afterwards
```
Cost of one run: one request plus about 10 s of DO duration (well inside the included usage, see FEASIBILITY.md).
