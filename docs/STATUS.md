# STATUS (resume point)

Updated: 2026-11-29, session 5. **Current stage: A0 (on-demand assets), branch `stage/a0`.** A0.0 to A0.4 are done; A0.5 is prepared.
**A0.5 prepared; plan amended 2026-11-29 (section 4b: CORS through the shared cache, 7e checks use GET and test it), and scripted:
`scripts/a0-hosting.sh` (plan section 0; tested offline against a mock API only). Owner actions not yet run.**
The study (sessions 1-2) is complete on `main`: `1655192`, `0fe2aa7`, plus your `bc68c7f` (BUILD-PLAN.md).

## Stage A0 progress (`BUILD-PLAN.md` section 7, results in `docs/a0-results.md`)
| Task | State | Commit |
|---|---|---|
| A0.0 sign-on timeout probe | done: the server's `sv_connect_timeout` (60 s) drops a held sign-on 61 s after the WebSocket opens; with 180 s, a 120 s hold works | `3c65737` |
| A0.1 `csrs-assets scan` | done: 12 tests on synthetic data; real data gives 5,095 files and 761,972,562 B, identical to `valve.zip` | `a85c247` |
| A0.2 `deps <map>` | done: identical to the experiment on `de_dust2`/`cs_office`; all 150 maps parse with every texture resolved; `goldsrc-rs` evaluated (agrees on 150/150 maps, not adopted) | `4ed6528` |
| `sv_connect_timeout 180` (your decision) | patch in `patches/csjs/`, verified by mounting it in the probe (120 s hold playable). **Applied by you** in the fork: `0a99082` on `main` (only `server.cfg`, same change as the patch file); `csjs-public-server:latest` rebuilt (`5c40287b958b`), its `/csjs/cstrike/server.cfg` checked identical to the committed file | patch file `4ed6528`; fork `0a99082` |
| A0.3 `trace`, `sets`, `plan-upload` | done: 25 CS maps traced; `global` 499 files / 47.2 MB and the `de_dust2`/`cs_office` sets identical to the study; upload plan 4,887 objects, 54.2 % stored size with gzip; 35 tests | `629bc36` |
| CDN compression check | done: Cloudflare compresses none of our types by default; your default applies (gzip compressible types, MP3 as is); keys without extension may need a Cache Rule (A0.5) | `792e8e0` |
| A0.4 manifest format 1 | done: `schema/manifest-v1.schema.json`, `build` field, `stored`/`stored_size` optional; 42 tests; checked with Python `jsonschema` | `792e8e0` |
| A0.5 hosting (prepared) | `docs/a0-hosting.md` plan and commands; `stage` command (45 tests; real dry run 4,887 objects, 0 mismatches). Prepared and committed; owner actions not yet run | A0.5 commit on `stage/a0` |
| A0.6-A0.8 | not started | |

## Waiting on you
1. Your steps in `docs/a0-hosting.md` section 0 (`scripts/a0-hosting.sh`; dashboard only for the two tokens), then send me the
   masked output of `verify`, `verify-sample` and `verify-pointer` to record.
2. Optional, owner action: repeat the 60 s hold through the production Cloudflare tunnel (the probe was offline only).
3. Optional, from the study: deploy `experiments/do-tick-jitter` to your own Cloudflare account.

## Decisions recorded this session
- **History rewritten (2026-11-28, your decision):** the production hostname was in `BUILD-PLAN.md` in five local commits.
  - `git filter-branch --index-filter` on `main` and `stage/a0` only. It rewrote that one blob, using sed rules from a gitignored
    file, so the hostname never appeared on a command line. Commit messages and author fields had no hits, so there was no message filter.
  - Old -> new: `362868d`->`bc68c7f`, `c4cfb5b`->`a85c247`, `5c048eb`->`3c65737`, `876b741`->`4ed6528`, `20e12b1`->`629bc36`,
    `806f2a5`->`792e8e0`. `1655192` and `0fe2aa7` are unchanged.
  - Each new commit differs from the old one only in `BUILD-PLAN.md`; messages, authors and dates are unchanged, and the final
    tree is identical. Then: `refs/original/` deleted, reflog expired, `gc --prune=now`.
  - Verified clean: `git log --all -S` (with and without `-i`), every blob of every commit, every object in the store, and
    `hygiene.sh --all`. The backup bundle (kept outside the repo) and the sed rules were deleted after verification.
  - No remote, nothing pushed.
- **Timeout config for browser tests (your decision):** A0.6-A0.8 browser runs use the production setting, 180 s, which
  `csjs-public-server:latest` now ships (fork `0a99082`), so no mount is needed. The key checks (prefetch path, first visit to
  `de_dust2`) also run once with **60 s**, because the patch is a safety net, not a requirement. Since the rebuild that means
  mounting the original two-line `server.cfg` (without `sv_connect_timeout`) over the image's, or using your
  `csjs-public-server:before-timeout` image. Both results are recorded in `a0-results.md`.

- **D6 confirmed (2026-11-28, your decision):** the A0.6 loader keeps the existing `valve.zip` path as a fallback for **at least
  one release** (`BUILD-PLAN.md` section 12, D6). The on-demand manifest path is the default, and the `.zip` path stays working
  for when the manifest or CDN path fails. It is removed only in a later release, once the on-demand path has proven itself.

## Tools added this stage
- `scripts/cargo.sh`: cargo in `rust:1-bookworm` as your user, offline unless `NET=1`.
- `scripts/a0-hosting.sh`: A0.5 Cloudflare/R2 setup, staging, upload and checks; you run it, with an env file outside the repo.
- `scripts/hygiene.sh`: checks staged changes. Private patterns go in the gitignored `private/hygiene-patterns.txt`, created
  locally with your hostname.

## Machine state created by this study and stage
- Docker images: `rust:1-bookworm` (2.24 GB, kept), `python:3.12-slim` (179 MB, pulled for the A0.4 schema check; you will remove it), **`mcr.microsoft.com/playwright:v1.65.1-noble` (3.67 GB, pulled for A0.0;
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
  `trace` ran `csjs-public-server` (then the pre-timeout build, `965fa9b2f29f`) in `--rm` containers; none are left.
  You rebuilt `csjs-public-server:latest` from fork `0a99082` (`5c40287b958b`), and the old build is tagged
  `csjs-public-server:before-timeout` (`965fa9b2f29f`).
- `~/code/csjs`: at your request a branch `a0-connect-timeout` (`919ef31`, the timeout patch) and image `csjs-public-server:a0`
  were created; both were later removed outside this session. You then committed the timeout patch on the fork's `main` as
  `0a99082` (parent `16f4dbc`). The fork is a clean `main` at `0a99082`. This repo still only reads it.

## Next (after your go)
A0.6 loader on a fork branch, once the hosting checks pass. Browser runs use `csjs-public-server:latest` (180 s); the key checks repeat once with a 60 s config (see Decisions).

