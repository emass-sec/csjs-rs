# Stage A0 results (in progress: A0.0 to A0.4 done, A0.5 prepared)

Branch `stage/a0`. Tags: **[verified]** ran or measured in this stage; **[inferred]** reasoning; **[untested]** not run.
Paths into the CSJS tree are relative to `~/code/csjs/game/engine/engine/` unless stated.

## A0.0 Sign-on timeout probe (2026-11-28)

**Question.** If the loader downloads a map's files *inside* `Module.onMapResources` (that is, during sign-on), what drops the
connection, and when? This was the stage's riskiest assumption (`BUILD-PLAN.md` risk 4). Method and commands are in
`experiments/a0-signon-timeout/README.md`. In short:
- the unmodified built client (a patched **copy** that installs a hook which waits N s)
- headless Chromium
- the unmodified `csjs-public-server` on `de_dust2`
- an offline Docker network

### Results [verified]
Times are seconds from page load. In every run the WebSocket opened at about 11.7 s and the hook was called about 1.6 s later,
with **476 resources** for `de_dust2`.

| Hold | Server setting | Hook resolved | Outcome | Time from WS open to the event |
|---|---|---|---|---|
| 0 s | default | 13.7 | **playable** at 21.2, still connected 20 s later | 9.2 s |
| 30 s | default | 43.3 | **playable** at 51.0, still connected 20 s later | 39.3 s |
| 60 s | default | (73.3, too late) | **dropped** at 72.7: "Game engine disconnected before the game became playable." | 61.0 s |
| 120 s | default | never | **dropped** at 73.0 | 61.0 s |
| 60 s | `sv_connect_timeout 180` | 73.5 | **playable** at 81.1, still connected 20 s later | 69.3 s |
| 120 s | `sv_connect_timeout 180` | 133.3 | **playable** at 141.0, still connected 20 s later | 129.3 s |
| 120 s | patched `server.cfg` (`sv_connect_timeout 180`) | 133.4 | **playable** at 141.1 | 129.4 s |

- **Traffic keeps flowing during the hold.** Both directions carried about 300 WebSocket frames per 5 s (about 60 packets/s)
  for the whole hold. So the server's 60 s WebSocket idle timer (reset by every received message, `common/net_websocket.c:183`)
  and the client's `cl_timeout` (60 s since the last received packet, `client/cl_main.c:3180`) never come close to firing.
- **The cause is the server's sign-on timeout.** `SV_CheckTimeouts` (`server/sv_main.c:509-560`) drops a client still in
  `cs_connected` or `cs_spawning` once `sv_connect_timeout` seconds (default 60, `sv_main.c:45`) have passed since
  `connection_started`, unless a file-download fragment was acknowledged more recently. Browser-side downloads acknowledge no
  fragments, so they get no extension. The drop at exactly 61 s in both default runs matches this, and the A/B rows above
  confirm it.
- **Map changes get a fresh budget.** On `changelevel`, every connected client's `connection_started` is reset
  (`server/sv_init.c:632-639`), so the delta download for the next map gets its own 60 s [verified in code, not run].
- **Upstream difference.** Upstream Xash3D FWGS (`engine/server/sv_main.c` at `5d406526`, read 2026-11-28) also has
  `sv_connect_timeout 60`, but `sv_connect_timeout_ban` defaults to **1** there: a timed-out sign-on also bans the IP for
  2 minutes. CSJS sets the default to 0 and adds the download-acknowledgment extension. A future Rust engine (S4) must not copy
  the upstream ban default.
- **Not tested:** the Cloudflare tunnel and any reverse proxy in production. These are owner actions; the plan does not allow
  touching Cloudflare. A WebSocket that carries 60 packets/s is not idle, so an idle timeout there is unlikely to fire first
  [inferred].

### What this means for the loader [inferred from the measurements]
- **Budget inside the hook:** 60 s, minus about 1.6 s from WS open to the hook, minus about 7.7 s from resolving the hook to
  playable (precache and spawn must also finish before `cs_spawned`). That leaves about **50 s** on this machine. Headless
  SwiftShader is slow, so a real browser probably has a little more.
- At 50 s, the `de_dust2` map set (43.5 MB) needs about 7 Mbit/s. Global plus map set (90.6 MB, a first visit with nothing
  cached) needs about 15 Mbit/s. Both are uncompressed sizes; gzip on the wire lowers them.
- **Mitigations, in order:**
  1. **Prefetch before connecting** (already the design in `assets.md` 4.3 step 2). Ask the server for its map (`info` query),
     download base, global and the map set, then connect. Sign-on then finds everything cached and the hook resolves at once.
  2. **Watchdog inside the hook.** If the remaining downloads will not finish in about 40 s, reject the hook (the engine
     disconnects with a clear message), finish downloading, then reconnect automatically. The reconnect is cheap because the
     files are now cached.
  3. **Server-side cvar (owner decision 2026-11-28: yes, 180 s).** `sv_connect_timeout 180` in `server.cfg` needs no code
     change. The cost is that slots held by stuck sign-ons are freed later. The change is `patches/csjs/0001-sv-connect-timeout-180.patch`
     for `server/defaults/cstrike/server.cfg`. It applies cleanly to the fork at `16f4dbc` (`git apply --check`). This repo does not modify
     the fork. **The owner applied it** (2026-11-28): fork commit `0a99082` on `main` changes only `server.cfg`, with the same lines as
     the patch file, and `csjs-public-server:latest` was rebuilt (`5c40287b958b`). Its `/csjs/cstrike/server.cfg` is identical to
     the committed file [verified, read-only]. The previous build is kept as `csjs-public-server:before-timeout` (`965fa9b2f29f`). Verified end to end: the patched file was mounted over the image's `server.cfg`.
     The server log shows it run at map load. A 120 s hold became playable at 141.1 s (last table row) [verified].
     The budget inside the hook is then about **170 s** (180 minus the same ~10 s overhead) [inferred].
- **Config for the A0.6-A0.8 browser tests (owner decision 2026-11-28):** the runs use the production setting, 180 s, now built
  into `csjs-public-server:latest`. The key checks (prefetch path, first visit to `de_dust2`) also run once with 60 s, because
  the patch is a safety net, not a requirement. That run mounts the original two-line `server.cfg` over the image's, or uses the
  `before-timeout` image. Both results go in this file.
  4. **Map changes** cannot be prefetched by the map name the client is joining. Use the `nextmap` / mapcycle value when the
     server exposes it, and otherwise rely on the fresh 60 s and the fact that `halflife.wad` is shared (the `cs_office` delta
     is about 13 MB).

## A0.1 `csrs-assets scan` (2026-11-28)

- `crates/csrs-assets`: `scan <game-data> [-o manifest.json]` reproduces the CSJS packer's filter, lowercasing and font renaming
  (`scripts/prepare-assets.py`), and checks every name against the browser loader's rules (`game/client/src/assets.ts:41-44`).
  It writes `{"format": 1, "files": {name: {size, sha256}}}`, sorted. Dependencies: `serde`, `serde_json`, `sha2`, all
  MIT/Apache (`docs/dependencies.md`).
- **Tests:** 5 unit tests and 7 integration tests, all on synthetic trees generated by the tests. They cover the filter rules,
  the SHA-256 test vector, hashing in chunks larger than the 1 MiB read buffer, case duplicates, required files, symlinks
  (neither followed nor shipped), and JSON round-trip and determinism. All pass [verified].
- **Check against real data** (run locally, output in gitignored `private/`, not committed). `scan` on CSJS's prepared
  `game-data` gives **5,095 files, 761,972,562 bytes**. That is identical to `valve.zip`'s entry list: same names, every size
  equal, 0 extra and 0 missing. 202 sampled SHA-256 values (200 random files plus `halflife.wad` and `de_dust2.bsp`) match
  hashes of the zip entries. The run took 8 s [verified].
- **Correction to the study:** the unpacked size is **762 MB (727 MiB)** by the sum of file sizes. The study's "739 MB" figure
  was a different measure (probably disk usage). The 5,095 file count stands.
- **Effort:** A0.0 about half a day, as guessed. A0.1 well under a day. The CLI as a whole is still within the 3-5 day guess.

## A0.2 `csrs-assets deps` (2026-11-28)

- `deps <game-data> <map>...` promotes `experiments/map-deps` into the crate. New modules:
  - `bsp.rs`: BSP30 header, entity lump, texture lump.
  - `wad.rs`: WAD2/WAD3 directory.
  - `deps.rs`: resolution and reasons.

  `scan`'s walk is now a shared `scan::index`, so `deps` resolves names through the same packer rules and case handling as the
  manifest. Every file `deps` lists is therefore a manifest name. Output is TSV (`asset`, `size`, reasons from `world wad sky
  entity res res-entry side-file`) plus `MISSING` lines, with a one-line summary per map on stderr. No new dependencies.
- **Changes from the experiment:**
  - All reads are bounds-checked: malformed input returns an error, never a panic.
  - Miptex slots with offset `-1` are skipped.
  - Sentence names (`!NAME`) are skipped instead of being turned into `sound/NAME` paths.
  - Streamed sounds (`*path.wav`) lose the `*`.
  - Paths containing `..` or a drive letter are refused.
  - A listed WAD that is absent is reported when textures stay unresolved.
- **Tests:** 6 new unit tests (`bsp`, `wad`) and 4 integration tests on a synthetic BSP and synthetic WADs built by the test.
  They cover every reason, search order (`cstrike` before `valve`), the first listed WAD winning a duplicate texture, drive-letter
  `wad` paths, unresolved textures, `.res` comments and quotes, `*N` models, path escapes and malformed BSPs. The suite now has
  22 tests and all pass [verified].
- **Check against real data** (output in gitignored `private/deps/`) [verified]:
  - `de_dust2` and `cs_office`: the file lists and sizes are **identical** to `experiments/map-deps/out/*.static.tsv`
    (13 files / 43,446,804 B and 15 files / 51,013,977 B). 29/29 and 113/113 external textures resolve.
  - **All 150 maps** in the game data (CS and Half-Life) parse with no errors, and every external texture resolves.
    There are 17 `MISSING` lines in 7 Half-Life campaign maps: 12 sky images for skies the data does not ship, and 5 entity sounds.
    These are gaps in the game data, not parser misses.
  - A bug found and fixed on the way: `de_vertigo`'s `wad` key uses drive-letter paths (`d:\...`). The first version refused
    them, so all 51 of its textures went unresolved. The base name is now taken before normalizing, and the test covers it.
- **`goldsrc-rs` evaluation** (`experiments/goldsrc-rs-eval`): version 2.0.0 agrees with the crate's readers on **all 150 BSPs**
  (texture names, external flags, byte-identical entity lump) and **all 31 WADs** [verified]. It is not adopted for `deps`:
  - it fails a whole map on a `-1` miptex slot;
  - it rejects `WAD2`;
  - it needs Rust 1.85 or newer and five runtime and build crates;
  - its own readers are under 200 lines (without tests) and need no dependencies.

  It remains the candidate for the geometry lumps in later engine stages (`rust-ecosystem.md`).
- **Closed by A0.3:** `deps` cannot see code-driven precaches, which were 5 of 7 map-specific files on `de_dust2` and 26 of
  30 on `cs_office` in the study. `trace` and `sets` add them.
- **Effort:** A0.2 about half a day [measured].

## A0.3 `trace`, `sets`, `plan-upload` (2026-11-28)

- **Commands** (crate README has the full rules):
  - `trace` promotes `experiments/map-deps/trace-server.sh`: one `--rm` container of the existing `csjs-public-server` image runs
    every map under `strace`, with game data read-only and no published ports. Map names are passed as shell arguments. A map
    counts only if the console log shows ReGameDLL's `Mapchange to <map>` line.
  - `sets` filters each trace to manifest names (dropping directories, all WADs and all BSPs). It sets `global` to the intersection
    of all traces and each map to `(deps ∪ trace) − global`. It refuses a manifest whose names or sizes differ from the game data.
  - `plan-upload` re-hashes every file. Objects are keyed `a/<sha256[0..2]>/<sha256>`, and identical files share an object. Gzip is
    deterministic (best level, mtime 0, no name). A file is stored gzipped when that saves at least 10 % and 1 KiB. It needs no network.
  - The manifest gains optional `stored`/`stored_size` per file plus `sets` and `maps`, omitted when empty, so `scan` output is unchanged.
    `deps::map_name` now also refuses names starting with `-`.
- **Tests:** 13 new (4 `trace` parsing and argument tests, 3 gzip/key tests, 6 integration tests on synthetic data); 35 in
  total, all pass [verified]. One new direct dependency, `flate2` (pure-Rust backend; `dependencies.md`).
- **Trace check against the study** [verified]: `de_dust2` gives the same 597 paths as `experiments/map-deps/out/`. The study file
  has one more line, an empty one: `/data/` itself with the prefix stripped. So the study's "598 paths" (and the wasm study's
  "598 unique files" [inherited]) count that root directory as well.
- **All 25 CS maps traced** (with the pre-timeout image `965fa9b2f29f`; the rebuilt image differs only in `server.cfg`, so the
  traced file sets should not change [inferred]) in 10 min 29 s; every map loaded [verified]. Each trace kept 503-545 files after dropping 35-40
  directories, 31 WADs and 25 BSPs; no path was outside the manifest.
- **Correction:** the server opens **31** WADs (every WAD in the data), not 29 as the study wrote. The study's own trace file lists
  31. Fixed in `assets.md` and the `map-deps` README.
- **Sets from 25 maps** (private output: `private/manifest.sets.json`) [verified]:
  - `global`: **499 files, 47,154,837 B**. That is identical to the two-map intersection in the study, so the shared set is stable
    as maps are added.
  - `de_dust2` 18 files / 43,488,746 B and `cs_office` 41 files / 51,318,115 B: identical to the study's map-specific sets.
  - Per-map sets range from 6.1 MB (`cs_siege`) to 61.4 MB (`cs_havana`). All 25 maps plus `global` are 912 files, 272 MB.
- **Upload plan** (private output: `private/upload-plan.tsv`), in 41 s [verified]:
  - 5,095 files become **4,887 objects** (identical contents shared), 752,373,680 B.
  - Stored: **407,712,337 B (54.2 %)**, with 4,468 objects gzipped.
  - Largest savings: `.bsp` 305 MB to 132 MB, `.tga` 91 to 35 MB, `.bmp` 35 to 10 MB, `.wav` 78 to 51 MB, `.wad` 108 to 83 MB.
    `.mp3` stays as is (gzip saves 2 %).
- **Predicted transfers for the exit criteria** (from the manifest; base set still unmeasured, A0.7) [verified arithmetic]:

  | Visit | Files | Uncompressed | Stored (gzip where chosen) |
  |---|---|---|---|
  | first `de_dust2`: global + map set | 517 | 90,643,583 B | 59,007,799 B |
  | then `changelevel cs_office`: delta | 40 | 13,404,019 B | 8,939,792 B |

  The `cs_office` delta (13.4 MB) matches the design's "about 13 MB". Its largest files are `cs_bdog.wad`, the BSP and the overview.
- **Input for your gzip question** (`BUILD-PLAN.md` A0 "ask before continuing"): gzip storage saves 46 % overall, 35 % on the
  first `de_dust2` visit. The CDN check follows below.

### Does the CDN compress these files itself? (docs read 2026-11-28, URLs in `sources.md`)
- **Default compressed types** [verified docs]: Cloudflare compresses on the fly only a fixed list of mostly text, font, JSON and
  wasm types. **None of our types is in it:** not `application/octet-stream` (BSP, WAD), `image/bmp`, `image/x-tga`/`image/tga`,
  `audio/wav`/`audio/x-wav`/`audio/wave`, or `audio/mpeg`. The only image types listed are icons and SVG.
- **Algorithms** [verified docs]: gzip, Brotli and Zstandard. The default depends on the plan (Free: Zstandard, Pro/Business:
  Brotli, Enterprise: gzip), limited by the visitor's `Accept-Encoding`. Minimum response size is 48 B (gzip) or 50 B (others).
  Only 200 (and 403/404) responses are compressed. `Cache-Control: no-transform` turns it off, and compressing may drop `Content-Length`.
- **Compression Rules** [verified docs]: all plans can match on extension and media type to choose algorithms. The page does
  **not** say that a rule can add a type outside the default list [not answered by the docs].
- **R2 behind a custom domain** [not answered by the docs]: the R2 pages do not say whether Cloudflare compresses R2 responses,
  or what happens to objects uploaded with `Content-Encoding: gzip`.
- **Decision (your stated default; the docs do not show that the CDN compresses these types):** store compressible files
  gzipped, decompress in the loader with `DecompressionStream("gzip")`, keep SHA-256 on the uncompressed file, keep MP3s as is.
  `plan-upload` already does this: its rule (saves at least 10 % and 1 KiB) leaves all 27 MP3s as they are (gzip would save 2 %).
- **Consequences for A0.5** [inferred]:
  - Upload gzipped objects with a neutral `Content-Type` (`application/octet-stream`) and **without** `Content-Encoding: gzip`.
    Otherwise the browser's `fetch` would decompress them itself, and the loader would decompress twice.
  - Add `no-transform` to `Cache-Control`, so a later compression rule cannot re-encode them.
  - **Caching:** Cloudflare's default cache decides by file extension, and our keys (`a/<xx>/<sha256>`) have none. A Cache Rule
    for the `a/` prefix ("eligible for cache") is probably needed, or the CDN will not cache the objects. Check this in A0.5.

- **Not done here:** writing the gzipped objects to a staging folder for upload belongs to A0.5, from the same `upload::gzip`, so
  `stored_size` stays exact. The manifest has no `build` field yet (A0.4).
- **Effort:** A0.3 about half a day [measured].

## A0.4 Manifest format 1 frozen (2026-11-28)

- **Schema:** `crates/csrs-assets/schema/manifest-v1.schema.json` (draft 2020-12).
  - Required: `format` (const `1`), `build`, `files`.
  - Optional: `sets` (only `base` and `global`) and `maps`.
  - Per file, `size` and `sha256` are required. `stored` (`"gzip"`) and `stored_size` are **optional** but must come together, so
    the storage decision can still change (your instruction). Unknown fields are refused at every level.
- **Build field:** UTC `YYYY-MM-DDTHH:MM:SSZ`. `scan`, `sets` and `plan-upload` each stamp a new one when they write, and
  `SOURCE_DATE_EPOCH` makes the output reproducible.
- **Rust model:** `deny_unknown_fields`. `from_json` checks the format before parsing the rest, then runs `validate()`. That covers
  the schema's rules plus cross-references a schema cannot express (set members exist, lists sorted and unique, map bytes add up,
  case-insensitive uniqueness).
- **Tests:** 7 new (2 unit tests for the date formatter, and 5 integration tests). The integration tests cover a byte-for-byte
  round trip of the example, schema and model agreement on every property, optional-but-paired storage fields, the required
  format and build, and 15 malformed variants. **42 tests in total, all pass** [verified].
- **Independent check** [verified]: Python `jsonschema` 4.26.0 (in a `--rm` `python:3.12-slim` container, `schema/check.py`)
  confirms the schema is valid draft 2020-12. It accepts the example and the real manifests from `scan`, `sets` and `plan-upload`.
  It rejects 12 malformed variants (format 2, no build, unpaired storage fields, unknown storage, uppercase hash, bad root,
  hidden part, backslash, control character, unknown set, uppercase map, extra field). It accepts an identity file without
  storage fields and the mixed-case font name.
- **Real data regenerated** with format 1 [verified]: 5,095 files, `global` 499, 25 maps, `de_dust2` 43,488,746 B, 4,887
  objects stored in 54.2 %: unchanged from A0.3. Output is in `private/manifest.json`.
- **Effort:** A0.4 about 2 hours [measured].

## A0.5 Hosting, prepared (2026-11-28; you run the Cloudflare and R2 steps)

- **Plan and commands:** `docs/a0-hosting.md`. It covers the object layout and headers per prefix, the custom domain, CORS (dashboard
  and Wrangler shapes), the Cache Rule for `a/` and `m/`, the rclone remote, upload order (objects, manifest, pointer), checks and
  rollback. It uses placeholders only.
- **Docs findings** (URLs in `sources.md`):
  - Cloudflare caches by file extension only, and our keys have none, so the Cache Rule is **required** [verified docs].
  - The custom domain's zone must be in the bucket's account [verified docs].
  - CORS has two JSON shapes, one for the dashboard and one for Wrangler [verified docs].
  - Not settled by the docs, so step 7e tests them [check]: whether R2 sends stored `Cache-Control` metadata as the origin header;
    whether rclone's `--header-upload` maps `Content-Type` and `Cache-Control` for S3; and that the edge adds no
    `Content-Encoding` to `octet-stream`.
- **No `Content-Encoding` anywhere:** gzipped objects are uploaded as `application/octet-stream` with `no-transform`, and the loader
  decompresses them.
- **`stage` command** (new): it writes `a/<xx>/<sha256>`, `m/<build-id>.json` and `m/latest.json` into a folder outside any git
  work tree, which it checks. `build-id` is `build` without `-` and `:`, so keys and file names stay simple.
  - 3 new tests: objects decode to the manifest's hashes, duplicates share an object, the pointer is right, a rerun resumes,
    and it refuses a folder inside a repo and changed sources. **45 tests in total, all pass** [verified].
- **Real-data dry run** in the session scratchpad [verified]: 4,887 objects and 407,712,337 B in 40 s. `gzip -dc`/`sha256sum`
  on every object found **0 mismatches**, and no partial files were left. Staging inside the repo is refused. The staged bytes
  were deleted afterwards.
- **Effort:** A0.5 preparation about 2 hours [measured]. Your part (sections 2-4 and 6-7 of the plan) is a guess of 1-2 hours.


## A0.5 local, A0.6 loader, A0.7 base set: local end-to-end (2026-12-07, session 6)
Local only by D8 (the R2 hosting may come back; see `STATUS.md`). Harness: `e2e/a0/run.sh` runs the unmodified
`csjs-public-server:latest` (180 s timeout), `csrs-assets serve` on a staged tree, and headless Chromium (Playwright image,
memory capped at 5 GiB) on an `--internal` Docker network. Client: fork clone branch `a0-loader`. All numbers [verified: ran].

### A0.7 base-set trace (`run.sh trace`, archive path, `de_dust2`)
- Playable at 28.1 s with `valve.zip` (421,881,826 B). The trace hook saw 5,101 opens. About 4,460 of them are the archive
  being written into `/rodir`, with 0 bytes read. **639 files were read** (117,207,295 B).
- 469 of the 639 are already in `global`, 18 are in the `de_dust2` map set, and 5 are client build files, not assets (the two
  `cl_dlls` `.so` files, `filesystem_stdio.so`, `libref_gles3compat.so`, `cstrike.rc`). That leaves 147 candidates.
- **27 of the candidates are WADs the engine only indexes**: 326 KB read of 69 MB. Xash3D mounts every `*.wad` it finds in
  a game directory as an archive at startup and reads its directory (`filesystem/searchpath.c:139-160` and `:200-220`). So
  WADs a map doesn't name stay in the map sets (from the BSP `wad` key). The exceptions are `decals.wad`, because
  `Host_InitDecals` looks decals up in it on every map (`engine/common/host.c:584-592`), and `cached.wad`, whose `cstrike`
  copy had lumps read past its directory. Both are kept for `valve/` and `cstrike/`.
- **Base set: 124 files, 6,508,080 B**: 120 files that were fully read (sprites, HUD and UI `.tga`, `resource/`, fonts,
  `titles.txt`, models and sounds the client loads) plus the four WADs above. `csrs-assets base` applied it to the manifest:
  0 overlap with `global`, 0 map-set entries moved. The list is in gitignored `private/base/base.txt`; the 23 excluded WADs
  are in `private/base/excluded-wads.txt`.

### Bug found and fixed in the A0.6 loader
The first `visits` run fell back to `valve.zip` on every visit: `Invalid asset manifest: bad path
"cstrike/gfx/fonts/FiraSans-Regular.ttf"`. The loader required lowercase names, but the packer keeps this one font name in
the case the engine opens (`paths.rs`, `FONT_NAMES`). `resolve()` also lowercased engine paths before an exact lookup, so it
could never find that file. Fix (fork `a0-loader`): refuse only case-insensitive duplicates, and resolve through a
lowercased index. A regression test was added; client tests 63/63. The D6 fallback itself worked on every visit (playable,
and the second visit read from the `/rodir` cache with 0 bytes downloaded).

### `run.sh visits` after the fix (staged manifest with base; 4,887 objects, 407,712,337 B staged)
| Visit | Objects | Bytes sent | Manifest requests | Playable | `valve.zip` |
|---|---|---|---|---|---|
| First, `de_dust2`, empty profile | 589 | 59,321,026 | 2 (1,071,959 B) | 14.0 s | not used |
| Second, same profile | 0 | 0 | 1 (pointer, 94 B) | 11.5 s | not used |
| `changelevel cs_office` during the visit | 40 | 8,939,792 | 1 | 12.0 s (before the change) | not used |
| Corrupted cache entry (`valve/gfx.wad` overwritten in IndexedDB) | 0 from the server | 0 | 2 | 13.0 s | not used |

- **First visit vs `valve.zip`:** 59.3 MB on the wire against 421.9 MB, and playable in 14.0 s against 28.1 s on the same
  machine. The manifest predicts 583 unique objects (641 names, 59,286,250 B stored): all were sent. There were 6 extras:
  the shell-casing sounds `cstrike/sound/player/pl_shell1.wav`, `valve/sound/player/pl_shell{2,3}.wav` and
  `valve/sound/weapons/sshell{1,2,3}.wav` (34,776 B). They are in no set, so the server-precache fallback fetched them.
  They are candidates for `global`.
- **Map change:** exactly the 40 files the manifest predicts for `cs_office` minus what was already cached (8,939,792 B
  stored); 0 missing, 0 extra. The server log confirms the map change. The client's re-entry after it isn't separately
  logged, because the harness reports only the first `playable` event.
- **Corrupted entry:** the loader detected the SHA-256 mismatch and fetched the file again. The asset server logged no
  request, so the copy came from the browser's HTTP cache. That is expected with `immutable` content-addressed keys.
- Every asset response was 200 (635 in total). There were no page errors and no other client errors.
- **Not yet run:** `run.sh fallback-zip` (asset server down) and the 60 s timeout repeat (see Decisions in `STATUS.md`).

## A0 completion runs (2026-12-07, session 6, after D9-D11)
All numbers [verified: ran], from `e2e/a0/run.sh` with the unmodified `csjs-public-server:latest`, headless Chromium (5 GiB
cap), the fork clone's `a0-loader` client, and manifest build `2026-12-07T12:18:32Z`: base set 130 files / 6,579,542 B (the six
shell-casing sounds added), global 499 files. Byte counts come from the asset server's log, and since this round also from the
browser (unique URLs, network bytes only). Locally the two agree exactly.

### R2 (`run.sh r2`; the browser loads from `<assets-host>` over the internet)
| Visit | Objects | Bytes (browser count) | Manifest | Playable |
|---|---|---|---|---|
| First, `de_dust2`, empty profile | 589 | 59,598,973 | 259,589 B (CDN-compressed JSON) | 15.5 s with a warm edge cache; 36.5 s on the very first, cold-cache run |
| Second | 0 | 0 | pointer only | 11.5 s |
| `changelevel cs_office` | 40 | 8,964,080 | pointer only | after the change the client read all of `cs_office.bsp` (4,679,872 B) and its overview |
- The R2 byte count is 277,947 B (0.47 %) above the local count for the same 589 objects. The CDN does not re-encode the
  objects: 40 sampled objects requested with browser-style `Accept-Encoding` came back with no `Content-Encoding` and exactly
  their stored size [verified]. The difference is in how the browser reports body sizes over HTTPS/HTTP/2 [inferred].
- No missing files: no "not in the asset manifest" message, 0 failed asset requests.

### Fallbacks (A0.8)
- **Removed from the map set** (`run.sh removed`; `make-removed-stage.py` dropped `valve/sound/debris/metal2.wav` from the
  `de_dust2` set): the server names it at sign-on and the loader fetched it from the asset server; it is in `/rodir` at its
  size (6,670 B).
- **Removed from the manifest entirely** (`valve/sound/debris/metal3.wav`): the loader logged "1 server resource(s) are not
  in the asset manifest: sound/debris/metal3.wav". The engine's own in-band download (`dlfile` over the game WebSocket, defaults
  `sv_allowdownload 1`, `cl_allowdownload 1`: `engine/server/sv_main.c:55`, `engine/client/cl_main.c:45`) delivered it to
  `/persist/cstrike_downloads/sound/debris/metal3.wav` at its size (6,158 B). **First test of that path over WebSocket.**
- **Asset server down** (`run.sh fallback-zip`): 3 failed asset requests, then `valve.zip` (421,881,826 B), playable at 30.6 s.

### 60 s sign-on timeout (`SERVER_CFG` = the fork's original two-line `server.cfg`, no `sv_connect_timeout`)
`run.sh visits` passes unchanged: first visit playable at 14.5 s, second 11.5 s, `changelevel` 40 objects / 8,939,792 B,
corrupted entry re-fetched. The prefetch (an `info` query before the game socket opens) means the downloads happen before
sign-on, so the 180 s setting is a safety net, not a requirement, for these maps.

### Local `run.sh visits` (repeat with the final manifest)
First visit 589 objects / 59,321,026 B (583 for base + global + `de_dust2`, plus the 6 shell sounds now in base; none fetched
by fallback), playable 14.2 s; second visit 0 objects; `changelevel` 40 objects / 8,939,792 B; corrupted cache entry detected
and re-fetched.

### Loader and test fixes in this round (fork clone `a0-loader`)
- `navigator.storage.persist()` was already requested on the on-demand path (`client.ts`, after the first files arrive);
  a lifecycle test now checks it.
- A timing flake in the info-socket test (about 1 run in 8) fixed: it now waits on time, not on event-loop turns. 63/63 tests,
  0/20 failures of the lifecycle file.

### Exit criteria (BUILD-PLAN section 7, A0)
| Criterion | Result |
|---|---|
| First visit to `de_dust2` transfers about base + 47 MB + 43 MB, and the client joins and plays | met: 6.6 + 47.2 + 43.5 MB of files, 59.3 MB on the wire (gzip, D10); local and R2 |
| Second visit transfers only the manifest | met: the 94 B pointer (the build manifest comes from the browser cache) |
| `changelevel cs_office` transfers only its delta (about 13 MB) | met: exactly the 40 predicted files, 13.4 MB of files, 8.9 MB on the wire; `cs_office` loaded |
| A corrupted IndexedDB entry is detected by hash and refetched | met |
| A file removed from a map set is recovered by a fallback | met, for both a map-set and a whole-manifest removal |
