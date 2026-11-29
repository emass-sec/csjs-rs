# STATUS (resume point)

Updated: 2026-11-28, session 4. **Current stage: A0 (on-demand assets), branch `stage/a0`.** A0.0 to A0.3 are done.
**A0.3 done and committed on `stage/a0`. Stopped before A0.4.**
The study (sessions 1-2) is complete on `main`: `1655192`, `0fe2aa7`, plus your `362868d` (BUILD-PLAN.md).

## Stage A0 progress (`BUILD-PLAN.md` section 7, results in `docs/a0-results.md`)
| Task | State | Commit |
|---|---|---|
| A0.0 sign-on timeout probe | done: the server's `sv_connect_timeout` (60 s) drops a held sign-on 61 s after the WebSocket opens; with 180 s, a 120 s hold works | `5c048eb` |
| A0.1 `csrs-assets scan` | done: 12 tests on synthetic data; real data gives 5,095 files and 761,972,562 B, identical to `valve.zip` | `c4cfb5b` |
| A0.2 `deps <map>` | done: identical to the experiment on `de_dust2`/`cs_office`; all 150 maps parse with every texture resolved; `goldsrc-rs` evaluated (agrees on 150/150 maps, not adopted) | `876b741` |
| `sv_connect_timeout 180` (your decision) | patch in `patches/csjs/`, applies cleanly to `16f4dbc`, verified by mounting it in the probe (120 s hold playable); **not applied to the fork** | `876b741` |
| A0.3 `trace`, `sets`, `plan-upload` | done: 25 CS maps traced; `global` 499 files / 47.2 MB and the `de_dust2`/`cs_office` sets identical to the study; upload plan 4,887 objects, 54.2 % stored size with gzip; 35 tests | A0.3 commit on `stage/a0` |
| A0.4-A0.8 | not started | |

## Waiting on you
1. Apply `patches/csjs/0001-sv-connect-timeout-180.patch` in your fork and rebuild the server image (owner action, see `patches/README.md`).
2. Go-ahead for A0.4 (manifest v1 schema and round-trip test).
3. Your call, needed by A0.5: store objects gzipped (`plan-upload` now measures it: 46 % smaller overall) or rely on CDN compression (`a0-results.md` A0.3).
4. Optional, owner action: repeat the 60 s hold through the production Cloudflare tunnel (the probe was offline only).
5. Optional, from the study: deploy `experiments/do-tick-jitter` to your own Cloudflare account.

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
  - `private/`: `manifest.scan.json` from real data (names, sizes and hashes) and `hygiene-patterns.txt`; from A0.3
    `traces/` (25 raw traces, paths only), `traces.log`, `manifest.stored.json`, `manifest.sets.json`, `upload-plan.tsv`.
  - `experiments/a0-signon-timeout/work/`: a client copy and the Playwright driver, about 37 MB.
  - `experiments/a0-signon-timeout/out/`: probe logs.
  - `experiments/map-deps/{out,target}/`, `experiments/goldsrc-rs-eval/{out,target}/`.
  - `private/deps/`: `deps` output from real data (names and sizes). `private/cfg/server.cfg`: the patched config used by the probe.
  - `experiments/rust-gamedll-stub/run.log`.
- Not created by this work, left alone: `csjs-public-server`, `csjs-launcher` and all other images and containers. A0.3's
  `trace` ran `csjs-public-server` in `--rm` containers; none are left.
- `~/code/csjs`: at your request a branch `a0-connect-timeout` (`919ef31`, the timeout patch) and image `csjs-public-server:a0`
  were created; both were later removed outside this session. The fork is again a clean `main` at `16f4dbc`; `919ef31` is only in its reflog.

## Next (after your go)
A0.4: freeze manifest v1 (JSON schema, round-trip test, `build` field), then A0.5 hosting plan and staging of gzipped objects.
