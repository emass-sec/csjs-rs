# Stage A0 results (in progress: A0.0 to A0.3 done)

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
     for `server/defaults/cstrike/server.cfg`. It applies cleanly to the fork at `16f4dbc` (`git apply --check`) but is not applied,
     because this repo does not modify the fork. Verified end to end: the patched file was mounted over the image's `server.cfg`.
     The server log shows it run at map load. A 120 s hold became playable at 141.1 s (last table row) [verified].
     The budget inside the hook is then about **170 s** (180 minus the same ~10 s overhead) [inferred].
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
- **All 25 CS maps traced** in 10 min 29 s; every map loaded [verified]. Each trace kept 503-545 files after dropping 35-40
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
  first `de_dust2` visit. Leaving it to the CDN depends on whether it compresses `application/octet-stream` objects from R2,
  which I have not checked [untested].
- **Not done here:** writing the gzipped objects to a staging folder for upload belongs to A0.5, from the same `upload::gzip`, so
  `stored_size` stays exact. The manifest has no `build` field yet (A0.4).
- **Effort:** A0.3 about half a day [measured].

