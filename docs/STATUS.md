# STATUS (resume point)

Updated: 2026-11-28, session 4. **Current stage: A0 (on-demand assets), branch `stage/a0`.** A0.0 to A0.4 are done.
**A0.4 done and committed on `stage/a0`. Stopped before A0.5 (your go needed).**
The study (sessions 1-2) is complete on `main`: `1655192`, `0fe2aa7`, plus your `362868d` (BUILD-PLAN.md).

## Stage A0 progress (`BUILD-PLAN.md` section 7, results in `docs/a0-results.md`)
| Task | State | Commit |
|---|---|---|
| A0.0 sign-on timeout probe | done: the server's `sv_connect_timeout` (60 s) drops a held sign-on 61 s after the WebSocket opens; with 180 s, a 120 s hold works | `5c048eb` |
| A0.1 `csrs-assets scan` | done: 12 tests on synthetic data; real data gives 5,095 files and 761,972,562 B, identical to `valve.zip` | `c4cfb5b` |
| A0.2 `deps <map>` | done: identical to the experiment on `de_dust2`/`cs_office`; all 150 maps parse with every texture resolved; `goldsrc-rs` evaluated (agrees on 150/150 maps, not adopted) | `876b741` |
| `sv_connect_timeout 180` (your decision) | patch in `patches/csjs/`, applies cleanly to `16f4dbc`, verified by mounting it in the probe (120 s hold playable); **not applied to the fork** | `876b741` |
| A0.3 `trace`, `sets`, `plan-upload` | done: 25 CS maps traced; `global` 499 files / 47.2 MB and the `de_dust2`/`cs_office` sets identical to the study; upload plan 4,887 objects, 54.2 % stored size with gzip; 35 tests | `20e12b1` |
| CDN compression check | done: Cloudflare compresses none of our types by default; your default applies (gzip compressible types, MP3 as is); keys without extension may need a Cache Rule (A0.5) | A0.4 commit |
| A0.4 manifest format 1 | done: `schema/manifest-v1.schema.json`, `build` field, `stored`/`stored_size` optional; 42 tests; checked with Python `jsonschema` | A0.4 commit |
| A0.5-A0.8 | not started | |

## Waiting on you
1. **History:** the production hostname is in `BUILD-PLAN.md` in local commits `362868d` (where it came in), `c4cfb5b`, `5c048eb`,
   `876b741` and `20e12b1`. It is removed from the working tree in the A0.4 commit. Nothing has been pushed (no remote). Rewrite
   history before the first push, or not? Not rewritten.
2. Clarify "apply the timeout patch extended to 180 s, do not touch `~/code/csjs`": the patch already sets 180 s, and the only place it
   is applied without touching the fork is the probe's mounted `private/cfg/server.cfg`.
3. Go-ahead for A0.5 (hosting plan: custom domain, CORS, cache rule, staging gzipped objects; you run the upload).
4. Optional, owner action: repeat the 60 s hold through the production Cloudflare tunnel (the probe was offline only).
5. Optional, from the study: deploy `experiments/do-tick-jitter` to your own Cloudflare account.

## Tools added this stage
- `scripts/cargo.sh`: cargo in `rust:1-bookworm` as your user, offline unless `NET=1`.
- `scripts/hygiene.sh`: checks staged changes. Private patterns go in the gitignored `private/hygiene-patterns.txt`, created
  locally with your hostname.

## Machine state created by this study and stage
- Docker images: `rust:1-bookworm` (2.24 GB, kept), `python:3.12-slim` (179 MB, pulled for the A0.4 schema check; keep or `docker rmi`), **`mcr.microsoft.com/playwright:v1.65.1-noble` (3.67 GB, pulled for A0.0;
  keep for A0.6-A0.8 browser checks, or remove with `docker rmi`)**. No containers, volumes or networks left
  (`csrs-a0-probe` was removed after each run).
- Gitignored folders:
  - `target/`: build output and `target/.cargo-home` crate cache.
  - `private/`: `manifest.scan.json` from real data (names, sizes and hashes) and `hygiene-patterns.txt`; from A0.3
    `traces/` (25 raw traces, paths only), `traces.log`, `manifest.stored.json`, `manifest.sets.json`, `upload-plan.tsv`; from
    A0.4 `manifest.scan.json`, `manifest.sets.json` and `manifest.json` regenerated as format 1, `sets.log`.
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
A0.5 (after your go): hosting plan and commands (custom domain, CORS, `Cache-Control: public, max-age=31536000, immutable, no-transform`,
a Cache Rule for `a/*`, no `Content-Encoding` on gzipped objects), a `stage` step that writes gzipped objects with `upload::gzip`, and an rclone plan you run.
