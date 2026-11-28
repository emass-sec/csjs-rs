# STATUS (resume point)

Updated: 2026-11-28, session 3. **Current stage: A0 (on-demand assets), branch `stage/a0`.** A0.0 and A0.1 are done.
**Stopped before A0.2, waiting for you.**
The study (sessions 1-2) is complete on `main`: `1655192`, `0fe2aa7`, plus your `362868d` (BUILD-PLAN.md).

## Stage A0 progress (`BUILD-PLAN.md` section 7, results in `docs/a0-results.md`)
| Task | State | Commit |
|---|---|---|
| A0.0 sign-on timeout probe | done: the server's `sv_connect_timeout` (60 s) drops a held sign-on 61 s after the WebSocket opens; with 180 s, a 120 s hold works | probe commit on `stage/a0` |
| A0.1 `csrs-assets scan` | done: 12 tests on synthetic data; real data gives 5,095 files and 761,972,562 B, identical to `valve.zip` | `c4cfb5b` |
| A0.2 `deps <map>` | **not started, waiting for your go** | |
| A0.3-A0.8 | not started | |

## Waiting on you
1. Go-ahead for A0.2 (promote `experiments/map-deps` into `csrs-assets deps`, evaluate `goldsrc-rs`).
2. Decision from A0.0: raise `sv_connect_timeout` on the server (for example 180 in `server.cfg`), or rely on prefetch plus a
   watchdog in the hook only. My recommendation is to do both: the design already prefetches, and the cvar is a cheap safety net.
3. Optional, owner action: repeat the 60 s hold through the production Cloudflare tunnel (the probe was offline only).
4. Optional, from the study: deploy `experiments/do-tick-jitter` to your own Cloudflare account.

## Tools added this stage
- `scripts/cargo.sh`: cargo in `rust:1-bookworm` as your user, offline unless `NET=1`.
- `scripts/hygiene.sh`: checks staged changes. Private patterns go in the gitignored `private/hygiene-patterns.txt`, created
  locally with your hostname.

## Machine state created by this study and stage
- Docker images: `rust:1-bookworm` (2.24 GB, kept), **`mcr.microsoft.com/playwright:v1.65.1-noble` (3.67 GB, pulled for A0.0;
  keep for A0.6-A0.8 browser checks, or remove with `docker rmi`)**. No containers, volumes or networks left
  (`csrs-a0-probe` was removed after each run).
- Gitignored folders:
  - `target/`: build output and `target/.cargo-home` crate cache.
  - `private/`: `manifest.scan.json` from real data (names, sizes and hashes) and `hygiene-patterns.txt`.
  - `experiments/a0-signon-timeout/work/`: a client copy and the Playwright driver, about 37 MB.
  - `experiments/a0-signon-timeout/out/`: probe logs.
  - `experiments/map-deps/{out,target}/`.
  - `experiments/rust-gamedll-stub/run.log`.
- Not created by this work, left alone: `csjs-public-server`, `csjs-launcher` and all other images and containers.
- `~/code/csjs` was only read (clean tree, `16f4dbc`).

## Next (after your go)
A0.2 `deps`, then A0.3 `trace`, `sets`, `plan-upload`, then A0.4 manifest v1 schema.
