# 7. On-demand asset delivery

Date: 2026-11-28. Requirement: the final client downloads only the files the current map needs, not one large archive.
Paths are relative to `~/code/csjs/game/` unless stated. Tags: **[verified]** read in code, ran or measured this session;
**[inherited]** from the wasm study; **[inferred]** design reasoning, not tested. This document lists file *names* and
*sizes* only. No asset content is in this repo.

## Summary
- **Today** the browser downloads one `valve.zip` (**421,881,826 bytes**, 5,095 files, 739 MB unpacked, all 25 maps) before
  the engine starts, unpacks it into MEMFS at `/rodir`, and persists the whole tree in IndexedDB via IDBFS [verified].
- **Measured need for one map:** about **47 MB global** (game-library precaches common to every map) + **43-51 MB per map** + an
  unmeasured client-only base (HUD, menus, fonts). That is roughly **a quarter** of today's unpacked download for the first map,
  and only the map delta for later maps [verified sizes; base set not measured].
- **The engine already has the hook this needs.** In the wasm build, sign-on pauses resource checking, hands the server's full
  resource list to JavaScript through `Module.onMapResources(map, resources)`, waits for the promise, rescans the filesystem
  (so new WADs are picked up) and clears the "missing" flag of every file that now exists. **The TypeScript client does not
  implement the hook** in this snapshot [verified].
- **Dependency analysis needs two sources.** Static BSP parsing finds the used WADs, sky and overview files, but misses most
  map-specific *game-library* precaches (gibs and debris sounds by `material` index, door sounds by index, hostage sounds by class).
  The server's real precache list covers those. One server run per map at build time gives it [verified by experiment].
- **Proposal:** an early, independent stage (works with the existing C server and the unmodified engine wasm): a Rust CLI
  `csjs-assets` that builds a content-addressed manifest plus per-map sets, R2 hosting of individual files, and a TypeScript loader
  with an IndexedDB cache validated by SHA-256.

## 1. How the client gets assets today [verified]
| Step | Where | What happens |
|---|---|---|
| Build | `~/code/csjs/scripts/prepare-assets.py` | Copies `valve/` and `cstrike/` from a Steam install, filtered by directory (`detail events gfx maps media models overviews resource sound sprites`) and extension, lowercases every path, adds two browser fonts, and writes `website/public/valve.zip` (deflate level 1) plus the unpacked `game-data/` the server mounts |
| Fetch | `client/src/assets.ts:30-34` | `fetch(valve.zip)` as a single response (URL default `/valve.zip?v=2`, `client/src/client.ts:1396`) |
| Unpack | `assets.ts:37-61` | `zip.js` reads all entries, validates paths (`valve/` or `cstrike/` only, no control characters, no dot parts, no case-duplicates), requires `valve/gfx.wad` and `cstrike/liblist.gam`, writes every file into MEMFS under `/rodir` |
| Cache | `assets.ts:64-65`, `client/src/persistence.ts:4`, `:93` | `/rodir` is an IDBFS mount; a marker file `/rodir/.valve-zip-source` stores the archive URL; `FS.syncfs` persists the whole tree. Player config lives separately in `/persist` |
| Start | `client.ts:1401-1430` | Only after `assets.ensure()` is the engine started with `-rodir /rodir` (`client.ts:995`) and connected |

**Engine download paths that already exist:**
1. **Browser sign-on hook** (wasm build only), `engine/engine/client/parse/cl_parse.c`:
   - `CL_PrepareBrowserAssets` (`:52-76`) builds `Module.csjsAssetRequest = {status: 1, map, resources: [...]}` from the
     resource list. It skips decals, skins and names starting with `*` `!` `#`, adds the `sound/` prefix for sounds, applies
     `COM_IsSafeFileToDownload`, and calls `Module.onMapResources(map, resources)`. Resolve -> status 2, reject -> status -1.
   - `CL_BrowserAssetsPending` (`:28-50`): while status is 1, resource batching waits (`:473-474`, `:438`); on 2 it runs
     `FS_Rescan_f()` and clears `RES_WASMISSING` for files that now exist; on -1 it disconnects with "Could not download or
     verify required map assets."
   - The TS type declares the hook (`client/src/runtime/xash.d.ts:28`), but nothing sets it; a test asserts it is undefined
     with the note "the browser loads the manifest before connecting" (`client/test/lifecycle.test.mjs:165`).
2. **Classic GoldSrc downloads**, used for resources still missing after the hook: `CL_CheckFile` (`engine/client/cl_custom.c:40-83`)
   uses HTTP (`HTTP_AddDownload`, `engine/common/http/net_http_xash.c:1171`) if the server sent a download URL
   (`svc_resourcelocation`, `cl_parse.c:2008`; server cvar `sv_downloadurl`, `server/sv_main.c:59`), otherwise asks the
   server in-band with `dlfile <path>` (`cl_custom.c:82`; server `SV_DownloadFile_f`, `server/sv_client.c:2049`, `:3078`,
   allowed by `sv_allowdownload` default 1, `sv_main.c:55`; client `cl_allowdownload` default 1, `client/cl_main.c:45`).
   The in-band path sends the file as netchan file fragments (LZSS-compressed, `protocol.md`) and should work over the WebSocket
   transport [inferred, not tested]. Whether the native HTTP downloader works in the Emscripten build was not checked.

## 2. Computing the file set for a map [verified unless tagged]
| Source | Where in the code | What it contributes | Static? |
|---|---|---|---|
| **Server resource list** (sent at connect as `svc_resourcelist`) | `server/sv_init.c:376-430` `SV_CreateResourceList`, sent by `SV_SendResources` (`server/sv_custom.c:544`) | Every precached **generic file**, **sound** (`sound/` prefix added client-side), **model** (the world BSP, studio models, sprites; inline `*N` brush models are listed with size 0, `sv_init.c:413-419`, and the browser hook skips them), **event script**, and **decal names** (decals live in `decals.wad`) | No: it is the game library's `PrecacheModel`/`PrecacheSound` calls, made in code |
| **Used WADs** | `SV_CreateGenericResources`, `sv_init.c:350-366`: adds every WAD with `usage > 0` to the generic precache; usage is counted per external texture at load (`common/mod_bmodel.c:2838-2851`) | Only the WADs that actually hold textures the map uses | Yes: worldspawn `wad` key (`mod_bmodel.c:2386-2388`) + miptex entries with `offsets[0] == 0` (external) looked up in each WAD's directory (`common/wadfile.h:94-118`) |
| **`.res` file** | `sv_init.c:353-358`: `maps/<map>.res`, then `reslist.txt` | Extra files a mapper lists | Yes |
| **Entity lump** | `LUMP_ENTITIES` 0 (`common/bspfile.h:94`) | Explicit paths (`model`, `gibmodel`, `message` for `ambient_generic` sounds, `skyname`). **Not** the indirect ones: `material`, `movesnd`/`stopsnd` indices and per-class precaches are decided by the game library | Partly |
| **Sky** | worldspawn `skyname` -> `sv_skyname` (ReGameDLL `dlls/world.cpp:458`) -> client loads `gfx/env/<name>{rt,bk,lf,ft,up,dn}` (`engine/client/dll_int/ref_common.c:33`, `:116`) | 6 images per map, **client-only** (the server never opens them) | Yes |
| **Map side files** | `maps/<map>_detail.txt` (`mod_bmodel.c:3150-3163`), `overviews/<map>.txt`/`.bmp` (`engine/client/cl_scrn.c:383-398`; cs16 `cl_dll/hud_spectator.cpp:1052`), `maps/<map>.txt` (briefing) | Client-only extras | Yes (check by name) |
| **Client built-ins** | `CL_AddClientResources`, `engine/client/cl_tent.c:119-` (7 default sprites `cl_tent.c:48-58`, shell bounce sounds) | Small fixed set | Fixed list |
| **Client base set** (no map names it) | Engine startup (`gfx.wad`, `fonts.wad`, console font), menus (`mainui`: `gfx/shell`, `resource/`), cs16 HUD (`sprites/hud.txt` and the sprites it lists, `resource/*.res`, `titles.txt`), browser fonts | Needed before the menu shows | **Must be measured** in the browser (see design 3.5); not measurable from the server |

## 3. Experiment results (`experiments/map-deps`)
| Set | de_dust2 | cs_office |
|---|---|---|
| Static analysis (Rust): files / bytes | 13 / 43,446,804 | 15 / 51,013,977 |
| ... of which WADs used / listed | 2 / 3 (`cs_dust.wad`, `halflife.wad`) | 2 / 2 (`cs_bdog.wad`, `halflife.wad`) |
| External textures resolved | 29 of 29 | 113 of 113 |
| Server opened under `/data` (strace, production entrypoint) | 598 paths, 562 files | 625 paths |
| Global set (opened for both maps, excluding WADs and BSPs) | 499 files, **47,154,837 B** | same |
| Map-specific (static ∪ server-only) | 18 files, **43,488,746 B** | 41 files, **51,318,115 B** |
| Map-specific files the static parser missed | 5 of 7 (debris sounds) | 26 of 30 (gibs, debris, door and hostage sounds, `smoke.spr`) |
| Found statically but never opened by the server | sky ×6, overview ×2 | sky ×6, overview ×2 |

Two more lessons: the server opens **every** WAD in the game directories (31; first written as 29, corrected in A0.3 from the same trace file) and **24 other maps' BSPs** at startup, so a raw
server file trace overstates per-map needs. The resource list (WADs with usage > 0) is the precise source, and so is the
filtered trace used here. `valve/halflife.wad` (37.9 MB) is shared by both maps, so the cache pays for it once.

## 4. Design

### 4.1 Manifest (built by the Rust CLI; names, sizes and hashes only)
```json
{
  "format": 1,
  "build": "2026-11-28T00:00:00Z",
  "files": {
    "valve/halflife.wad": { "size": 37914096, "sha256": "<64 hex>", "stored": "gzip", "stored_size": 0 }
  },
  "sets": {
    "base":   ["valve/gfx.wad", "..."],
    "global": ["cstrike/models/player/gign/gign.mdl", "..."]
  },
  "maps": {
    "de_dust2": { "files": ["cstrike/maps/de_dust2.bsp", "cstrike/cs_dust.wad", "valve/halflife.wad", "..."], "bytes": 43488746 }
  }
}
```
- Paths are lowercase (the current packer already lowercases, `prepare-assets.py`), relative to the game root, using the same
  validation rules as `assets.ts:41-44`.
- The hash is SHA-256 of the **uncompressed** file, so validation is about the game file and not the transport.
- About 5,100 entries: a few hundred KB of JSON, smaller compressed [inferred]. Fetched with a short cache lifetime; its URL is versioned.

### 4.2 Hosting on R2 (docs read 2026-11-28)
- Objects are **content-addressed**: `a/<sha256[0..2]>/<sha256>` with `Cache-Control: public, max-age=31536000, immutable`.
  Identical files across builds and maps are stored and cached once. Manifests live at `m/<build>.json`, with a small
  `m/latest.json` pointer.
- Compressible types (BSP, WAD, TGA, BMP, WAV) are stored **gzip-compressed** and decompressed in the browser with
  `DecompressionStream` [inferred: avoids depending on CDN content-encoding behaviour]. `stored`/`stored_size` say which.
- Serve through a **custom domain** with Cloudflare Cache (the docs say `r2.dev` is rate-limited and meant for development).
  Add a CORS rule (`AllowedOrigins` the site, `AllowedMethods` GET/HEAD) if the assets origin differs from the site [verified
  docs]. Egress is free; Class B reads cost $0.36 per million beyond 10 million per month; storage $0.015/GB-month beyond 10 GB
  [verified docs]. The full game data is about 0.74 GB [verified], so storage cost is negligible.
- **Uploading is your action.** The CLI writes an upload *plan* (local path -> object key); the files never enter this repo.

### 4.3 Client loader (TypeScript, in the CSJS client; replaces `GameAssets`)
1. Fetch the manifest. Open IndexedDB `csjs-assets` with one object store `blobs` keyed by SHA-256 (value: bytes, last-used time).
   Ask for `navigator.storage.persist()` [inferred].
2. Before `callMain`: ensure **base ∪ global**, then write them into MEMFS `/rodir` (not IDBFS: the cache is keyed by hash, so the
   tree can be rebuilt from it). If the launcher knows the server's map (for example from an `info` query, which works over the
   WebSocket [inherited]), prefetch that map set too, before connecting. That avoids downloading during sign-on.
3. Implement `Module.onMapResources(map, resources)`: wanted = `maps[map].files` ∪ `resources` (the server's own list) ∪ sky and
   side files; fetch the ones missing in IndexedDB, **verify SHA-256** (`crypto.subtle.digest`), store, write into `/rodir`, resolve.
   The engine then rescans and continues sign-on (`cl_parse.c:41-49`). On a hash mismatch: refetch once, then reject (the engine
   disconnects with a clear message).
4. Map change: the hook runs again on every sign-on (`CL_BatchResourceRequest(true)` -> `CL_PrepareBrowserAssets`), so only the
   delta is fetched.
5. Eviction: least-recently-used map sets first, never base or global; trim when `navigator.storage.estimate()` says usage is near
   the quota [inferred].

### 4.4 Fallbacks for files the analysis missed
1. **Server-named files** that are not in the manifest's map set arrive in `resources` anyway, so step 3 covers them, provided
   the manifest has an entry for the path.
2. If a server-named file is not in the manifest at all, leave it missing and resolve. The engine's own `CL_CheckFile` path then
   asks the server for it in-band with `dlfile` (section 1, item 2) [inferred, untested over WebSocket]. This is slow but needs no
   new code.
3. **Client-only files** (sky, overview, HUD) are opened synchronously by the engine and cannot wait for the network. Wrap
   `FS.open` (or use Emscripten's FS tracking hooks) to record `ENOENT` under `/rodir`; fetch those files by path
   (`/f/<path>` via a small redirect, or from the manifest when present) into the cache for next time; report them so the next
   manifest build adds them. Visible effect for the current session: for example, the default skybox (`ref_common.c:126-130`).

### 4.5 Building the sets (Rust CLI `csjs-assets`, proposed for this repo)
| Subcommand | Does | Basis |
|---|---|---|
| `scan <game-data>` | Walk the files, apply the packer's filter rules, compute size + SHA-256, write `files` | `prepare-assets.py` rules |
| `deps <map>` | Static analysis: used WADs (texture lookup), sky, entity paths, `.res`, side files | `experiments/map-deps` (works today) |
| `trace <map>` | Run the existing server image for the map and record the files it opens, minus WADs and other maps' BSPs | `experiments/map-deps/trace-server.sh` (works today) |
| `sets` | `global` = intersection of all maps' traces; `maps[m]` = deps(m) ∪ (trace(m) − global); `base` = the browser-recorded list (4.4 item 3, recorded once from a scripted session: menu -> join -> HUD -> scoreboard -> buy menu) | |
| `plan-upload` | Object keys and gzip decision per file; no network | |

Dependencies would be small, well-known crates (`sha2`, `flate2`, `serde_json`) [inferred]. `goldsrc-rs` (MIT) could replace the
hand-written BSP and WAD readers (`rust-ecosystem.md`).

## 5. Stage proposal: "A0, on-demand assets" (independent; see `plan.md`)
- **Independent:** no server change and no engine change. The engine hook already exists in the wasm build. Only the TS loader
  (in the CSJS repo, not this one) and the asset hosting change. It can run before or in parallel with stage 1.
- **It works when** (unmodified engine wasm, existing C server): (1) a first visit to `de_dust2` downloads about base + 47 MB + 43 MB
  uncompressed (less on the wire) instead of the 422 MB archive, and the client joins and plays; (2) a second visit downloads only
  the manifest; (3) `changelevel cs_office` downloads only its delta (about 13 MB: `cs_bdog.wad` and the hostage, gib and debris
  files; `halflife.wad` is reused) [arithmetic on measured sets]; (4) a corrupted IndexedDB entry is detected by hash and refetched;
  (5) a file deliberately removed from the map set is recovered through fallback 4.4.
- **Effort (guess):** CLI 3-5 days; loader and cache 5-10 days; base-set recording 1-2 days.
- **Riskiest assumption:** that downloading tens of MB *during* sign-on (when the map was not prefetched) does not hit a server or
  WebSocket timeout (the WS idle timer is 60 s, `net_websocket.c:160`, `:183`; the engine's client timeout was not checked). The
  mitigation is prefetching by map name before connecting.

## 6. Public repo hygiene
Manifests and the experiment output contain only paths, sizes and hashes. Experiment output goes to the gitignored
`experiments/map-deps/out/`. Asset bytes, `valve.zip` and the R2 upload never touch this repo.
