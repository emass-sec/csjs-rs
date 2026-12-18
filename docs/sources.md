# Sources

Every source was read or run on **2026-11-28** unless stated. Local paths use `~`.

## Local repositories (read-only, not modified)
- `~/code/csjs`: single commit `16f4dbc` ("Initial commit", 2026-11-18). Clean working tree at the start and end of the session.
  - `server/Dockerfile`, `server/amxx-xash.patch` (line 50), `Makefile`, `LICENSE`, `NOTICE`, `licenses/valve-hl1-sdk/LICENSE`
  - `game/client/Dockerfile`, `game/client/src/client.ts:1030-1110`, `scripts/build-client.sh`
  - Engine (`game/engine/`): `wscript:100-120`; `engine/wscript:178-278`; `engine/eiface.h` (whole), `engine/physint.h:15-135`,
    `engine/progdefs.h`, `engine/edict.h`; `engine/server/sv_game.c:786-861`, `:1095-1115`, `:2523-2554`, `:5225-5330`;
    `engine/server/sv_client.c:150-222`, `:330-520`, `:840-990`, `:1360-1600`, `:2905-2925`, `:3070-3100`, `:3197-3300`;
    `engine/server/sv_phys.c:2100-2125`; `engine/server/sv_init.c:355`, `:511`, `:656`, `:1028`; `engine/server/sv_world.c:110-126`;
    `engine/server/server.h:129`, `:300-310`, `:377-379`, `:630`; `engine/common/protocol.h` (whole);
    `engine/common/netchan.h:25-180`; `engine/common/net_chan.c:160-300`, `:640-700`, `:1520-1990`;
    `engine/common/net_ws.c:20-110`, `:240-250`, `:660-940`, `:1260-1300`, `:1495-1660`;
    `engine/common/net_websocket.c` (whole, 307 lines); `engine/common/common.c:180-230`; `engine/common/net_encode.c:20-30`,
    `:355-370`, `:610-905`; `engine/common/mod_bmodel.c:600-640`, `:2280-2370`, `:2620-2930`, `:3990-4070`;
    `engine/common/mod_sprite.c:210-305`; `engine/common/mod_studio.c:1126`, `:1256`; `engine/common/model.c:340-352`;
    `engine/common/host.c:150-200`, `:620-760`, `:1205-1220`, `:1450-1470`; `engine/platform/posix/sys_posix.c:105-130`;
    `engine/platform/posix/lib_posix.c:20-140`; `engine/client/cl_main.c:66`, `:420-430`, `:1700-1760`;
    `engine/client/parse/cl_parse.c:940-950`, `:1030-1045`, `:1800-1810`; `common/bspfile.h:25-165`; `common/xash3d_types.h:1-15`;
    `common/q_client.h:30-53`; `common/pmove.h:26-45`; `public/crclib.c`, `public/crclib.h:25-40`; `pm_shared/pm_defs.h` (header);
    `3rdparty/library_suffix/include/build.h` (location only).
  - cs16-client (`game/cs16-client/`): `LICENSE`, `CMakeLists.txt:15-80`, `cl_dll/cdll_int.cpp:195-215`, `cl_dll/cl_util.h:30-40`,
    all `HOOK_MESSAGE` uses in `cl_dll/`, `pm_shared/pm_shared.cpp` (diffed against ReGameDLL's copy; lines 40-45, 1940-1980).
  - ReGameDLL (`game/cs16-client/3rdparty/ReGameDLL_CS/`): `LICENSE`, `LICENSE-TRANSITION.md`, `dist/delta.lst` (structure only),
    `regamedll/CMakeLists.txt:170-200`, `:370-390`; `regamedll/pm_shared/pm_shared.cpp` (`REGAMEDLL_*` blocks at 1556, 1638, 1928,
    2039, 2174, 2199, 3056); `regamedll/dlls/player.cpp:1-30`; all `REG_USER_MSG` uses in `regamedll/dlls/*.cpp`;
    `regamedll/extra/cssdk/LICENSE` (first lines).
  - `website/public/game-data/`: only file names, sizes, the BSP header and lump CRC of `cstrike/maps/de_dust2.bsp`, and the
    structure of `cstrike/delta.lst` (section names, `DEFINE_DELTA` count, diff line count). No content copied.
- `~/code/csjs-wasm-server`, branch `wasm-server`, commit `98db383`: `docs/feasibility/{FEASIBILITY,components,syscalls,plan,sources}.md`.
  Inherited claims are tagged [inherited] in this repo's docs.

## Read for question 7 (on-demand assets), 2026-11-28
- `~/code/csjs/scripts/prepare-assets.py` (whole); `game/client/src/assets.ts` (whole), `persistence.ts` (whole), `download.ts`,
  `client.ts:990-1000`, `:1385-1440`; `client/src/runtime/xash.d.ts:28`; `client/test/lifecycle.test.mjs:150-175`.
- Engine: `engine/client/parse/cl_parse.c:20-77`, `:420-530`, `:2000-2010`; `engine/client/cl_custom.c:40-95`;
  `engine/client/cl_tent.c:48-58`, `:119-145`; `engine/client/cl_main.c:45-47`; `engine/client/cl_scrn.c:383-398`;
  `engine/client/dll_int/ref_common.c:33`, `:100-130`; `engine/server/sv_init.c:340-430`; `engine/server/sv_custom.c:540-560`;
  `engine/server/sv_main.c:50-60`; `engine/server/sv_client.c:2049`, `:3078`; `engine/common/mod_bmodel.c:2380-2392`, `:3150-3165`;
  `engine/common/http/net_http_xash.c:1171`; `common/wadfile.h:79-118`; `common/bspfile.h:94-109`.
- ReGameDLL `regamedll/dlls/world.cpp:458`; cs16-client `cl_dll/hud_spectator.cpp:1052`.
- `website/public/valve.zip` (size only) and `website/public/game-data/` (file names, sizes, BSP and WAD directories of
  `de_dust2`, `cs_office` and the WADs they list; no content copied).
- Cloudflare R2 docs (`https://developers.cloudflare.com/<path>/index.md`): `r2/pricing` (dateModified 2026-10-30),
  `r2/platform/limits` (2026-10-30), `r2/buckets/cors` (2026-09-23), `r2/buckets/public-buckets` (2026-11-12),
  `r2/reference/consistency` (2026-11-10, fetched, not cited).
- Run: `experiments/map-deps` in `rust:1-bookworm` (`--rm`, `--network none`, as the host user); `trace-server.sh` in the
  unmodified `csjs-public-server` image (`--rm`, `strace` installed inside the container) for `de_dust2` and `cs_office`.

## Read for A0.3/A0.4 (CDN compression of game files), 2026-11-28
Read on 2026-11-28 with WebFetch (HTML pages, not the `index.md` versions). The `dateModified` values come from the pages.
| URL | dateModified | Used for |
|---|---|---|
| `https://developers.cloudflare.com/speed/optimization/content/compression/` | 2026-11-25 | default compressed content types, algorithms per plan, 48/50 B minimum, `no-transform` |
| `https://developers.cloudflare.com/speed/optimization/content/brotli/content-compression/` | (served the same page as above) | |
| `https://developers.cloudflare.com/rules/compression-rules/` | 2026-08-14 | rules match extension and media type; all plans; need a proxied hostname |
| `https://developers.cloudflare.com/r2/buckets/public-buckets/` | 2026-11-12 | custom domain needed for Cloudflare Cache; `r2.dev` rate-limited; no word on compression |
| `https://developers.cloudflare.com/r2/objects/upload-objects/` | not recorded | object metadata (`Content-Type`, `Cache-Control`); `Content-Encoding` not mentioned |
| `https://developers.cloudflare.com/cache/concepts/default-cache-behavior/` | not recorded | cached-by-extension list (BMP, MP3, BIN; not BSP, WAD, TGA, WAV) |

## Read for A0.5 (hosting plan), 2026-11-28
Read on 2026-11-28 with WebFetch. Page dates were not recorded.
| URL | Used for |
|---|---|
| `https://developers.cloudflare.com/r2/buckets/cors/` | CORS JSON shape (dashboard) and the different Wrangler shape; purge after CORS changes |
| `https://developers.cloudflare.com/r2/buckets/public-buckets/` | custom domain steps; same-account zone; r2.dev rate-limited; "Cache Everything" note |
| `https://developers.cloudflare.com/r2/examples/rclone/` | rclone remote (`provider = Cloudflare`, endpoint, `acl = private`), v1.59+, `no_check_bucket` |
| `https://developers.cloudflare.com/r2/platform/limits/` | 5 GiB single-part upload, 429 on r2.dev and same-key writes |

## Read for A0.5 (CORS through the cache), 2026-11-29
Read on 2026-11-29 with WebFetch.
| URL | Page date | Used for |
|---|---|---|
| `https://developers.cloudflare.com/r2/buckets/cors/` | 2026-09-23 | no CORS headers without `Origin`; cached assets keep old CORS headers until refreshed; purge after changes; rule propagation up to 30 s; nothing on `HEAD` or `Vary` |
| `https://developers.cloudflare.com/cache/concepts/cache-control/` | 2026-06-30 | cache ignores `Vary` by default, honours it only with the Cache Rules Vary setting |

## Read for `scripts/a0-hosting.sh`, 2026-11-29
Read on 2026-11-29 with WebFetch. The API reference pages show no date.
| URL | Page date | Used for |
|---|---|---|
| `https://developers.cloudflare.com/api/resources/r2/subresources/buckets/methods/create/` and `.../methods/get/` | none | create and get bucket; body `name`; permission Workers R2 Storage Write |
| `https://developers.cloudflare.com/api/resources/r2/subresources/buckets/subresources/domains/subresources/custom/methods/create/` and `.../get/` | none | body `domain`, `zoneId`, `enabled`, `minTLS`; `status.ownership` / `status.ssl` values |
| `https://developers.cloudflare.com/api/resources/r2/subresources/buckets/subresources/cors/methods/update/` and `.../get/` | none | REST shape `rules[].allowed.{origins,methods,headers}`, `exposeHeaders`, `maxAgeSeconds`; PUT replaces all |
| `https://developers.cloudflare.com/r2/api/tokens/` | 2026-10-01 | S3 token dashboard steps, Object Read & Write, bucket scoping, secret shown once |
| `https://developers.cloudflare.com/cache/how-to/cache-rules/create-api/` | 2026-09-14 | phase `http_request_cache_settings`; PUT on the entrypoint deletes existing rules; permission Cache Rules Edit |
| `https://developers.cloudflare.com/cache/how-to/cache-rules/settings/` | 2026-10-15 | `cache: true`, `edge_ttl.mode` / `browser_ttl.mode` = `respect_origin` |
| `https://developers.cloudflare.com/rules/transform/response-header-modification/create-api/` | 2026-08-25 | phase `http_response_headers_transform`, action `rewrite`, `headers.<name>.operation: set`; permissions Transform Rules Edit, Account Rulesets Read; `ref` |
| `https://developers.cloudflare.com/ruleset-engine/rulesets-api/add-rule/`, `.../update-rule/`, `.../view/` | 2026-04-16 | `POST .../rules`, `PATCH .../rules/{id}` with all fields, GET entrypoint 404 when missing |
| `https://developers.cloudflare.com/cache/how-to/purge-cache/purge-by-hostname/` | 2026-08-21 | dashboard purge by hostname; it gives no API details, so the script's purge body is [recalled] |
| `https://rclone.org/docs/#config-file` (environment variables section) | footer 2026-09-24 | `RCLONE_CONFIG_<REMOTE>_<OPTION>`, `_TYPE` required |
| `https://developers.cloudflare.com/cache/how-to/cache-rules/` and `.../cache-rules/settings/` | "Eligible for cache", field names, Edge and Browser TTL options |
| `https://developers.cloudflare.com/cache/concepts/default-cache-behavior/` | cache by extension only (list), no JSON by default, origin `Cache-Control` order, 512 MB limit |
| `https://rclone.org/s3/`, `https://rclone.org/docs/` | `--header-upload` (backend support varies), `--metadata-set`, `--s3-no-check-bucket` |

 (session scratchpad, outside the repo; not built, not executed)
- `https://github.com/ludufre/metamod-p.git` branch `xash3d-fix`, HEAD `31758f38266bf6ba5e39c0860f914d1bb44a6108` (2026-01-23):
  `GPL.txt`, `metamod/metamod.cpp:1-36`, cloc of `metamod/`.
- `https://github.com/ludufre/amxmodx.git` tag `v1.9.0-git5302-xash-git2`, HEAD `165f205f42f87320d2a0f8137ef92b9d82b192d3`
  (2026-01-19, equal to the Dockerfile assertion): `public/licenses/LICENSE.txt`, `amxmodx/amxmodx.cpp:1-25`, `amxmodx/amx.cpp`
  header, directory listings; cloc of `amxmodx/`, `modules/`, `plugins/`, `public/`.

## GitHub REST API (`gh api`, unauthenticated-equivalent public data)
Repo metadata (license, created, pushed, size, default branch), commit counts, root and crate listings, README and Cargo.toml for:
`FWGS/xash3d-fwgs`, `FWGS/cs16-client`, `s1lentq/ReGameDLL_CS` (redirects to `rehlds/ReGameDLL_CS`), `ludufre/metamod-p`,
`ludufre/amxmodx`, `alliedmodders/amxmodx`, `yapb/yapb`, `ValveSoftware/halflife`, `lklacar/csjs-core`, `numas13/xash3d-sdk`
(also `engine/player-move/lib.rs` first 30 lines, `engine/player-move/Cargo.toml`), `numas13/xash3d-api` (also `.gitmodules`),
`FWGS/xash3d-master` (also `crates/xash3d-protocol/Cargo.toml` and `src/lib.rs` module list), `goldsrc-rs/goldsrc-runtime`,
`goldsrc-rs/goldsrc-sdk-cstrike`, `goldhub-rs/goldhub`, `lucaswilliameufrasio/goldsrc-server`, `r4v3n6101/goldsrc-rs`,
`khanghugo/dem`, `YaLTeR/bxt-rs`, `YaLTeR/hldemo-rs`, `QodotPlugin/ogre`, `eira-fransham/goeld`, `nullsystem/msq-rs`,
`rumblefrog/a2s-rs`, `et-nik/lambda-bots`. GitHub repo searches (`gh search repos`) with the queries listed in `rust-ecosystem.md`.

## crates.io API
`https://crates.io/api/v1/crates?q=<term>` for `xash3d-protocol`, `xash3d-api`, `xash3d-api-server`, `goldsrc-rs`, `hldemo`, `dem`,
`a2s`, `msq`, `bsp`, `lzss`, `goldsrc` (name, max version, updated date, downloads).

## Cloudflare documentation (markdown versions, `https://developers.cloudflare.com/<path>/index.md`)
| Page | dateModified (from the page) |
|---|---|
| `durable-objects/platform/limits` | 2026-11-13 |
| `durable-objects/platform/pricing` | 2026-11-13 |
| `durable-objects/api/alarms` | 2026-11-18 |
| `durable-objects/best-practices/websockets` | 2026-11-18 |
| `durable-objects/reference/in-memory-state` | 2026-06-29 |
| `workers/platform/limits` | 2026-11-25 |
| `workers/platform/pricing` | 2026-11-18 |
| `workers/runtime-apis/webassembly` | 2026-04-23 |
| `workers/runtime-apis/performance` | 2026-10-27 |
| `workers/reference/security-model` | 2026-10-18 |

## Run locally (all `docker run --rm`; game data mounted read-only)
- `aldanial/cloc` on the read-only source mounts and scratchpad clones (all line counts).
- `rust:1-bookworm`: `experiments/bsp-map-crc` build and run; `experiments/rust-gamedll-stub` i686 build (`gcc-multilib` and the
  rustup target inside the container); `experiments/abi-layout` (clang 14, `libc6-dev-i386`, `wasi-libc` inside the container).
- `csjs-public-server` (existing local image, unmodified, `--network none`, `timeout`): engine with ReGameDLL (map CRC log line,
  baseline) and with the Rust stub.
- `node:22-slim` (pulled this session): `experiments/do-tick-jitter` under `wrangler dev` (wrangler 4 and ca-certificates inside
  the container). No Cloudflare account used.

## Read and run for S0.5 (spy shim and world queries), 2026-12-07
Local, read-only; fork `~/code/csjs` at `16f4dbc` plus your `0a99082` (only `server.cfg`).
- Engine (`game/engine/`): `engine/eiface.h:104-285`, `:411-493` (slot names, extracted mechanically to `crates/csrs-spy/src/names.rs`);
  `engine/server/sv_game.c:1064`, `:2520-2600` (`pfnMessageBegin`), `:2597-2700` (`pfnMessageEnd`), `:2717-2830` (`pfnWrite*`),
  `:3448`, `:3498`; `engine/common/net_buffer.c:441-500`; `engine/common/protocol.h:45`, `:59-61`, `:82`, `:125`;
  `engine/common/common.h:136`; `engine/common/host.c:225-235`, `:395-422`; `engine/client/parse/cl_parse.c:2295-2350`;
  `engine/client/console.c:1790-1825`; `engine/client/dll_int/cl_gameui.c:33-62`; `common/const.h:643-656`;
  `common/com_model.h:305-403`; `common/enginefeatures.h:20-35`; `pm_shared/pm_defs.h` (whole, 160-216 in detail).
  Layouts measured with clang against these headers by `crates/csrs-spy/layout/run.sh` (nothing compiled from them runs).
- ReGameDLL (`game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`): `dlls/client.cpp:148-177`, `:3368-3385`;
  `dlls/player.cpp:1922-1926`, `:2554`, `:3400-3418`, `:3927`, `:4590-4600`, `:6704`, `:7580-7595`; `dlls/weapons.cpp:1381-1383`;
  `dlls/API/CSPlayer.cpp:545-580`; `public/regamedll/API/CSPlayer.h:51-58`, `:160-195`; `pm_shared/pm_defs.h:94-116`;
  `pm_shared/pm_shared.cpp` (call sites of every `pmove->` callback; lines 1-20, 68-80, 173-260, 1695-1780, 2001-2370, 2600-2960, 3566-3575).
- `server/Dockerfile:24-31`, `:79`, `:92` (which source the image's `cs_server.so` comes from).
- `website/public/valve.zip`: `cstrike/gfx/shell/kb_def.lst` (default key bindings), read with `unzip -p`.
- `website/public/game-data/cstrike/maps/*.bsp`: `grep -c func_ladder` on seven maps (entity-lump text only).
- Run: `csjs-public-server` (unmodified) with `-dll` the spy, on an internal Docker network, five scripted sessions plus two load
  tests; `mcr.microsoft.com/playwright:v1.65.1-noble` (the A0 harness); `csrs-rust-i686` (local build image: `rust:1-bookworm`
  plus `gcc-multilib` and the i686 target); `rust:1-bookworm` with clang and `libc6-dev-i386` for the layout measurement.
  `journalctl -k` for the OOM kills.

## Read and run for the S0.5 coverage sessions, 2026-12-07
Local, read-only; same fork state as above.
- Engine: `engine/server/sv_game.c:1467-1490` (`FindEntityByString` returns the world when nothing matches), `:1908-1915`
  (`pfnSetOrigin`), `:2130` (`pfnTraceHull`), `:3785-3820` (`pfnRunPlayerMove` runs `SV_RunCmd`); `engine/server/sv_client.c:533-585`
  (`SV_FakeConnect`), `:1930-1977` (cheat checks), `:2580-2910` (`ent_fire`, `ent_create`), `:3060-3100` (client command table);
  `engine/server/sv_pmove.c:495-530` (base velocity, `SV_SetupPMove`), `:549` (`onground` reset), `:599`, `:632-639`;
  `engine/server/sv_phys.c:170-172`, `:488`; `engine/common/host.c:195` (`sys_ticrate`); `scripts/waifulib/compiler_optimizations.py:60-95`, `:185-215`.
- ReGameDLL: `pm_shared/pm_shared.cpp:165-290` (`PM_PlayStepSound`, `iSkipStep`), `:340`, `:1600-1660` (`PM_CategorizePosition`),
  `:1711-1815` (`PM_CheckStuck`), `:2218-2300` (`PM_LadderMove`), `:2590-2610` (`PM_PreventMegaBunnyJumping`), `:2680-2760` (`PM_Jump`),
  `:2890-2920` (`PM_CheckFalling`), `:3125-3380` (`PM_PlayerMove`); `pm_shared/pm_shared.h:56-74`; `pm_shared/pm_debug.cpp` (callers of
  `PM_Particle`); `common/mathlib.h:28-40`; `common/const.h:57-82`; `public/strtools.h:103`; `CMakeLists.txt:49-125`;
  `dlls/client.cpp:3395-3450` (`jointeam`, `joinclass`); `dlls/player.cpp` (`JoiningThink`); `dlls/util.cpp:1661-1692`
  (`UTIL_AreBotsAllowed`); `dlls/game.cpp:486`; `dlls/multiplay_gamerules.cpp:505-520`; `dlls/bot/cs_bot_init.cpp:31-100`, `:335-360`;
  `dlls/bot/cs_bot_manager.cpp:262-275`, `:1331-1365`; `game_shared/bot/bot.cpp:60-84`, `:257-300`; `game_shared/bot/bot.h:34`, `:55-80`.
- `server/Dockerfile:1-31` (build stages and flags).
- Map files (`website/public/game-data/cstrike/maps/*.bsp`): entity lump, model lump and leaf contents read by local scripts for
  ladder, water and mover counts and boxes; output only in `private/s05/maps/` (gitignored).
- Run: `csjs-public-server` (unmodified) with `-dll` the spy and `CSRS_SPY_SCENARIO`, no network, maps `de_dust2`, `de_nuke`,
  `as_oilrig`, `de_aztec` (sessions C1-C4), plus probes on `de_torn` and `de_survivor`; `csrs-rust-i686` for
  `gcc -dM -E` and `gcc -Q --help=target` (GCC 12.2.0, Debian bookworm) and the layout measurement.

## Read, built and run for S2 references (D14), 2026-12-07

- Build environment: `debian:bookworm-slim` with apt pinned to `https://snapshot.debian.org/archive/debian/20261128T000000Z/`
  (and the matching `debian-security` snapshot), read 2026-12-07; GCC 12.2.0-14+deb12u1 (also read from the `.comment` strings of the
  server image's `cs_server.so` and `xash`, which is reading section text, not disassembly).
- Fork (`~/code/csjs`, read-only): `server/Dockerfile:1-31` (build commands copied by `scripts/build-ref.sh`);
  ReGameDLL `CMakeLists.txt:73-75`, `:108-113` (flags); `regamedll/version/appversion.sh:121-124` (build date from `date`);
  `public/strtools.h:85-105` (`Q_sin`, `Q_sqrt`); `common/mathlib.h:89-100` (`M_sqrt` overloads); `pm_shared/pm_math.cpp:18-30`
  (`AngleVectors`); `pm_shared/pm_shared.cpp:385-396` (step sound threshold), `:2124`, `:2164` (duck completion), `:2695`,
  `:3515-3541` (`PM_Move`); `pm_shared/pm_shared.h:61` (`TIME_TO_DUCK`); `dlls/cbase.cpp:275`, `:291` (`GetEntityAPI`, `GetEntityAPI2`);
  `dlls/util.cpp:420-431` (`UTIL_PlayerByIndex`); `dlls/player.h:966`; `public/regamedll/API/CSPlayer.h:43-60`; `dlls/game.cpp:175-176`
  (`mp_freezetime_duck`, `mp_freezetime_jump`).
- Engine: `engine/common/pm_trace.c:849-864` (`PM_StuckTouch`); `engine/common/host.c:762` (`host_framerate` applies to single player
  only); the waf verbose build log (flags of every compile command).
- Client: `game/cs16-client/pm_shared/pm_shared.cpp:428`, `:1936`; `pm_shared/pm_shared.h:70`; `pm_shared/pm_math.cpp:1-24`;
  `cl_dll/cdll_int.cpp:200-210` (`HUD_PlayerMoveInit`, `HUD_PlayerMove`).
- Built: `scripts/build-ref.sh regamedll x87|sse2`, `engine x87|sse2`. The x87 builds are byte-identical to the image
  (sha256 `32da0f80…`, `f6620f63…`); the SSE2 builds are `c60874df…` (ReGameDLL) and `ef17efa2…` (engine). Assembly from `-S` with
  each compile command, counted by `refs/fp-census.py`.
- Run: `scripts/pm-replay.sh` (x87 and SSE2 libraries on both sets of recordings); `e2e/s05/scenario.sh` with `GAMELIB=` the SSE2
  library (`sse2-cov-*`), `REFERENCE=x87-original` (`x87-fpenv-basics`), and `REASK=` with the image engine and with `ENGINE=` the
  SSE2 engine (`reask-*`). Outputs under `target/` and `e2e/s05/out/` (gitignored).
- crates.io: `libm` 0.2.16 (fetched 2026-12-07 for `experiments/libm-parity/`; lockfile kept with the experiment). Run in
  `csjs-public-server` against its glibc 2.36-9+deb12u14 (`libc6:i386`, read with `dpkg -l` in the image).

## Read, built and run in session 9 (math functions, client parity, D15), 2026-12-07

- **Arm optimized-routines**, <https://github.com/ARM-software/optimized-routines>, cloned 2026-12-07 into the gitignored
  `target/ext/aor` at commit `414526d7a12976a70f882082ed25d8c8752fea35` (2026-12-04). `LICENSE` (MIT OR Apache-2.0 WITH
  LLVM-exception; copied to `licenses/arm-optimized-routines/LICENSE`); `config.mk.dist`; `math/Dir.mk`; `math/math_config.h`
  (`TOINT_INTRINSICS`, `HAVE_FAST_FMA`, `WANT_EXPERIMENTAL_MATH`, `USE_GLIBC_ABI`); `math/scalar/sincosf.h`, `sincosf_data.c`,
  `ha/sinf.c`, `ha/cosf.c`, `ha/sincosf.c`, `ha/powf.c`, `ha/powf_log2_data.c`, `ha/exp2f_data.c`, `pa/acosf.c`, `pa/asinf_data.c`,
  `pa/atan2f.c`, `pa/atanf_data.c`, `math_errf.c`. Built (unchanged) with gcc and emcc; `sinf`/`cosf`/`sincosf` translated to Rust in
  `experiments/math-parity/src/port.rs`.
- **glibc 2.36**, <https://ftp.gnu.org/gnu/glibc/glibc-2.36.tar.xz>, sha256 `1c959fea240906226062cb4b1e7ebce71a9f0e3c0836c09e7e3423d434fcfe75`,
  downloaded 2026-12-07 into `target/ext` (gitignored). Read: `sysdeps/i386/i686/fpu/multiarch/s_sinf.c`, `s_sinf-sse2.c`,
  `s_sincosf.c`, `e_powf.c`, `Makefile` (SSE2 variants and their flags); `sysdeps/i386/fpu/e_acosf.S`, `e_atan2f.S` (file names
  only: x87 assembly sources); `sysdeps/ieee754/flt-32/s_sinf.c`, `s_cosf.c`, `s_sincosf.c`, `s_sincosf.h`, `s_sincosf_data.c`,
  `sincosf_poly.h`, `e_powf.c`, `e_powf_log2_data.c`, `math_config.h` (diffed against Arm's with comments stripped). LGPL-2.1-or-later:
  read for comparison only, nothing copied.
- **Emscripten**: `emscripten/emsdk:4.0.23`, pulled 2026-12-07 (your approval), digest
  `sha256:86537645c51e44899812d29820ee3b64b96c321ebb2aba4416a04ceeb1bcde62`, `emcc` 4.0.23 (`7a5d93b5`), Node 22.16.0. Read inside it:
  `src/settings.js:623` (`JS_MATH = false`), `tools/system_libs.py:1060-1105`, `system/lib/libc/musl/VERSION` (1.2.5),
  `system/lib/libc/musl/src/math/sinf.c`, `powf.c` (headers: FreeBSD origin, Arm origin).
- **Rust**: 1.100.0 (`0ef1bc386`, 2026-11-09), the version of `rust:1-bookworm`; installed with rustup 2026-12-07 into the local
  image `csrs-emsdk-rust` with `wasm32-unknown-emscripten`, and `wasm32-unknown-unknown` added to the local image `csrs-rust-wasm`.
  `libm` 0.2.16 source headers (`src/math/sinf.rs`, `acosf.rs`, `powf.rs`: FreeBSD origin; `Cargo.toml`: MIT,
  repository `rust-lang/compiler-builtins`).
- **Fork** (`~/code/csjs`, read-only): `game/client/Dockerfile:1-33` (emsdk 4.0.23; client build commands, repeated by
  `experiments/client-parity/rebuild-client.sh`); `.dockerignore`; `game/engine/engine/wscript:297-320` (`-sMAIN_MODULE=1`);
  `game/cs16-client/CMakeLists.txt:37-47` (`-sSIDE_MODULE=1`), `cl_dll/CMakeLists.txt:13-70` (sources, include paths, defines);
  `pm_shared/pm_shared.h:88-139`, `pm_shared.cpp:52`, `:386-405`, `:1515-1542`, `:2030`, `:2660`, `:2832`, `:3197`, `:3237`;
  `pm_shared/pm_math.cpp:24-33`, `:214`, `:379-384`. ReGameDLL (`game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`):
  `pm_shared/pm_shared.cpp:6`, `:352-370`, `:1055-1080`, `:1698-1775`, `:2260`, `:2970`, `:3146`; `pm_shared/pm_math.cpp:12-49`,
  `:199-208`, `:357-376`; `dlls/game.cpp:196`, `:493`.
- **Deployed client files** (`game/client/dist/runtime/`): `client_emscripten_wasm32.wasm` sha256 `800222dc…`, `xash.wasm`
  `92c10274…`. Read: their import and export tables (`WebAssembly.Module.imports/exports`) and the client's section table and
  four differing data bytes. Run: `xash.wasm`'s exported `sinf`, `cosf`, `sincosf`, `acosf`, `atan2f`, `powf`, with every import
  stubbed and no engine code executed. Nothing was disassembled or decompiled.
- **Built**: the client, byte-identical to the deployed file with `SOURCE_DATE_EPOCH` 2026-11-28 (`rebuild-client.sh`);
  `client_pm.so` (GCC 12.2, SSE2) and `libclient_pm.a` (em++ 4.0.23) from the client's movement files; pm-replay for
  `wasm32-unknown-emscripten`; the math-parity binaries for i686, x86_64, wasm32 (emcc) and `wasm32-unknown-unknown`.
- **Recorded**: C1-C4 with `GAMELIB=` the SSE2 ReGameDLL and `ENGINE=` the SSE2 engine, `REFERENCE=sse2-lib+sse2-engine`
  (`e2e/s05/out/sse2full-cov-*`, gitignored).

## Read, built and run in session 10 (S2 movement port, D16), 2026-12-08

- **ReGameDLL in the fork** (`~/code/csjs/game/cs16-client/3rdparty/ReGameDLL_CS/`, read-only): `LICENSE` (MIT, copied
  unchanged to `licenses/regamedll/LICENSE`); `regamedll/pm_shared/pm_shared.cpp` read in full (1-3581) and translated into
  `crates/csrs-pmove/src/movement.rs`. Lines checked for the paths no recording reaches: `:171-322`, `:375-496`, `:645-814`,
  `:1060-1078`, `:1605-1614`, `:1639`, `:1736-1759`, `:1893-1900`, `:1929`, `:2001-2101`, `:2123-2132`, `:2379-2543`,
  `:2587-2812`, `:2817-2890`, `:3004-3072`, `:3185`, `:3219`. Entry points and globals: `:13`, `:3180-3193`, `:3538-3541`.
  `extra/cssdk/pm_shared/pm_shared.h:57`, `:65-68` and `extra/cssdk/game_shared/bot/nav.h:137` (constant types).
  `g_onladder` searched with grep across the whole `regamedll/` tree.
- **Built**: `csrs-pmove-dll` for `i686-unknown-linux-gnu` (local image `csrs-rust-i686`; session 10 build sha256 `2cd4eb3b…`)
  and pm-replay with feature `rust-pmove` for `wasm32-unknown-emscripten` (local image `csrs-emsdk-rust`, Emscripten 4.0.23).
  `csrs-math` and `csrs-pmove` tests on x86_64 (`rust:1-bookworm`, Rust 1.100.0), i686 and wasm32 (Node).
- **Run**: pm-replay on the 12 coverage recordings (`sse2full-cov-*`, `sse2-cov-*`, `cov-*`, gitignored), with the Rust
  library and with the SSE2 reference `target/refs/regamedll-sse2/cs_server.so`. `nm -D` on the Rust library (its symbol
  table only). Nothing was disassembled or decompiled.

## Read, built and run in session 11 (D17 follow-up and S1), 2026-12-08

- **Licensing review (D17)**: upstream ReGameDLL_CS cloned read-only into the scratch area at commit `6433fac`
  (https://github.com/rehlds/ReGameDLL_CS, read 2026-12-08) and compared file by file with the fork's vendored copy
  (closest upstream state `2195b47`); `git log` of the MIT transition commit `aef0be9`; Valve's HL1 SDK `LICENSE`
  (https://github.com/ValveSoftware/halflife/blob/master/LICENSE, read 2026-12-08, last changed 2019-06-06). Findings in
  `docs/licensing.md` section 4.
- **Engine** (`~/code/csjs/game/engine/engine/`, fork `f648675`, read-only):
  - `server/sv_game.c`: `SV_PEntityOfEntIndex` `:42-60`; `SV_AllocPrivateData` `:1078-1130`; `pfnIndexOfEdict`
    `:3365-3373` (raises `Host_Error` for a pointer outside the array); `pfnPvAllocEntPrivateData` `:2923-2936`;
    `SV_ParseEdict` `:4940-5040` (the "angle" key, custom entities); `SV_LoadFromFile` `:5050-5095`; the library load
    sequence `:5194-5320` (`GiveFnptrsToDll`, `GetNewDLLFunctions`, `GetEntityAPI2` then `GetEntityAPI`).
  - `server/sv_phys.c:2101-2130` (`SV_InitPhysicsAPI`, `Server_GetPhysicsInterface`), `:23` (its signature).
  - `server/sv_pmove.c:197`, `:390`, `:521`, `:549`, `:632-639`, `:975-991` (player index, `onground`, touch list).
  - `server/sv_client.c:2632-2830` and `:3075-3140` (client commands; entity tools `ent_fire`, gated by
    `sv_enttools_enable`, used as the prediction recorder's positive control).
  - `client/dll_int/cl_pmove.c:24-26`, `:195-235` (`cl_showerror` output); `client/console.c:106`, `:133-139`,
    `:1135-1170` (`notify_t`, `Con_NPrintf`); `common/xash3d_types.h:12` (`MAX_STRING`).
- **ReGameDLL in the fork** (read-only): `dlls/world.cpp:367-472` (light styles, `sv_zmax`, `skyname`, `MaxRange`);
  `dlls/client.cpp` (`ServerActivate` `:3866-3867`; `AddToFullPack`, `CreateBaseline`, `UpdateClientData`,
  `GetHullBounds`, `SetupVisibility`, `CmdEnd`); `dlls/player.cpp` (`Spawn`, `UpdateClientData`); licence headers of
  `client.cpp`, `player.cpp`, `world.cpp`.
- **Built**: `csrs-abi` layout assertions from clang record-layout dumps for i386 and wasm32 (`crates/csrs-abi/layout/run.sh`,
  `rust:1-bookworm` with clang); `csrs-game-thin` for `i686-unknown-linux-gnu` (`scripts/build-game-thin.sh`).
- **Run**: the S1 live sessions (`e2e/s1/run.sh`, outputs gitignored): the Rust library and the image's ReGameDLL, each with
  one headless browser client; spy runs of both for the message comparison (`e2e/s1/golden-check.py`, which also reads the
  private S0.5 session 4 and 5 recordings). `nm -D` on the Rust library (its symbol table only). Nothing was disassembled
  or decompiled.

## Read, built and run in sessions 12-13 (S3), 2026-12-08 and 2026-12-09

- **Engine in the fork** (read-only):
  - `engine/common/net_buffer.c:306-345` (`MSG_WriteUBitLong`), `:352-373` (`MSG_WriteSBitLong`), `:426-439`
    (`MSG_WriteBitAngle`), `:574-618` (`MSG_ReadUBitLong`), `:673-692` (`MSG_ReadSBitLong`), `:722-790` (signed
    readers), `:855-1007` (the engine's buffer self-tests);
  - `engine/common/net_buffer.h:40-100`, `:176-194` (`MSG_Clear`, `MSG_EndBitWriting`, `MSG_StartBitWriting`);
  - `engine/common/common.c:182-482` (LZSS);
  - `engine/common/net_chan.c:262-265`, `:679-692`, `:825-866`, `:1000-1012`, `:1178-1195`, `:1348-1361` (LZSS use);
  - `engine/server/sv_client.c:484-494`, `engine/client/cl_main.c:1704-1727` (netchan flags);
  - `engine/client/cl_main.c:855-866`, `engine/client/parse/cl_parse.c:1590-1600`, `cl_parse_gs.c` (the alternate
    sign mode's only users);
  - `engine/common/net_websocket.c:163-169`, `:215-240` (session 12).
- **`lzss` crate 0.9.1** (MIT, https://github.com/alexkazik/lzss), read on docs.rs 2026-12-09:
  - https://docs.rs/lzss/latest/lzss/ and `struct.Lzss.html`;
  - the source pages `src/lzss/dynamic/compress.rs`, `dynamic/decompress.rs`, `bits.rs`, `generic/mod.rs`;
  - `Cargo.toml` and `ChangeLog.md`.
  Finding: an Okumura-style format (flag 1 = literal, absolute ring offsets over a pre-filled window, tokens packed
  MSB-first, no header or terminator), not the engine's. Not used. The publish date of 0.9.1 was not confirmed
  (crates.io did not render; the newest ChangeLog entry is 0.9.0, 2023-02-01).
- **Windows host** (read-only, `powershell.exe` from WSL, 2026-12-09):
  - the System log's `Microsoft-Windows-Resource-Exhaustion-Detector` events since 2026-11-01;
  - `Win32_OperatingSystem` memory counters;
  - `Win32_PageFileUsage`, `Win32_ComputerSystem.AutomaticManagedPagefile`;
  - the WSL config file's `[wsl2]` memory settings.
- **Run**: `e2e/s3/capture.sh` `cap1` (2026-12-08, cut short by a VM restart) and `cap2` (2026-12-09), outputs in
  `private/s3/` (gitignored).
- **Session 13, task 3** (2026-12-09), read-only:
  - `engine/common/net_chan.c`:
    - `:25-36` (fragid macros, limits), `:97` (`net_sequence_window`);
    - `:231-282` (`Netchan_Setup`, `Netchan_SetCookie`), `:411-490` (`Netchan_Clear`, out-of-band);
    - `:496-834` (fragment buffers, `Netchan_FragSend`, `Netchan_AddBufferToList`, `Netchan_CreateFragments`,
      `Netchan_FindBufferById`, `Netchan_CheckForCompletion`);
    - `:1100-1206` (`Netchan_CopyNormalFragments`), `:1388-1424` (`Netchan_Validate`);
    - `:1516-1840` (`Netchan_TransmitBits`), `:1842-2050` (`Netchan_Process`);
  - `engine/common/netchan.h` (constants, `netchan_t`);
  - `engine/common/net_buffer.c:384-425` (`MSG_WriteBits`), `:838-853` (`MSG_ExciseBits`), `:463`
    (`MSG_WriteCmdExt`); `net_buffer.h:121-218`;
  - `engine/common/net_ws.h:36-48`;
  - `engine/common/net_ws.c`:
    - `:26-58` (the browser bridge, `NET_USE_FRAGMENTS`, split limits), `:96-103` (`SPLITPACKET`);
    - `:1262-1360` (`NET_GetLong`), `:1390-1450` (receive paths), `:1540-1600` (`NET_SendLong`),
      `:1616-1660` (`NET_SendPacketEx`);
  - `engine/common/common.c:60-151` (`COM_RandomLong`, `ran1`), `:545-587` (`COM_Nibble`, `COM_HexConvert`);
  - `public/crtlib.c:57-122` (`Q_atoi`);
  - `engine/server/sv_client.c:161-200` (`SV_GetFragmentSize`), `:320-520` (`SV_ConnectClient`);
  - `engine/server/sv_main.c:389`;
  - `engine/client/cl_main.c:1262-1316` (connect packet), `:1704-1731` (client channel setup), `:2640-2694`
    (reply check), `:3057`;
  - `engine/common/protocol.h:23`, `:86`, `:174-176`, `:283-284`;
  - `wscript:188-189`, `:280-290` (low-memory mode only for MAGX);
  - `game/client/src/client.ts:1097-1101` (the bridge's `send`).
- **Run** (session 13): `examples/verify_capture.rs` on `private/s3/cap2` and `cap1` (counts only).
- **Session 13 (continued), task 4** (2026-12-09), read-only:
  - `engine/common/net_encode.c`:
    - `:19-336` (the field tables), `:437-503` (finding tables, `Delta_CustomEncode`);
    - `:532-656` (`Delta_AddField`, `Delta_WriteTableField`, `Delta_ParseTableField`);
    - `:660-1000` (`Delta_ParseField`, `Delta_ParseTable`, `Delta_InitFields`, `Delta_Init` with the built-in
      movevars, `Delta_InitClient`, `Delta_Shutdown`);
    - `:995-1454` (clamp, compare, `Delta_TestBaseline`, write, copy, read);
    - `:1532-2036` (the per-struct writers and readers, `MSG_WriteDeltaEntity`, `MSG_ReadDeltaEntity`);
    - `:2100-2191` (`Delta_AddEncoder`, `Delta_FindField`, `Delta_SetFieldByIndex`, `Delta_UnsetFieldByIndex`);
  - `engine/common/net_encode.h` (table ids, flags); `engine/common/net_buffer.c:306-382`, `:456-490`,
    `:802-830`; `net_buffer.h:211-242`;
  - `public/crtlib.c:57-190` (`Q_atoi`, `Q_atof`), `:708-850` (`COM_ParseFileSafe`, `COM_IsSingleChar`);
    `crtlib.h:234`;
  - `engine/common/protocol.h:22-100` (svc and clc ids); `common/entity_state.h`, `common/q_client.h`,
    `common/event_args.h`, `common/weaponinfo.h`, `common/pmove.h`; `xash3d_mathlib.h:70-92`;
  - `engine/client/cl_main.c:848-1040` (`CL_WriteUsercmd`, `CL_WritePacket`);
  - `engine/client/parse/cl_parse.c:225-320` (baselines), `:1053-1215` (`CL_ParseClientData`);
    `engine/client/cl_frame.c:640-900` (`CL_ParsePacketEntities`, `CL_DeltaEntity`, `CL_FlushEntityPacket`);
  - `engine/server/sv_frame.c:173-345` (`SV_FindBestBaseline`, `SV_EmitPacketEntities`), `:520-720`
    (`SV_WriteClientdataToMessage`, `SV_SendClientDatagram`); `sv_client.c:1470-1530` (`svc_serverdata`),
    `:3390-3412`; `sv_pmove.c:900-945`; `sv_init.c:455-545`;
  - ReGameDLL (MIT) in `game/cs16-client/3rdparty/ReGameDLL_CS`: `regamedll/dlls/client.cpp:106-134`,
    `:4800-4840`, `:4953-5123`; `extra/cssdk/engine/customentity.h:27-30`;
  - `cstrike/delta.lst` in the game data folder: read at run time by the tests and the verifier, never copied.
- **Built and run** (task 4): `experiments/delta-oracle/build.sh` (GCC 12.2 in `csrs-ref-build`, `-m32`, x87 and
  SSE2), `tests/oracle.rs` against both builds, and `examples/verify_capture.rs` on `private/s3/cap2` and `cap1`
  with `spy/pmove-v2.bin` (counts only).
- **Session 13 (continued), task 5** (2026-12-09), read-only:
  - `engine/common/protocol.h:22-100` (svc and clc ids, sound flags), `:120-180` (limits), `:376-384` (HLTV);
  - `engine/client/parse/cl_parse.c`:
    - `:100-420` (view entity, sound, time, signon, movevars, particles, static entities, static decals, sound fade);
    - `:676-860` (customization, resource request and list, file transfer failure), `:844-1049` (`svc_serverdata`);
    - `:1056-1220` (`CL_ParseClientData`, spectator path), `:1291-1560` (light style, angles, crosshair,
      restore, user-message registration, user info, resource, pings);
    - `:1736-1930` (resources, consistency info, resource list), `:1930-2260` (voice, resource location, HLTV,
      director, screen shake and fade, cvar queries, exec), `:2295-2374` (`CL_ParseUserMessage`);
    - `:2391-2753` (finale and cutscene, the common parsers, `CL_ParseServerMessage`);
  - `engine/client/cl_events.c` (`CL_ParseReliableEvent`, `CL_ParseEvent`);
  - `engine/client/cl_tent.c:1839-2367` (`CL_ParseTempEntity`, the size word and the type);
  - `engine/client/dll_int/cl_game.c:956-990` (`CL_LinkUserMessage`); `engine/client/client.h:318-325`;
  - `engine/client/cl_main.c:960-1015` (`CL_WritePacket`, the move checksum), `:3034-3125` (`CL_ReadNetMessage`);
  - `engine/common/net_buffer.c:441-453`, `:618-650` (`MSG_ReadBits`), `:754-830` (coords, longs,
    `MSG_ReadBytes`, `MSG_ReadString`); `net_buffer.h:52-55`, `:126-129`;
  - `engine/common/net_encode.c:617-660` (`Delta_ParseTableField`), `:946-963` (`Delta_InitClient`), `:1940-2000`
    (`MSG_ReadDeltaEntity` baseline offsets);
  - `engine/common/common.h:118-136`, `netchan.h:75-78`, `custom.h:34-54`, `common/xash3d_types.h:20-21`,
    `public/xash3d_mathlib.h:82`, `public/crclib.c:20-175`, `public/crclib.h:30-42`;
  - `engine/server/sv_client.c:230-240`, `:650-656`, `:1192-1222`, `:1300-1530` (sign-on writers),
    `:3341-3470` (`SV_ParseClientMove`), `:3469-3530` (`SV_ParseResourceList`), `:3573-3665` (cvar values,
    voice), `:3674-3752` (`SV_ExecuteClientMessage`);
  - `engine/server/sv_custom.c:83-189` (`SV_ParseConsistencyResponse`), `:243-279` (`SV_SendConsistencyList`),
    `:520-570` (`SV_SendResource`, `SV_SendResources`);
  - `engine/server/sv_game.c:500-575` (decals, static entities), `:1927-2027` (`SV_BuildSoundMsg`), `:2385-2400`,
    `:2447-2700` (message rewrite, `pfnMessageBegin`, `pfnMessageEnd`), `:3440-3510` (`SV_SendUserReg`,
    `pfnRegUserMsg`), `:3755-3765`;
  - `engine/server/sv_frame.c:365-510` (`SV_EmitEvents`, `SV_EmitPings`); `sv_main.c:1110-1135`;
    `sv_init.c:85-100`, `:440-448`; `sv_pmove.c:325-340`, `:885-945` (`SV_RunCmd`, the recursive halving);
    `sv_save.c:1155-1172`.
- **Built and run** (task 5): `crates/csrs-msg/examples/verify_capture.rs` on `private/s3/cap2` and `cap1` with
  `spy/pmove-v2.bin` and the game's `delta.lst` mounted read-only (counts only).
- **Session 13 (continued), task 6** (2026-12-09/10), read-only:
  - `engine/server/sv_client.c:75-159` (challenges), `:211-232` (`SV_RejectConnection`), `:250-536`
    (`SV_ConnectClient`), `:594-712` (kick, drop), `:861-975` (bandwidth test, info), `:1300-1440` (put in server,
    view), `:1464-1625` (reconnect message, serverdata, `SV_New_f`, disconnect), `:2021-2048` (`SV_SendRes_f`),
    `:2146-2200` (`SV_Spawn_f`, `SV_Begin_f`), `:3060-3175` (command table, `SV_ExecuteClientCommand`), `:3177-3313`
    (`SV_ConnectionlessPacket`);
  - `engine/server/sv_main.c:425-465` (fragment read order), `:858-900` (`SV_ProcessUserAgent`), `:1096-1145`
    (`SV_FinalMessage`); `sv_init.c:455-540`, `:620-700`, `:740-790`, `:855-915` (test packet), `:1028`, `:1040-1060`;
    `sv_frame.c:924-965` (`SV_InactivateClients`); `sv_save.c:2060-2090`; `sv_custom.c:520-575`;
    `sv_game.c:360-380`, `:1819`, `:3687`; `server.h:74`, `:85-92`;
  - `engine/client/cl_main.c:38-61`, `:336-360`, `:418-437`, `:1147-1152`, `:1238-1502` (connect packet, test sizes,
    `CL_CheckForResend`), `:1651-1680`, `:1740-1830` (reconnect, disconnect), `:1947-1980` (`CL_Reconnect_f`),
    `:2539-2895` (test packet, `client_connect`, challenge, error, reject), `:2896-2990`
    (`CL_ConnectionlessPacket`), `:3320-3345`, `:3859-3862`;
  - `engine/client/parse/cl_parse.c:210-232`, `:520-640`, `:783-795`, `:844-880`, `:930-960`, `:1025-1050`,
    `:1736-1815`, `:1891-1925`, `:2490-2505`; `cl_frame.c:895-920`; `client.h:102-113`; `ref_api.h:222-230`;
  - `engine/common/cmd.c:21`, `:123-245` (command buffer), `:574-625` (`Cmd_TokenizeString`);
    `public/crtlib.c:708-870` (`COM_ParseFileSafe`), `crtlib.h:47-66`, `:129-130`; `common/infostring.c:18`,
    `:90-128`; `common/net_buffer.c:574-600`, `:722-747`, `:802-836`; `common/net_chan.c:445-488`, `:795-815`;
    `common/protocol.h:319-366`; `common/common.h:114-116`; `common/mod_bmodel.c:3995-4068`;
    `filesystem/io.c:520-575`; `common/bspfile.h:31-33`; `com_model.h:419`.
- **Built and run** (task 6): `crates/csrs-signon/examples/verify_capture.rs` on `private/s3/cap2` and `cap1`,
  with the game's `cstrike` folder (`delta.lst`, `maps/de_dust2.bsp`) mounted read-only (counts only); the task 5
  verifier again, now reading the client's fragment buffers.
- **Session 13 (continued), task 7** (2026-12-10), read-only:
  - `engine/common/net_chan.c:1388-1418` (`Netchan_Validate`), `:1640-1692` (sender fragment positions),
    `:1890-1912` (fragment header forms), `:2005-2050` (fragment copy and cut);
  - `engine/common/net_buffer.h:60-140` (`MSG_StartWriting`, `MSG_SeekToBit`); `net_buffer.c:306-343`
    (`MSG_WriteUBitLong`), `:563-600` (`MSG_ReadOneBit`, `MSG_ReadUBitLong`), `:618-650` (`MSG_ReadBits`),
    `:673-693` (`MSG_ReadSBitLong`), `:838-854` (`MSG_ExciseBits`);
  - `engine/common/infostring.c:405-440`, `:484-493` (`Info_SetValueForStarKey`, `Info_SetValueForKey`);
  - `engine/client/cl_main.c:1168-1208`, `:1238-1305` (protinfo buffer and keys); `client.h:577`;
  - `engine/server/sv_client.c:324`, `:379`, `:498-512` (server protinfo buffer, `client_connect`).
- **Tools and registries** (2026-12-10), read through the build container:
  - `https://static.rust-lang.org/dist/channel-rust-nightly-date.txt` (latest nightly date);
  - `https://static.rust-lang.org/dist/2026-12-08/channel-rust-nightly.toml` (pinned nightly exists);
  - crates.io index (`cargo search`): `cargo-fuzz` 0.13.2, `libfuzzer-sys` 0.4.13;
  - local image `rust:1-bookworm@sha256:75d26c23…41b94` (rustc 1.100.0).
- **Built and run** (task 7): the 9 fuzz targets (60 s exploratory runs, a first 600 s pass, a final 600 s pass,
  and 600 s reruns of `signon_oob` and `signon_state`); `fuzz/coverage.sh`; `scripts/s3-replay.sh` on `cap2` and
  `cap1` (counts only) and the delta oracle; the workspace tests; `scripts/clippy.sh`.

## Read and run in session 14 (S3 closure, S4 start), 2026-12-11

- **Checks before the S3 merge** (run): `scripts/cargo.sh test --workspace` (225 passed, 1 ignored),
  `scripts/clippy.sh` (clean), `scripts/hygiene.sh --all` (clean, 332 files), `git merge-base --is-ancestor`.
- **Engine licence headers** (read, first 25 lines of each), fork `~/code/csjs` at `f648675`, `game/engine`:
  - `engine/server/*.c`, `engine/server/server.h`;
  - `engine/common/`: `mod_bmodel.c`, `model.c`, `mod_studio.c`, `mod_sprite.c`, `mod_local.h`, `world.c`, `world.h`,
    `pm_trace.c`, `pm_surface.c`, `pm_local.h`, `net_chan.c`, `net_encode.c`, `net_buffer.c`, `common.c`, `cvar.c`,
    `cmd.c`, `host.c`, `infostring.c`, `net_ws.c`, `zone.c`, `filesystem_engine.c`, `custom.c`, `hpak.c`, `sounds.c`;
  - `public/crclib.c`, `public/xash3d_mathlib.c`, `public/xash3d_mathlib.h`;
  - `engine/client/cl_main.c`, `engine/client/parse/cl_parse.c`;
  - format headers: `common/bspfile.h`, `common/com_model.h`, `engine/physint.h`, `engine/studio.h`,
    `common/r_studioint.h`.
- **Engine code** (read): `engine/server/sv_game.c:3424-3429` (`pfnGetModelPtr`), `engine/common/mod_studio.c:239-243`
  (`Mod_StudioExtradata`), `engine/server/sv_phys.c:1271-1286` (the "quake bug" comments).
- **ReGameDLL** (read, vendored copy in `game/cs16-client/3rdparty/ReGameDLL_CS`): `regamedll/dlls/animation.cpp:527`
  (`Server_GetBlendingInterface` export), `regamedll/dlls/cbase.cpp:303` (`GetNewDLLFunctions`).
- **GitHub API** (2026-12-11): `repos/FWGS/xash3d-fwgs`: `license` null, `pushed_at` 2026-12-10.

## Read and run in session 14 (S4 tasks 2b and 2d), 2026-12-11

- **Engine code** (read), fork `~/code/csjs` at `f648675`, `game/engine`:
  - `engine/common/host.c:196-198`, `:458-468` (hibernation counts only real clients), `:660` (`Host_Autosleep`);
  - `engine/common/common.c:109-132` (`COM_SetRandomSeed` from `time(NULL)`, `COM_RandomLong`);
  - `engine/common/net_ws.c:149` (`clockwindow`, 0.5);
  - `engine/common/mod_bmodel.c:2237-2239` (submodel bounds spread by one unit);
  - `engine/server/sv_main.c:247-290` (`SV_CheckCmdTimes`), `:754-797` (`Host_ServerFrame` order);
  - `engine/server/sv_phys.c:1780` (`SV_Physics`);
  - `engine/server/sv_frame.c:85`, `:122`, `:559`, `:581` (game calls on the per-client path), `:781`, `:826`,
    `:915` (fake clients skipped);
  - `engine/server/sv_pmove.c:136-180` (`SV_ShouldUnlagForPlayer`, `SV_GetTrueOrigin`, `SV_GetTrueMinMax`),
    `:437-455` (`SV_InitClientMove`, hull bounds), `:680-695`, `:885-1001` (`SV_RunCmd`);
  - `engine/server/sv_game.c:1002` (serial number bumped on free), `:1064` (class factories through `dlsym`),
    `:2068-2072` (`pfnEmitAmbientSound`), `:3795-3830` (`pfnRunPlayerMove`), `:4862-5040` (`SV_ParseEdict`),
    `:5231-5341` (game library load order);
  - `engine/server/sv_init.c:48-91` (`SV_AddResource`), `:241-265` (`SV_GenericIndex`), `:299-367`
    (`SV_ReadResourceList`, `SV_CreateGenericResources`), `:376-433` (`SV_CreateResourceList`), `:503`, `:598`,
    `:603`, `:624`, `:1016-1042` (`SV_SpawnServer`: world and inline model slots);
  - `engine/server/sv_client.c:1375-1390` (client times reset), `:1500-1511` (`svc_serverdata` hulls), `:2178-2190`
    (`connecttime` at `begin`);
  - `engine/eiface.h:100-140` (`enginefuncs_t` order, slot 30), `engine/custom.h:28-34` (resource types).
- **Run:**
  - the call-log scenarios on the SSE2 engine with the original ReGameDLL (`calllog-*`, final set `-v3`; private);
  - `calllog_report` on each, with the census of S0.5 `session4` and S3 `cap1`;
  - two short runs of the SSE2 engine (no network, game data read-only) for the engine's map CRC of `de_dust2` and
    `as_oilrig`;
  - `csrs-msg` `verify_capture --resources` on `cap2` and on `cap1` (`--prefix`): no mismatches;
  - `map_facts` on both maps;
  - `scripts/cargo.sh test --workspace` (232 passed, 1 ignored), `scripts/clippy.sh` (clean), `scripts/hygiene.sh`.
- No web sources were used for these tasks.

## Read, built and run in session 15 (S4 task 3, D21), 2026-12-11

- **Engine code** (read), fork `~/code/csjs` at `f648675`, `game/engine`:
  - `engine/common/mod_bmodel.c`:
    - limits and lump reading: `:350-511` (lump limits), `:756-955` (`Mod_LoadLump`);
    - textures: `:702-740` (animated names, default texture), `:2927-3142` (textures and animation chains);
    - entities: `:1334-1385` (`Mod_FindModelOrigin`), `:2298-2422` (`Mod_LoadEntities`);
    - surfaces: `:1421-1466` (sample size, face contents), `:1478-1576` (vertex by number, light matrix),
      `:1590-1766` (extents, bounds, face bevels), `:2579-2590` (water names), `:3247-3285` (texinfo),
      `:3291-3437` (surfaces and light sample detection);
    - tree and hulls: `:1768-1795` (`Mod_SetParent`, `CountClipNodes16_r`), `:1876-2038` (`Mod_MakeHull0`,
      `Mod_SetupHull`), `:2110-2262` (submodels), `:3438-3682` (nodes, leafs, PHS), `:3785-3828` (clip nodes);
    - other lumps: `:2424-2488` (planes, vertexes), `:2537-2577` (mark surfaces), `:3883-3962` (lighting),
      `:3971-3975` (Blue Shift test);
    - load order: `:4145-4289` (`Mod_LoadBmodelLumps`);
  - `engine/common/model.c:365-367` (`MODEL_WORLD`); `engine/common/mod_local.h`, `engine/common/com_model.h`
    (structures, flags, `ANIM_CYCLE`); `common/xash3d_mathlib.h` (vector helpers);
  - `engine/common/pm_trace.c:29-53` (default player hulls); `engine/server/sv_pmove.c:437-456` (`GetHullBounds`);
  - `engine/server/sv_phys.c:2101-2128` (physics interface lookup); `engine/server/server.h:492-497`
    (`SV_ModelHandle`); `engine/server/sv_game.c:849` (`Mod_TestBmodelLumps` at `map`), `:4862-4890`
    (`SV_ParseEdict` tokens), `:5056-5100` (`SV_LoadFromFile`), `:5303-5306` (missing physics API);
  - `public/crtlib.c:743-875` (`COM_ParseFileSafe`) and its number routines, `public/crtlib.h:133`,
    `engine/common/common.h:135` (`MAX_TOKEN`), `common/xash3d_types.h:12`, `:47` (`MAX_STRING`, `string`).
- **ReGameDLL** (read), `game/cs16-client/3rdparty/ReGameDLL_CS/regamedll`: `dlls/util.h` (`VEC_HULL_*`,
  `VEC_DUCK_HULL_*`), `dlls/client.cpp:5375-5402` (`GetHullBounds`). `nm -D` on our own build
  `target/refs/regamedll-sse2/cs_server.so` (dynamic symbols only): no `Server_GetPhysicsInterface`.
- **goldsrc-rs 2.0.0** (MIT; already in the local cargo cache from A0.2, not fetched again): `src/bsp.rs`,
  `src/common.rs`, `src/texture.rs` (read, then used in `experiments/bsp-goldsrc-xcheck`).
- **Built and run:**
  - `experiments/model-layout` (probe in `csrs-ref-build`);
  - the `BSPDUMP` recordings `mdump-dust2`, `-nuke`, `-oilrig`, `-aztec` (SSE2 engine, original ReGameDLL; private);
  - `experiments/text-parity` with `csrs-text`'s `text_parity` example (corpus and answers in `private/`);
  - `bsp_parity` on the four maps; `map_facts` again on `calllog-dust2-v3` (`cap2`, `cap1`) and `calllog-oilrig-v3`;
  - `bsp_sweep` on the 150 maps; `experiments/bsp-goldsrc-xcheck`; `experiments/bsp-wasm` (x86_64 and
    `wasm32-unknown-unknown` under Node 22 in `csrs-emsdk-rust`); `scripts/wasm-check.sh`;
  - the `bsp_load` fuzz target (four 600 s runs, synthetic seeds), and replays of the sign-on corpora;
  - S3's `verify_capture` on `cap1` and `cap2` after the tokenizer moved;
  - mutation runs on `load.rs` (scratch copies, restored).
- No web sources were used for these tasks.

## Read and run in session 18 (S4 task 5a), 2026-12-11

- **Xash3D engine** (`~/code/csjs/game/engine/engine/`, read-only):
  - `server/sv_game.c`: `SV_SetMinMaxSize` 165-183; `SV_FreePrivateData` 947-961; `SV_InitEdict` 969-982;
    `SV_FreeEdict` 990-1018; `SV_AllocEdict` 1027-1052; `SV_AllocPrivateData` 1078-1130; `pfnRemoveEntity` 1774-1789;
    `pfnMakeStatic` 1807; `pfnDropToFloor` around 1868; `pfnSetOrigin` 1912-1919; `pfnPvAllocEntPrivateData` 2923;
    `pfnSetFatPVS` 4223, `pfnSetFatPAS` around 4257, `pfnCheckVisibility` 4297; `trace_flags` resets 204, 290;
    `ShouldCollide` call in `sv_world.c`.
  - `server/sv_phys.c`: `SV_TryThink` 206, `SV_RunThink` 235-246, `SV_PlayerRunThink` 259-274, `SV_Impact` 283-303,
    `SV_Physics_Entity` 1692-1752, `SV_Physics` 1780-1819.
  - `server/sv_world.c`: `SV_HullForStudioModel` test of `trace_flags` 296; `SV_TouchLinks` 499 and its `Touch` 562;
    `SV_FindTouchedLeafs` 581; `SV_LinkEdict` 627-636; `ShouldCollide` 1105.
  - `server/sv_main.c`: `SV_RunGameFrame` 678-709; `Host_ServerFrame` 754ff.
  - `server/sv_pmove.c`: `SV_SetupPMove` 515; `SV_RunCmd` 878-1003.
  - `server/sv_frame.c`: `SetupVisibility` 85, `AddToFullPack` 122, `UpdateClientData` 559, `GetWeaponData` 581,
    `SV_SendClientMessages` 811.
  - `common/mod_studio.c`: bone calls 400, 761, 787; blending interface 1254-1276.
  - `common/mod_bmodel.c`: `Mod_GetPVSForPoint` 1139, `Mod_FatPVS` 1203-1227, `Mod_BoxVisible` 1311,
    `Mod_CalcPHS` 3651.
- **ReGameDLL** (`~/code/csjs/game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`, read-only):
  - `dlls/cbase.cpp`: `gNewDLLFunctions` 57-64; `GetNewDLLFunctions` 303-313; `DispatchSpawn` 315ff.;
    `DispatchObjectCollsionBox` 612-620; `SetObjectCollisionBox` 783-829; `trace_flags` 1063, 1209, 1369;
    `OnFreeEntPrivateData` 1617ff.
  - `dlls/combat.cpp:45`; `dlls/weapons.h` 152, 278, 479; `dlls/weapons.cpp` 451-455, 2471-2475, 2847.
  - `dlls/client.cpp`: `MarkEntityInPVS` 4551, `IsPlayerOccluded` 4657ff., `AddToFullPack` 4717-4903;
    `dlls/animation.cpp:527`.
  - A grep of `dlls/` for `Server_GetPhysicsInterface`: no match.
- **Recordings analysed (private):** `calllog-dust2-v3` and `calllog-oilrig-v3` (`calllog.jsonl`, `census.tsv`);
  nesting, parent stacks and lifecycle counted with scratch scripts that were not kept.
- **Built and run:**
  - `experiments/game-interface-spike`: tests on x86_64 (`rust:1-bookworm`) and i686 (`csrs-rust-i686`), Clippy on
    both, the wasm32 build (`csrs-rust-wasm`);
  - the `world_query` fuzz target for 600 s on `628dfb1`.
- No web sources were used.

## Read and run in session 19 (S4 task 5b), 2026-12-11

- **Xash3D engine** (`~/code/csjs/game/engine/engine/`, read-only), the functions ported or matched in 5b:
  - `common/common.c`: `lran1` 65-97, `COM_SetRandomSeed` 109, `COM_RandomFloat` 120, `COM_RandomLong` 128.
  - `server/sv_phys.c`: `SV_CheckVelocity` 68, `SV_TryThink`/`SV_RunThink` around 206-246, `SV_PlayerRunThink` 259,
    `SV_Impact` 283, `SV_CheckWater` 434, `SV_ClipVelocity` 525, `SV_FlyMove` 567 (read; not used by this slice's move
    types), `SV_PushEntity` 766, `SV_PushMove` 872, `SV_PushRotate` 986, `SV_Physics_Pusher` 1124,
    `SV_Physics_Noclip` 1305, `SV_CheckWaterTransition` 1332, `SV_Physics_Toss` 1409, `SV_Physics_Entity` and
    `SV_Physics` 1692-1819.
  - `server/sv_world.c`: `SV_TouchLinks` 499-560 (the brush-trigger test 533-555), `SV_LinkEdict` 625ff.
  - `server/sv_pmove.c`: `SV_CopyEdictToPhysEnt` 42, `SV_AddLinksToPmove` 190, `SV_SetupPMove` 515,
    `SV_FinishPMove` 591, `SV_RunCmd` 878-1003.
  - `server/sv_game.c`: `SV_SetMinMaxSize` 165-183, `SV_ConvertTrace` 274, `SV_InitEdict`/`SV_FreeEdict`/
    `SV_AllocEdict` 969-1052, `pfnRunPlayerMove` 3795-3826, `SV_ParseEdict` 4862, `SV_LoadFromFile` 5056.
  - `server/sv_init.c`: `SV_FreeOldEntities` 554, `SV_ActivateServer` 578, `SV_DeactivateServer` 681,
    `SV_SpawnServer` 932 (the `challenge_salt` draws 953-954).
- **Recordings analysed (private, counts only):** `calllog-dust2-v3` and `calllog-oilrig-v3` (`calllog.jsonl`) by
  `game_load_shape` and `rng_oracle`; the five `wq-*-s1-bones` sessions by `world_parity`; the S2 movement corpus
  by `pm_adapter_replay`; the `de_nuke` entity lump's class counts, read once to choose the scenario.
- **Toolchain downloaded (approved, container only):** `nightly-2026-12-08` with `miri` and `rust-src` into the
  `csrs-miri` image (`experiments/miri/Dockerfile`, base `rust:1-bookworm@sha256:75d26c23…`): rustc
  1.102.0-nightly (0d885462f 2026-12-07), cargo 1.102.0-nightly (17f7fa48a 2026-12-05), miri 0.1.0
  (0d885462f4 2026-12-07). Nothing installed on the host. The stable toolchain stays 1.100.0 (0ef1bc386 2026-11-09).
- **Built and run:** workspace tests; `csrs-game-synth` tests (also with `GAME_DATA`); `experiments/synth-run` on
  x86_64, i686 and wasm32 (Node in `csrs-emsdk-rust`); `world_parity`; `experiments/world-wasm`;
  `pm_adapter_replay`; `game_load_shape`; `rng_oracle`; the spike natively and under Miri (three modes); Clippy
  (host, i686, fuzz, experiments); the `world_query` fuzz target for 120 s.
- No web sources were used.

## Read and run in session 20 (S4 task 5c), 2026-12-11

- **Xash3D engine** (`~/code/csjs/game/engine/`, read-only), visibility, ported or matched in 5c part 1:
  - `engine/common/mod_bmodel.c`: `Mod_DecompressPVS` 1054, `Mod_CompressPVS` 1083, `Mod_PointInLeaf` 1116,
    `Mod_FatPVS_RecursiveBSPNode` 1160, `Mod_FatPVS` 1203 (the null-point crash: `Mod_PointInLeaf` at 1207, before the
    `fullvis` test), `Mod_SetupSubmodels` 2110 (world `numleafs = visleafs`), `Mod_CalcPHS` 3651.
  - `engine/common/mod_local.h:27` `CHECKVISBIT`; `engine/common/bspfile.h:76` `MAX_MAP_LEAFS`;
    `public/xash3d_mathlib.h:197` `BOX_ON_PLANE_SIDE` and `BoxOnPlaneSide` in `public/xash3d_mathlib.c`.
  - `engine/server/sv_world.c`: `SV_FindTouchedLeafs` 581, `SV_LinkEdict` 627 (the leaf part and the `FOLLOW` copy).
  - `engine/server/sv_game.c`: `SV_InitEdict` 969, `pfnSetFatPVS` 4223, `pfnSetFatPAS` 4247, `Mod_HeadnodeVisible`
    4267, `pfnCheckVisibility` 4297, the edict allocation at game DLL load near 5315.
  - `engine/common/host.c`: `sys_ticrate` 195, `host_maxfps` 203, `Host_CalcFPS` 622, `Host_Autosleep` 661,
    `Host_FilterTime` 745, `Host_Frame` 775, the launch offset 1435 and the loop 1465-1470;
    `engine/common/common.h:105-111` (`MIN_FPS`, `MAX_FPS_HARD`, `MAX_FRAMETIME`, `MIN_FRAMETIME`);
    `engine/common/host_state.c:194` `COM_Frame`.
  - `engine/server/sv_main.c`: `sv_fps` 117, `SV_CheckCmdTimes` 247, `SV_PrepWorldFrame` 626, `SV_RunGameFrame` 678,
    `Host_ServerFrame` 754; `engine/server/sv_phys.c:1780` `SV_Physics`; `engine/common/net_ws.c:149`
    `net_clockwindow`; `sv_speedhack_kick` at `sv_main.c:68`.
  - `engine/server/sv_client.c`: `SV_EstablishTimeBase` 1102, the command clock reset 1383-1385, `SV_Begin_f`
    2175-2193 (this fork runs `PlayerPreThink` at `begin`), `SV_PlayerIsFrozen` 3315, `SV_ParseClientMove` 3341;
    `engine/server/sv_pmove.c`: `SV_SetupPMove` 515 (`pmove->time` from the time base), `SV_RunCmd` 878;
    `engine/common/net_chan.c:1963` (`net_drop`); `engine/client/cl_main.c:134` and `engine/common/common.h:751`
    (`CL_IsInGame` is true on a dedicated server).
- **Recordings analysed (private, counts only):** the S3 captures `private/s3/cap1` and `cap2` (`capture.cap`,
  `spy/pmove-v2.bin`) by `cmd_replay`; the frame spacing of `calllog-dust2-v3` and `calllog-oilrig-v3`.
- **Recordings made (private, gitignored, counts only):** `e2e/s05/out/vis-{dust2,nuke,oilrig,aztec,airstrip}-s1`
  (`VISRANDOM=2000,1`, 4 client slots so the PAS is built, `sv_novis 0`, SSE2 engine, original ReGameDLL), read by
  `vis_parity`.
- **Built and run:** the spy (`scripts/build-spy.sh`); `vis_parity` on five maps; `world_parity` with the coverage and
  session streams (483,034 equal); `experiments/world-wasm` on x86_64, i686 and wasm32 (150 maps);
  `experiments/synth-run` on three targets; `experiments/miri/run.sh` (spike and the kept regression case); workspace
  tests; Clippy; the `world_query` fuzz target for 300 s.
- No web sources were used.
- Part 5 (transport and connection slots), all `~/code/csjs/game/engine/engine/`, read 2026-12-11:
  `server/sv_client.c:24` (`CHALLENGE_WINDOW_SECONDS`), `:75-159` (`SV_GetChallenge`, `SV_CreateChallenge`,
  `SV_ValidateChallenge`, `SV_SendChallenge`); `server/sv_init.c:930-958` (`SV_SpawnServer`: `spawncount`, the 16
  salts); `server/sv_main.c:44-46` (`sv_timeout`, `sv_connect_timeout`), `:508-560` (`SV_CheckTimeouts`);
  `client/cl_main.c:960-1001` (`CL_WritePacket`, the move checksum over whole bytes); `common/net_buffer.h:51-52`,
  `:121-129` (`MSG_GetRealBytesWritten` is unpadded).
- RFC 1321, The MD5 Message-Digest Algorithm (test vectors in its appendix A.5), recalled; the three vectors used
  in `net.rs`'s test are the RFC's and pass.
- Part 6 (move types), all `~/code/csjs/game/engine/`, read 2026-12-11: `engine/server/sv_phys.c:44`
  (`MAX_CLIP_PLANES`), `:374-516` (`SV_RecursiveWaterLevel`, `SV_Submerged`, `SV_CheckWater`, `SV_CheckMover`),
  `:567-701` (`SV_FlyMove`), `:1197-1295` (`SV_Physics_Follow`, `SV_Physics_Compound`), `:1555-1690`
  (`SV_Physics_Step`, `SV_Physics_None`), `:1692-1750` (`SV_Physics_Entity`); `engine/server/sv_move.c:34-200`
  (`SV_CheckBottom`, `SV_WaterMove`); `engine/server/server.h:124` (`sv.frametime` is a float);
  `public/matrixlib.c:262-276`, `:379-400` (`Matrix4x4_ConcatTransforms`, `Matrix4x4_ConvertToEntity`);
  `public/xash3d_mathlib.h:46-53`, `:112-140` (`RAD2DEG` in double, `VectorCompare`, `VectorIsNull`);
  `common/enginefeatures.h:25` (`ENGINE_COMPENSATE_QUAKE_BUG`); `engine/common/sounds.c:108-116`, `:305-329`
  (`SoundList_GetRandom`, the default lists); `engine/common/pm_trace.c:217-223` (the empty-hull check).
- Call logs used by `follow_oracle`: `e2e/s05/out/calllog-dust2-v3/calllog.jsonl`,
  `e2e/s05/out/calllog-oilrig-v3/calllog.jsonl` (and the v2 runs, same counts), recorded in session 18; run 2026-12-11.
- Part 7 (chained movement), read 2026-12-11: `~/code/csjs/game/engine/engine/server/sv_pmove.c:515-590`
  (`SV_SetupPMove`, angles from `v_angle`), `:591-660` (`SV_FinishPMove`, angles back at `:646-649`), `:925-945` (`SV_RunCmd`: the
  command's view angles into `v_angle` unless `fixangle`, then `PlayerPreThink`). Streams: `e2e/s05/out/sse2full-cov-*/pmove-v2.bin`
  (the S2 strict corpus) and the S3 captures' `spy/pmove-v2.bin` (local only, under `private/`), run 2026-12-11.
- Parts 8-12 (sign-on, snapshots, hosts, browser demo), all `~/code/csjs/game/engine/engine/` unless named, read
  2026-12-11 to 2026-12-12 (line ranges as cited in the modules' headers):
  - `server/sv_client.c`: `SV_ConnectClient` `:440-536`, `SV_PutClientInServer`/`SV_Spawn_f` `:1300-1410`,
    `SV_SendServerdata` `:1478-1530`, `SV_New_f` `:1550-1600` (`ClientConnect` at `:1576`), `SV_DropClient`
    `:641-712`, `SV_UserinfoChanged` `:1754-1860`, `SV_SendRes_f` `:2021-2040`, `SV_Begin_f` `:2175-2193`;
  - `server/sv_frame.c`: `SV_EmitPacketEntities` and the out-of-date window `:244-252`, `SV_WriteClientdataToMessage`
    `:516-590`, `SV_WriteEntitiesToClient` `:605-660`, `SV_SendClientDatagram` `:675-715`, `SV_SendClientMessages`
    `:811-890`, and `SV_UpdateToReliableMessages`;
  - `server/sv_custom.c`: `SV_ParseConsistencyResponse` `:82-189`, `SV_TransferConsistencyInfo` `:191-241`,
    `SV_SendConsistencyList` `:243-280`, `SV_SendResources` `:544-566`;
  - `server/sv_init.c`: `SV_CreateResourceList` `:376-430`, `SV_UPDATE_BACKUP` `:820`, the signon buffer cleared `:982`,
    `svs.baselines` `:990`, and `SV_ActivateServer`'s order (`SV_CreateGenericResources`, `SV_CreateBaseline`);
  - `server/sv_game.c`: `SV_Multicast` `:350-460`, `pfnForceUnmodified` `:4467-4503`, the `pfnMessage*`/`pfnWrite*`
    writers, `pfnRegUserMsg`, `pfnLightStyle`, `pfnSetClientMaxspeed`, `pfnSetClientKeyValue`;
  - `server/sv_main.c`: the cvar table `:20-170`, `SV_UpdateMovevars` `:187-241`; `server/sv_phys.c`:
    `SV_RunLightStyles` `:1754-1772`; `common/cvar.c`: `Cvar_UpdateInfo` `:138-150`; `common/infostring.c:240-460`;
  - `common/net_chan.c`: `Netchan_CanPacket` `:308-318`, the rate bookkeeping `:1813-1820`; `common/netchan.h` (rate
    limits);
  - `common/net_websocket.c:117-206` (the listener: `/ws`, binary messages, `/healthz`, close drops the client);
    `~/code/csjs/game/client/src/client.ts:1048` (the browser opens the socket with no subprotocol);
  - `common/pm_trace.c:355-406` (`PM_PlayerTraceExt`'s hull choice; the box at `:396-401`) and `:567-575`
    (`PM_TestPlayerPosition`), re-read 2026-12-12 for 5c-12; `git log` shows the file unchanged since the fork's
    first commit, and `private/csjs-fork` and `~/code/csjs-wasm-server` hold identical copies (same MD5).
  - `~/code/csjs-rs/crates/csrs-game-thin/src/game.rs` (S1): the 47 movement sounds and 14 light styles the
    synthetic game now uses.
- RFC 6455 (WebSocket: framing, the `Sec-WebSocket-Accept` example), RFC 3174 (SHA-1 test vectors), RFC 4648
  (base64 test vectors), recalled; the vectors in `csrs-ws`'s tests are the RFCs' and pass.
- Captures used: S3's `private/s3/cap1`, `cap2` (sign-on comparison); the S4 browser runs in `private/s4/net/`
  (demo1 to demo8, diag1), local only. Fuzz logs: `private/s4/fuzz-net-server-*.log`.
- No web sources were used.

## Read and run in session 22 (S4 task 6a), 2026-12-12

Engine source (`~/code/csjs/game/engine/`, read-only):
- `engine/common/mod_studio.c`: `Mod_StudioBoundVertex` `:804-816`, `Mod_StudioAccumulateBoneVerts` `:823-838`,
  `Mod_StudioComputeBounds` `:840-910` (the shared `panim` at `:900`), `Mod_GetStudioBounds` `:914-937`;
  `public/xash3d_mathlib.c`: `R_StudioCalcBones` `:423-498`; `public/xash3d_mathlib.h`: `VectorCompare` `:112`,
  `ClearBounds` `:403-408`, `AddPointToBounds` `:443-453`; `engine/studio.h`: `studiohdr_t` `:145-250`,
  `mstudiobone_t` `:320-354`, `mstudioseqdesc_t` `:725-825`, `mstudioanim_t`/`mstudioanimvalue_t` `:846-860`,
  `mstudiobodyparts_t` `:863-877`, `mstudiomodel_t` `:929-969`.
- `engine/server/sv_custom.c:191-241` (`SV_TransferConsistencyInfo`, the same-bounds branch `:223-229`);
  `engine/client/parse/cl_parse.c:1643`, `:1663` (the client's own bounds answers).
- `engine/server/sv_game.c:3795-3829` (`pfnRunPlayerMove`), `:5330` (`pfnGameInit` inside `SV_LoadProgs`);
  `engine/server/sv_pmove.c:465` (`Sys_FloatTime = Sys_DoubleTime`), `:884-907` (the command clock gate, `:893`);
  `engine/server/sv_client.c:538-583` (`SV_FakeConnect`); `engine/server/sv_main.c:262-292` (`SV_CheckCmdTimes`);
  `engine/server/sv_init.c:729-741` (`SV_InitGame`), `:938`, `:955` (salts); `engine/common/net_chan.c:165-178`
  (`Netchan_Init`'s qport), `:245-254` (`Netchan_Setup`'s first sequence); `engine/common/net_ws.c:149`
  (`net_clockwindow`); `engine/common/host.c:1350-1366` (host start order); `engine/common/system.c:69-72`,
  `engine/platform/posix/sys_posix.c:108-122` (`Platform_DoubleTime`, `CLOCK_MONOTONIC`).
- ReGameDLL (`game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/dlls/client.cpp:4184-4205`): the forced files and
  their check types.

Run (outputs in `private/s6a/` and `e2e/s05/out/`, gitignored): the traced SSE2 engine (`refs/patches/engine-rngtrace.patch`)
on `rng-dust2-bots`, `rng-dust2-bots-v3cond`, `rng-oilrig-bots-v3cond` and `e2e/s4/rng-real-client.sh real1`;
`rng_trace`, `rng_oracle` (seven call logs), `pm_time_source` (every `e2e/s05/out/*/pmove-v2.bin`),
`verify_capture --resources` and `studio_bounds` on the S3 captures, `cmd_replay` on both captures,
`experiments/synth-run`, Miri (nightly in `csrs-miri`) on the studio tests.

## Read and run in session 23 (S4 task 6b), 2026-12-12 and 2026-12-13

Engine source (`~/code/csjs/game/engine/`, read-only):
- `engine/server/sv_game.c`: `SV_PEntityOfEntIndex` `:42-61` (slots 72 and 158), `SV_AllocPrivateData` `:1076-1120`,
  `SV_FindEntityByString` `:1467` (its fields table), `pfnDecalIndex` `:2438-2440`, `pfnGetInfoKeyBuffer`
  `:3857-3874`, `SV_ParseEdict` `:4897-4960` (the `classname` `KeyValue` before the class, the `custom` fallback),
  the map name `:5138-5140`.
- `engine/server/sv_init.c`: `SV_CreateResourceList` `:376-430` (the decal loop `:422`), `SV_ShutdownGame`
  `:761-764`, `deathmatch` `:811-812`, the globals at spawn `:1006-1008`; `engine/server/sv_save.c:2100`, `:2140`
  (`ResetGlobalState` callers); `engine/server/sv_main.c:25`, `:43`, `:78`, `:946` (`sv_aim`, `sv_clienttrace`,
  `skill`, `sv_alltalk`); `engine/server/sv_pmove.c:440-470` (`SV_InitClientMove`, hull bounds).
- `engine/common/cvar.c:498-556` (`Cvar_RegisterVariable`); `engine/common/common.c:595-613` (`COM_LoadFileForMe`);
  `engine/common/host.c:555-568` (decal names from index 1); `public/crtlib.c:25-45` (`Q_memfgets`);
  `public/xash3d_mathlib.h:373-401` (`AngleVectors`).

ReGameDLL (`~/code/csjs/game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`, read-only):
- `CMakeLists.txt:380-388` (compile definitions, `USE_QSTRING`); `dlls/qstring.h:34-41`, `:64`, `:76-98`.
- `dlls/h_export.cpp:10` (`GiveFnptrsToDll`); `public/FileSystem.cpp:34` (`FileSystem_Init`); `g_pFileSystem` users
  `dlls/hostage/hostage.cpp`, `dlls/bot/cs_bot_chatter.cpp`.
- `dlls/game.cpp:18`, `:43-44` (camera cvars), `:266-275` (`CVAR_GET_POINTER` at `GameInit`); `dlls/gamerules.cpp:140-142`;
  `dlls/gamerules.h:820-830`; `dlls/multiplay_gamerules.cpp:366-372` (constructor), `:2399-2470`, `:2562-2575` (`Think`);
  `dlls/tutor.cpp:53-95` (`MonitorTutorStatus`); `dlls/client.cpp:3965-3994` (`StartFrame`); `dlls/cbase.cpp:57-63`,
  `:1612-1617` (`NEW_DLL_FUNCTIONS`, `OnGameShutdown`).

Repo inputs: `e2e/s05/out/calllog-dust2-v3/calllog.jsonl` (the C reference log), `e2e/s05/scenario.sh:90` (its
server command line), `target/refs/regamedll-x87/cs_server.so` (built by `scripts/build-ref.sh`).

Run: `csrs-gamedll` tests (native, i686, Miri in four modes), `tests/map_load.rs` (M1, output in
`target/gamedll-m1/`), the workspace tests, Clippy, `scripts/wasm-check.sh` with 15 crates, `experiments/synth-run`
(and the same run on `9331637` in a scratch worktree, since removed), `cmd_replay` on both S3 captures, hygiene.
No web sources were used.

## S4 task 6c, first part (read 2026-12-13)

Xash3D (the fork's engine, `~/code/csjs/game/engine/engine`, read-only):
- `server/sv_game.c:193-209`, `:274-292` (`SV_CopyTraceToGlobal`, `SV_ConvertTrace`), `:216-265` (`SV_SetModel`),
  `:492-513` (`SV_CreateDecal`), `:1325` (`pfnModelFrames`), `:1467-1515` (`SV_FindEntityByString`), `:1599-1715`
  (`SV_CheckClientPVS`, `pfnFindClientInPVS`), `:1847-1873` (`pfnDropToFloor`), `:1927-2025` (`SV_BuildSoundMsg`),
  `:2072-2090` (`pfnEmitAmbientSound`), `:2097-2105` (`pfnTraceLine`), `:3685` (`pfnStaticDecal`), `:3815-3826`,
  `:5327` (`GetGameDescription` at load);
- `server/sv_save.c:2036-2104` (`SV_ChangeLevel`); `server/sv_init.c:148-188` (`SV_SoundIndex`), `:950-982`
  (`SV_SpawnServer`: salts, hostname, `sv` wiped, time 1.0); `server/sv_move.c:210-226` (`SV_VecToYaw`);
  `server/sv_world.c:196`, `:1295-1341` (`SV_Move`); `server/sv_pmove.c:449` (`GetHullBounds` with the defaults);
  `server/sv_phys.c:2115-2127` (engine features); `server/server.h:135-136` (`lastcheck`);
- `common/common.c:60-140` (the generator, `COM_SetRandomSeed`); `common/host.c:405-421` (features);
  `common/mod_studio.c:965-982`, `:1126-1226`; `common/mod_bmodel.c:2117`, `:2191`; `common/mod_sprite.c:15-50`,
  `:240-295`; `engine/sprite.h:70-119` (`dsprite_q1_t`, `dsprite_hl_t`); `common/cvardef.h:49-82` (cvar flags);
  `common/masterlist.c:175-190`, `common/sounds.c:100-115` (other engine draws, ruled out for these sessions).

Xash3D, for the handshake answers (6c-6): `engine/server/sv_client.c:149-159` (`SV_SendChallenge`), `:861-905`
(`SV_TestBandWidth`), `:926-974` (`SV_Info`), `:44-62` (`SV_GetPlayerCount`), `:3269`, `:3277` (the dispatch);
`engine/server/sv_init.c:855-915` (`SV_GenerateTestPacket`), `:1070`; `engine/server/sv_main.c:155`
(`sv_allow_testpacket`); `engine/server/server.h:550-556` (`SV_HavePassword`); `engine/common/infostring.c:410-484`
(`Info_SetValueForStarKey`, `Info_SetValueForKey`); `engine/common/protocol.h:175`, `:354`.

ReGameDLL (`target/license-review/regamedll-upstream`, read-only): `dlls/world.cpp:292` (`InstallGameRules` at every
`worldspawn`). For the movement path: the fork's copy
`game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/pm_shared/pm_shared.cpp:355`, `:2229-2246`, `:2356-2365`, `:2755`,
`:3510-3540` (`PM_Move`), and `dlls/util.cpp:420-431` (`UTIL_PlayerByIndex`); used in the second part.

Repo inputs: `e2e/s05/out/calllog-levels-v1/` (recorded this session with `e2e/s05/scenarios/calllog-levels.scn`
on the SSE2 reference engine and the spy), `seed.txt` beside it and beside `calllog-dust2-v3` (recovered with
`rng_oracle`), the game data under the fork's `website/public/game-data` (mounted read-only).

Run: `scripts/gamedll-m1.sh` (M1, two maps, level changes; both fills), the workspace tests, Clippy,
`scripts/wasm-check.sh`, `experiments/synth-run` (and the same run on `9264dc8` in a scratch worktree, since removed),
Miri (x86-64 and i686, Stacked and Tree Borrows), `experiments/valgrind/run.sh`, hygiene. No web sources were used.

## S4 task 6c, second part (read 2026-12-13)

Xash3D (the fork's `game/engine`, read-only), for the client path and the slots of 6c-8:
- `engine/server/sv_game.c`:
  - `:351-440` (`SV_Multicast`, the `SND_FILTER_CLIENT` skip at `:435`);
  - `:1551-1590` (`pfnFindEntityInSphere`);
  - `:2035-2064` (`SV_StartSound`);
  - `:3649-3677` (`pfnSetView`);
  - `:3800-3830` (`pfnRunPlayerMove`'s `sv.current_client`);
  - `:3897-3918` (`pfnSetClientKeyValue`);
  - `:3708` (`pfnGetPlayerWONId`), `:3772` (`pfnSetClientMaxspeed`);
  - `:3926-3978` (the physics info trio);
  - `:4427` (`pfnGetPlayerUserId`), `:4511-4540` (the two `pfnVoice_*ClientListening`), `:4551`
    (`pfnGetPlayerAuthId`);
  - `:4367-4375` (`pfnCanSkipPlayer`);
  - the table at `:4690-4820`.
- `engine/server/sv_client.c`: `:796-814` (`SV_GetClientIDString`), `:3153` (`pfnClientCommand`).
- `engine/server/sv_main.c`: `:22` (`sv_lan`), `:395-473` (`sv.current_client` while packets are read).
- `engine/server/sv_frame.c:818-895`.
- `engine/common/cmd.c:574-625` (`Cmd_TokenizeString`, `cmd_args` at `:607-608`).
- `engine/common/common.h:423-444` (`Cmd_Argc`, `Cmd_Argv`, `Cmd_Args`).
- `engine/common/infostring.c:410-484` (`Info_SetValueForStarKey`, the copy rules at `:469-479`).
- `public/xash3d_mathlib.c:174-203` (`VectorAngles`).

ReGameDLL (the fork's copy, `game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`, read-only):
`dlls/client.cpp:3395-3443` (`jointeam`, `joinclass`).

Repo inputs: `target/refs/regamedll-sse2/cs_server.so` and `regamedll-x87/cs_server.so` (`scripts/build-ref.sh`), the
game data as in the first part.

Run:
- `scripts/gamedll-m1.sh`, which now includes `client_move`, strict on SSE2 and diagnostic on x87;
- the workspace tests, Clippy, `scripts/wasm-check.sh`, hygiene;
- Miri (x86-64 and i686, Stacked and Tree Borrows);
- `experiments/valgrind/run.sh client_move`.

No web sources were used.

## S4 task 6c, third part (read 2026-12-13)

Xash3D (the fork's `game/engine`, read-only), for the network frame, the C comparison and the probe:
- `engine/server/sv_game.c`:
  - `:1298-1317` (`pfnModelIndex`);
  - `:3882-3889` (`pfnSetValueForKey`, the server info);
  - `:4206-4213` (`pfnGetCurrentPlayer`);
  - `:5322-5340` (`SV_LoadProgs`: `Delta_Init`, then `pfnRegisterEncoders`, at `:5335-5338`).
- `engine/server/sv_init.c`: `:729-752` (`SV_InitGame`, `SV_LoadProgs` at `:741`), `:932-941` (`SV_SpawnServer`,
  `Delta_Init` again at `:941`).
- `engine/server/sv_frame.c:811-896` (`SV_SendClientMessages`, `sv.current_client`).
- `engine/server/sv_client.c`: `:24` (`CHALLENGE_WINDOW_SECONDS`), `:75-147` (`SV_GetChallenge`,
  `SV_CreateChallenge`, `SV_ValidateChallenge`: the current and the previous window), `:211`
  (`SV_RejectConnection`), `:250-257` (`SV_CheckChallenge`), `:1586` (`fullserverinfo`).
- `engine/common/net_encode.c`: `:466-503` (`Delta_FindStructByEncoder`, `Delta_CustomEncode`), `:887`
  (`Delta_Init`), `:965-974` (`Delta_Shutdown` clears `userCallback`), `:1890-1927` (`MSG_WriteDeltaEntity`'s custom
  encode), `:2100-2118` (`Delta_AddEncoder`), `:2120-2135` (`Delta_FindField`), `:2184-2191`
  (`Delta_UnsetFieldByIndex`).
- `engine/common/cvar.c:138` (`Cvar_UpdateInfo`); `engine/common/common.h:133` (`MAX_SERVERINFO_STRING`).
- `engine/client/cl_main.c`: `:53` (`cl_test_bandwidth`, default 1), `:3325-3346` (`CL_RegisterResources`' buffer
  sent with `Netchan_CreateFragments` and `Netchan_FragSend`).

ReGameDLL (the fork's copy, `game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`, read-only):
`dlls/client.cpp`: `:106-130` (the three alias tables), `:3829` (the `pmove` server info key), `:4953-4961`
(`Entity_FieldInit`), `:5012-5016` (`Player_FieldInit`), `:5020-5056` (`Player_Encode`, which unsets the entity
table's indices).

Repo inputs: as in the second part. C engine for the comparison session: `target/refs/engine-sse2/xash`
(`scripts/build-ref.sh`) in the existing `csjs-public-server` image.

Run:
- `scripts/gamedll-m1.sh`, which now includes `client_net` under both fills;
- `e2e/s4/library-probe.sh` (Rust: `s6c-lib1` to `s6c-lib8`; C: `s6c-c1`), with S3's three `verify_capture`
  examples and `signon_compare --rust-capture`;
- callgrind (`csrs-valgrind` image) on `client_net`, 150 and 400 frames;
- the workspace tests, Clippy, `scripts/wasm-check.sh`, `experiments/synth-run`, hygiene;
- Miri (x86-64 and i686, Stacked and Tree Borrows); `experiments/valgrind/run.sh client_net`.

No web sources were used.

### S4 task 6c, after the part-3 review (read 2026-12-13, `~/code/csjs` at `f648675`)

- `game/engine/engine/common/net_encode.c:1104-1109`: `Delta_CompareField` compares `DT_ANGLE`/`DT_FLOAT` fields by
  their raw 32-bit patterns ("don't convert floats to integers"); integers are compared after the multiplier and the
  bit-width clamp (`:1037-1103`).
- `e2e/a0/drive.mjs:188-203` (this repository): `con:` opens the in-game menu and the console and reports whether the
  console took the text (`visible`).
- `game/engine/engine/common/net_encode.c:1281-1294` (`Delta_WriteField`: a field is sent exactly when
  `Delta_CompareField` reports a difference), `:1444-1454` (`Delta_ReadField`: an unsent field is copied; callers ignore
  the result, `MSG_ReadDeltaEntity` at `:2027-2031`), `:1532-1548` (`MSG_WriteDeltaUsercmd`).
- `game/engine/engine/client/cl_main.c:848-867` (`CL_WriteUsercmd`: null command or the previous one as `from`),
  `:979-985` (the oldest command first, each from the one before).
- `game/engine/engine/common/net_buffer.c:659-669` (`MSG_ReadBitAngle`: wrapped into (-180, 180]),
  `game/engine/engine/client/parse/cl_parse.c:1310-1313` (`CL_ParseSetAngle` stores it in `cl.viewangles`).
- `game/engine/engine/client/dll_int/cl_pmove.c:25-26` (0.5-unit and 64-unit thresholds), `:206-224` (the predicted
  origin against the local player's entity state; "prediction error" and "player teleported").
- `game/cs16-client/cl_dll/input.cpp:607-612` (`CL_AdjustAngles`: `yaw = anglemod(yaw)` when not strafing),
  `:655-661` (run only when `active`), `:748-757` (the command takes the view angles afterwards);
  `game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/pm_shared/pm_math.cpp:6-8` (`anglemod`).
- `game/engine/engine/server/sv_game.c:2509-2541` (`pfnMessageBegin` accepts any engine message up to
  `svc_lastmsg`); `game/engine/engine/common/protocol.h:59` (`svc_roomtype` is 37);
  `game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/dlls/player.cpp:5909`, `:6721`, `dlls/sound.cpp:977` (ReGameDLL
  sends it, in the client tree's copy).
- S4 6c part 5 (events, engine messages), read 2026-12-13 at csjs `f648675`:
  `game/engine/engine/server/sv_game.c:3999-4198` (`SV_PlaybackEventFull`: precache and index checks, arguments,
  invoker, fat PAS, `FEV_*` rules, the reliable path and the queue), `:1157-1180` (`SV_PlaybackReliableEvent`),
  `:1229-1248` (`SV_ClientFromEdict`), `:300-335` (`SV_CheckClientVisiblity`), `:384-391` (the same fat PAS for
  `MSG_PAS`), `:2447-2460` (`SV_CanRewriteMessage`, only with `-bugcomp`), `:2509-2541` and `:2600-2706`
  (`pfnMessageBegin`/`pfnMessageEnd`: system messages up to `svc_lastmsg`, the `svc_finale`/`svc_cutscene` null string),
  `:3982-3991` (`pfnPrecacheEvent`); `server/sv_frame.c:365-477` (`SV_EmitEvents`), `:660` (after the packet
  entities); `server/sv_init.c:199-231` (`SV_EventIndex`); `server/sv_pmove.c:395-410` (`PM_PlaybackEventFull` sets
  `FEV_NOTHOST`); `common/protocol.h:25`, `:43`, `:106-107`, `:116`; `common/world.h:117`, `:134`;
  `common/event_flags.h:20-43`; `common/event_args.h:19-22`; `common/mod_local.h:27` (`CHECKVISBIT`), `:31-32`;
  `common/host.c:220`, `:276` (`-bugcomp`, not in the C server's command line); `server/sv_client.c:1994-2014`
  (`SV_Kill_f`: the refusals and `pfnClientKill`), `:3081` (the `kill` client command).
- ReGameDLL in the client tree: `regamedll/dlls/multiplay_gamerules.cpp:685` (the round's `CleanUpMap` plays
  `m_usResetDecals`, `FEV_GLOBAL | FEV_RELIABLE`), `dlls/util.h:93-96` (`PLAYBACK_EVENT`).
- S4 6d (M3, combat), read 2026-12-13 at csjs `f648675` (`docs/s4-results.md` 6d):
  `game/engine/engine/server/sv_game.c:2219-2225` (`pfnTraceTexture`), `:5301` (`Mod_InitStudioAPI` after the entity
  API); `server/sv_world.c:1387-1437` (`SV_TraceSurface`, `SV_TraceTexture`); `common/mod_studio.c:47-50` (the
  transform and bone arrays given to the game), `:239-244` (`Mod_StudioExtradata`), `:400` (the game's bone setup
  called with the entity's fields), `:1250-1265` (`Mod_InitStudioAPI`); `common/model.c:544-570` (`Mod_Calloc`,
  `Mod_CacheCheck`), `:578-598` (`Mod_LoadCacheFile`); `server/sv_pmove.c:928`, `:944`, `:993` (`SV_RunCmd`: frametime
  from the command's msec, the client's timebase as `globals->time`); `server/sv_client.c:3425-3439` (commands run
  with their sequence numbers as random seeds).
- ReGameDLL in the same tree (`game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`), read 2026-12-13:
  `dlls/animation.cpp:527-544` (`Server_GetBlendingInterface`), `:702` (`Mem_Calloc` for sequence groups, "leak"),
  `:983` (`SV_StudioSetupBones`); `dlls/cbase.cpp:1378` and `dlls/util.cpp:1565` (`FireBullets3` asks
  `UTIL_TextureHit`, which calls `TRACE_TEXTURE`); `dlls/gamerules.h:233-257` (DeathMsg extended flags and kill
  rarity); `dlls/player.cpp:4187-4188` (a spawn sets angles, `v_angle` and `fixangle`), `:5459-5480` (weapon timers
  decay by `gpGlobals->frametime`); `dlls/client.cpp:5168` (`m_fInZoom` carries `m_iShotsFired` in `weapon_data`);
  `dlls/weapons.cpp:1755-1795` (`GetNextAttackDelay`, the creep only under `REGAMEDLL_BUILD_6153`);
  `dlls/wpn_shared/wpn_m4a1.cpp:104-127`, `:203` (cycle 0.0875 s); `regamedll/CMakeLists.txt:379-388` (the compile
  definitions: `BUILD_LATEST`, `CLIENT_WEAPONS`, no `REGAMEDLL_BUILD_6153`), checked against the hosted library's
  `target/refs/regamedll-sse2/compile_commands.json`.
- `cstrike/delta.lst` `weapon_data` (the field order `e2e/s4/weapons-compare.py` reads), and
  `cstrike/models/player/gign/gign.mdl` hitbox table (head hitbox on bone 7), from the user's own game files, read
  2026-12-13; not in the repository.
- S4 6d after the first manual playtest (`docs/s4-results.md` 6d-13 to 6d-18), read 2026-12-13 at csjs `f648675`:
  `game/engine/engine/server/sv_game.c:1212-1220` (`SV_IsValidCmd`), `:1229-1248` (`SV_ClientFromEdict`),
  `:2345-2375` (`pfnClientCommand`); `server/sv_world.c:775-804` (`SV_TruePointContents`, `SV_PointContents`, the
  table's `pfnPointContents`), `:702-767` (`SV_WaterLinks`); `server/sv_main.c:1091` and `server/sv_init.c:728-750`
  (the client's startup tries the server library); `client/vgui/vgui_draw.c:318-347` (the `vgui_support` loader);
  `client/parse/cl_parse.c:2489-2503` (`svc_stufftext` into the filtered buffer); `common/cmd.c:828-856`
  (`Cmd_ShouldAllowCommand`), `common/cvar.c:51` (`cl_filterstuffcmd`, default 1); `client/dll_int/cl_pmove.c:205-222`
  (the `cl_showerror` lines).
- ReGameDLL in the same tree, read 2026-12-13: `dlls/player.cpp:2046-2067` (`BuyZoneIcon_Clear`: `BuyClose`,
  `CLIENT_COMMAND(.., "slot10\n")`), `:2592`, `:3960`, `:7139-7210` (its callers: `Killed`, `Disappear`,
  `HandleSignals`), `:4624-4680` (`CanPlayerBuy`, silent outside a buy zone); `dlls/client.cpp:3616-3621` (`buy`
  opens `Menu_Buy`), `:2917-2934` (`client_buy_close`, `menuselect 10` close it), `:2465-2565` (buy aliases),
  `:1826-2012`, `:3384`, `:3553` (other `CLIENT_COMMAND` and `CLIENT_PRINTF` sites); `dlls/triggers.cpp:635-647`,
  `:1375`; `dlls/hostage/hostage.cpp:875`, `:1590`; `dlls/multiplay_gamerules.cpp:2071` (`GiveC4` each round),
  `:2686-2694` (`timeleft` through `pfnCvar_DirectSet`), `:4229` (`NUMBER_OF_ENTITIES`), `:4843`, `:5025-5043`
  (`IS_MAP_VALID`, `CHANGE_LEVEL`); `dlls/game.cpp:15`, `:48` (`mp_timelimit`, `mp_maxrounds` default 0);
  `dlls/ggrenade.cpp:1027-1052` (`DefuseBombStart`, five seconds with a kit).
- The client in the same tree: `game/cs16-client/cl_dll/menu.cpp:270-310` (`ShowVGUIMenu` through the menu
  library); `3rdparty/mainui_cpp/BaseMenu.cpp:45-58`, `:1006-1030` (the menu sounds and their fallback path),
  `controls/ItemsHolder.cpp:185`, `:261` (played on a focus change).
- The staged manifest `csrs-a0-stage/m/20261207T121832Z.json` (gitignored): `valve/sound/common/launch_*.wav` in
  `files` and in no set; the user's game data holds them under `valve/sound/common/`. Read 2026-12-13.
- S4 6d after the second manual playtest (`docs/s4-results.md` 6d-21 to 6d-26), read 2026-12-13 at csjs `f648675`:
  - ReGameDLL: `dlls/wpn_shared/wpn_knife.cpp:280-296`, `:492` (the swing's and the stab's hull trace after a line
    miss); `dlls/func_break.cpp` (`CBreakable::Die`: a broken entity kept, `EF_NODRAW`, `SOLID_NOT`);
    `dlls/ggrenade.cpp:225-250`, `:1510-1531` (the bomb target fired at the explosion under `REGAMEDLL_FIXES`);
    `dlls/triggers.cpp:1928`, `:1948-1977` (`func_bomb_target`), `:1388`, `:1523`, `:2113`, `:2146`;
    `dlls/maprules.cpp:443`; `dlls/util.cpp:108-135`, `:868`, `:910`, `:991`, `:1814-1840`; `dlls/util.h:175-190`;
    `dlls/animating.cpp:143-148`; `dlls/player.cpp:3395-3420` (WeaponList `weapon_shieldgun`), `:8062-8213`
    (illumination, auto-aim); `dlls/client.cpp:3547-3554` (`fov`, `#if 0`), `:4770-4791`, `:4955-5054`, `:5336-5355`;
    `dlls/multiplay_gamerules.cpp:2676-2694`, `:2745-2770`, `:4225-4247`, `:4588-4598`; `dlls/hostage/hostage.cpp:1364-1387`,
    `hostage_localnav.cpp:429`; `game_shared/bot/nav_file.cpp:598`; `dlls/tutor.cpp:64`; `dlls/enginecallback.h` (the
    macro names).
  - The pinned engine: `engine/server/sv_game.c:2130-2139` (`pfnTraceHull`), `:3559-3570`; `sv_world.c:940-941`,
    `:1335-1338`; `engine/client/console.c:2494-2502`.
  - The client: `game/cs16-client/3rdparty/mainui_cpp/menus/client/BuyMenu.cpp:25`, `:415-431`, `:592-640` (the
    images `gfx/vgui/<image>.tga`); `menus/client/JoinClass.cpp:142`, `:163`; `BaseMenu.cpp:45-58`, `:1017-1028`
    (`FileExists`, then the `sound/common/` path); `controls/AnimatedBanner.cpp:24-28`, `:49-61`; `menus/Main.cpp:319`;
    `controls/BackgroundBitmap.cpp:228-238`; `model/KbActListModel.h:56`; `cl_dll/ammo.cpp:95-110`, `:987`, `:1012`;
    `cl_dll/hud.cpp:473-536` (`m_iRes = 640`); `cl_dll/hud/radio.cpp:74-86`; `cl_dll/entity.cpp:255-273`;
    `cl_dll/death.cpp:64`; `cl_dll/environment.cpp:73-77`, `:1259`, `:1479`, `:1701`; `cl_dll/events/event_vehicle.cpp:34-39`;
    `cl_dll/train.cpp:40-55`; `cl_dll/health.cpp:37-38`; `cl_dll/flashlight.cpp:31`; `cl_dll/hud_redraw.cpp:118-128`;
    `cl_dll/hud/spectator_gui.cpp:102-104`; `cl_dll/CMakeLists.txt:18` (`ev_hldm.cpp` removed from the build).
  - The fork's loader: `private/csjs-fork` `game/client/src/manifest-assets.ts` (at `e313ee7`): the sets fetched
    before start and at sign-on, no per-file fallback.
  - The staged manifests (gitignored): `csrs-a0-stage/m/20261207T121832Z.json` (before) and
    `m/20261214T015458Z.json` (base 223 files); the user's game data `cstrike/sprites/*.txt`, de_dust2's entity and
    model lumps (bomb targets `tgt_a`/`tgt_b`, ten crates).
  - Chromium's `--enable-logging --v=0`: console messages in `<user-data-dir>/chrome_debug.log`, rewritten at the next
    launch; checked 2026-12-13 with the Chromium in `mcr.microsoft.com/playwright:v1.65.1-noble`.
- S4 task 6e (2026-12-14, session 31), read this session:
  - The radio path: ReGameDLL `dlls/player.cpp:440-470` (`CBasePlayer::Radio`, `SendAudio`), `:5205-5208`
    (`SetSuitUpdate` empty), `dlls/multiplay_gamerules.cpp:188` (round-end broadcast), `:2775-2850`
    (`OnRoundFreezeEnd`'s radio), `dlls/client.cpp:2198-2283`, `:2615-2629` (radio commands and their limits);
    `dlls/buttons.cpp:319-322` (locked sentences).
  - The client: `game/cs16-client/cl_dll/hud/radio.cpp:36-73` (`Broadcast`, `MsgFunc_SendAudio`); `cl_dll/menu.cpp:131-142`
    (no sound on a menu selection).
  - The engine's client sound: `engine/client/dll_int/cl_game.c:1897`, `:1913`, `:3093-3098`, `:3133`;
    `engine/client/sound/s_main.c:165-213`, `:286-421`, `:466-535`, `:561-610`, `:628-745`, `:972-982`, `:1463-1505`,
    `:1599-1610`, `:1956-1978`; `engine/client/sound/s_mix.c:175-310`; `engine/client/sound.h:44-45`;
    `engine/common/const.h:617-618`; the callers of `S_StopAllSounds` in `engine/client/`.
  - The fork's client: `private/csjs-fork` `game/client/src/manifest-assets.ts:127-150` (the sets and the server list,
    no per-file fallback), `browser-menu.ts` (no audio calls; the `snd_mute_losefocus` setting).
  - `crates/csrs-assets/src/deps.rs:262-266` (map values `!NAME` skipped); the user's `cstrike/sound/sentences.txt`
    (the `MRAD_` lines) and `cstrike/sound/radio/*.wav` headers (8-bit mono 22,050 Hz, no cue chunks); the 25 traced
    maps' entity lumps (no `!` values, no `locked_sentence`).
  - R2 through `cf` 1.1.0 (`r2 objects list`, `get`, `put`, `--dry-run`), bucket of session 6; the asset host's
    responses read with curl.
- S4 task 6e, parts 2 (2026-12-15, session 31), read this session:
  - Level changes in the C engine: `engine/server/sv_game.c:707-768` (`SV_QueueChangeLevel`), `:826-866`
    (`SV_ReadEntityScript`), `:893-944` (`SV_MapIsValid`), `:1354-1384` (`pfnChangeLevel`), `:3720-3727`
    (`pfnIsMapValid`); `sv_frame.c:817-833`, `:905-960` (`SV_SkipUpdates`, `SV_InactivateClients`);
    `sv_main.c:71-72`, `:120-140`, `:944-950`, `:991`, `:1046`, `:1104-1142`; `sv_save.c:2036-2104`; `sv_init.c:630-640`,
    `:952`; `sv_client.c:1300-1412` (`SV_PutClientInServer`, the CD track); `sv_phys.c:1813`;
    `common/host_state.c:109-230`; `common/host.c:1440-1453` (`server.cfg` after the command line);
    `common/net_chan.c:385-436` (`Netchan_Clear`); `common/cvar.c:697-727` (`Cvar_DirectSet`);
    `common/infostring.c:186-284`; `public/crtlib.h:202-207`; `engine/client/cl_main.c` `CL_SendDisconnectMessage`.
  - ReGameDLL: `dlls/multiplay_gamerules.cpp:455-520`, `:2395-2450`, `:2620-2700`, `:4520-4620`, `:4910-5060`;
    `dlls/util.cpp:1013-1029`; `dlls/basemonster.cpp:14-27`, `:286-291`; `dlls/effects.cpp:1439`; `dlls/sound.cpp:1412`;
    `dlls/world.cpp:342`, `:463`; `dlls/triggers.cpp:1375`; `CMakeLists.txt:380` (`REGAMEDLL_FIXES`); every
    `CVAR_GET_STRING/FLOAT/POINTER` name in `dlls/` and `game_shared/` against `dlls/game.cpp`.
  - The CSJS server image: `server/defaults/cstrike/server.cfg`, `mapcycle.txt`; `server/Dockerfile:95`; the image's
    working directory `/csjs` (`docker inspect`).
  - Hostage file system (part 3): ReGameDLL `public/FileSystem.cpp:25-60`, `public/FileSystem.h:30-207`,
    `public/interface.h:34-40`, `public/interface.cpp` (`Sys_LoadModule`), `dlls/h_export.cpp:15`,
    `dlls/hostage/hostage.cpp:285-305`, `:1364-1387`, `:1570-1595`, `dlls/hostage/hostage_localnav.cpp:429`,
    `dlls/bot/cs_bot_chatter.cpp:630`; Xash `engine/filesystem/VFileSystem009.cpp:30-60`, `:160-180`, `:500-532`.
  - Hostages and the remaining slots (part 3): ReGameDLL `dlls/hostage/hostage.cpp:31`, `:195-230`, `:268-312`,
    `:325-340`, `:360-470`, `:760-830`; `dlls/triggers.cpp:1300-1395`, `:1987-1997`, `:2100-2150`;
    `dlls/maprules.cpp:435-450`; `dlls/util.cpp:170-181`, `:855-870`; `dlls/weapons.cpp:541-600`;
    `dlls/player.cpp:4313`, `:7235-7275`; `dlls/multiplay_gamerules.cpp:4215-4235`;
    `dlls/bot/cs_bot_manager.cpp:225-245`, `:780-835`, `:1331-1345`, `:1560-1600`;
    `game_shared/bot/nav_file.cpp:590-600`, `:760-840`. Xash `engine/server/sv_phys.c` `SV_Physics_Step`
    (`:1555-1680`), `common/soundlib/snd_utils.c:20-120`, `common/soundlib/soundlib.h:84-106`. The entity lumps of
    the 25 stock `.bsp` files and `models/hostage.mdl`'s header in the local game data (read only, by local scripts;
    nothing copied).
  - Head aim and coverage (parts 4): Xash `engine/server/sv_world.c:76-98`, `:290-350`; `common/mod_studio.c:371-402`;
    `engine/server/sv_client.c:2560-2880` (`ent_fire`), `:3073-3130`; `engine/server/sv_main.c:25`, `:131-132`.
    ReGameDLL `dlls/client.cpp:270-290`, `:773-791`, `:2690-2810`, `:3336-3445`, `:4768-4791`, `:4953-5100`,
    `:5335-5355`; `dlls/player.cpp:8055-8066`, `:8135-8213`; `dlls/util.cpp:108-135`, `:176-181`, `:905-912`,
    `:985-991`; `dlls/animating.cpp:140-150`; `dlls/tutor.cpp:55-66`; `dlls/tutor_cs_tutor.cpp:437`, `:995`;
    `dlls/tutor_base_tutor.cpp:209`; `dlls/saverestore.cpp:429`; `game_shared/bot/bot.h:42-57`,
    `game_shared/bot/bot.cpp:298`; `dlls/util.cpp:1676-1692`; `dlls/bot/cs_bot_manager.cpp:258-278`;
    `dlls/bot/cs_bot_init.cpp:335-355`; every macro of `dlls/enginecallback.h` against `dlls/`, `game_shared/`,
    `pm_shared/` (a local scan script, nothing copied).

## Read and run in session 31 after D32 (2026-12-15)

- **Upstream ReGameDLL_CS**, https://github.com/rehlds/ReGameDLL_CS, cloned read-only to `target/zbot-audit/` on
  2026-12-15: master `856e0d2` (2026-12-09), release tag `5.30.0.814` (`781a68a`; release page via the GitHub API,
  published 2026-05-18, assets `regamedll-bin-5.30.0.814.zip` 2,124,158 B and its `.asc`). `git log` of
  `regamedll/extra/zBot/bot_profiles.zip` (`ba1e521`) and `regamedll/extra/HostageImprov/host_improv.zip` (`905064d`);
  the commits `2b31a76`, `50bcd6d`, `d3401d7`, `815c3f3` and `5.30.0.814..856e0d2`; `LICENSE`, `LICENSE-TRANSITION.md`,
  `README.md` (the zBot and hostage-AI install notes). The two archives read in memory: member lists, sizes,
  SHA-256, the text headers of `BotProfile.db` and `BotChatter.db`, the phrase file names, and the studio and
  sequence-group headers of `hostageA`–`D.mdl` and `hostageA`–`D01.mdl`. Pins: `refs/upstream/`.
- **The bundled copy** (`~/code/csjs/game/cs16-client/3rdparty/ReGameDLL_CS`, fork `f648675`), compared file by file
  with `2195b47`, `5.30.0.814` and `856e0d2` in `dlls/bot`, `game_shared/bot` and `dlls/hostage`:
  `regamedll/regamedll.cpp:31-38`; `dlls/util.cpp:1661-1725`; `dlls/game.cpp:470-520`; `dlls/globals.cpp:13`;
  `dlls/bot/cs_bot_init.cpp:31-140`, `:337-352`; `dlls/bot/cs_bot_manager.cpp:34-80`, `:228-300`, `:560-600`,
  `:880-905`, `:1331-1378`, `:1420-1446`; `dlls/bot/cs_bot_manager.h:262-275`; `dlls/bot/cs_bot_chatter.cpp:320-387`,
  `:419-660`, `:998-1184`; `dlls/bot/cs_bot_radio.cpp:200-320`; `dlls/bot/cs_bot_update.cpp:180-200`;
  `dlls/bot/cs_bot_learn.cpp:169`, `:470-490`; `game_shared/bot/nav_file.cpp:80-180`, `:560-610`, `:700-840`;
  `game_shared/steam_util.h:31-60`; `dlls/hostage/hostage.cpp:31-195`, `:260-370`, `:1440-1600`; `dlls/player.cpp:4313`;
  `CMakeLists.txt:181-188`; `README.md:148-158`; `regamedll/version/version.h`.
- **The fork's client and build:** `game/cs16-client/CMakeLists.txt:15-140` (`BUILD_BOTS`); `server/Dockerfile:28`;
  `game/cs16-client/cl_dll/hud/radio.cpp:36-75`, `:138`; `server/defaults/cstrike/*` (SHA-256 in `configs/README.md`).
  `private/csjs-fork` `game/client/src/manifest-assets.ts:55-63`, `:100-175` (the set names it accepts, the
  server-list path).
- **Ran:** the reference image `csjs-public-server` (`sha256:5c40287b…`, built 2026-11-28) without a network, with and
  without `configs/zbot/` (6e-14); its `/csjs/cstrike/` listing and the SHA-256 of its configuration files;
  `cf r2 objects list/get/put` against the existing bucket (6e-13); `curl` through the asset host for 719 objects and
  the manifests; `scripts/play-probe.sh` against an i686 `csrs-server`, and the recording replayed (6e-15).

## Session 32: S4 task 9 (D33), read and run 2026-12-15

- **Xash3D (the fork's engine, read-only):** `public/xash3d_mathlib.h:21` (`<tgmath.h>`); `engine/server/sv_pmove.c:53-56`,
  `:136-154`, `:238-245` (`SV_ShouldUnlagForPlayer` and its callers); `engine/server/sv_world.c:664-665` (the
  `SOLID_NOT` link), `:1105-1140` (`SV_ClipToLinks`' filters, the glass rule at `:1129-1131`);
  `engine/server/sv_game.c:1229-1248` (`SV_ClientFromEdict`), `:1467-1515` (`SV_FindEntityByString`), `:1551-1590`
  (`pfnFindEntityInSphere`), `:3812-3821` (`pfnRunPlayerMove`'s usercmd); `engine/server/sv_frame.c:929-961`
  (`SV_InactivateClients`); `engine/server/sv_init.c:681-720` (`SV_DeactivateServer`), `:950-962` (`SV_SpawnServer`'s
  configuration files); `engine/server/sv_main.c:81-82`, `:949-950` (the configuration cvars), `:1104-1145`
  (`SV_FinalMessage`), `:1180-1215` (`SV_Shutdown`); `engine/common/host.c:1405-1453` (start-up, `exec server.cfg`
  after the command line), `:1435`, `:1466` (`host.realtime`); `engine/common/host_state.c:60-100` (`COM_LoadLevel`);
  `engine/common/cmd.c:1328-1384` (`Cmd_Exec_f`); `engine/server/sv_cmds.c:197-216` (`SV_Map_f`).
- **ReGameDLL (bundled, read-only):** `dlls/player.cpp:4228-4365` (`CanSeeUseable`, `PlayerUse`'s improved-hostage
  path); `dlls/hostage/hostage.cpp:881-960` (`CHostage::Use`), `:983` (`Touched_A_Hostage`).
- **Upstream ReGameDLL_CS** (the local read-only clone in `target/zbot-audit/`, master `856e0d2`): `2b31a76` read with
  `git log`, `git show --stat`, `git format-patch` (kept in `private/s9/upstream/`); `LICENSE-TRANSITION.md`; the
  headers of `game_shared/bot/nav_area.h` and `nav_file.h` at that commit.
- **Steam libraries on this machine, listed read-only:** both libraries' `steamapps/` (app manifests 10 and 80) and the
  Counter-Strike folder's `cstrike/sound/radio`, `cstrike/sound/hostage`, `cstrike/models` and `cstrike/maps`. Nothing
  copied.
- **Ran:** `e2e/s4/zbot-ref.sh` four times (`dust2-1`, `dust2-2`, `office-hostages-1`, `office-bots-1`) on the reference
  image with the reference engine and library through the spy; `rng_oracle` on each session; `zbot_ref.rs`,
  `hostages.rs` (classic and improved), `bots.rs` and `scripts/gamedll-m1.sh` in the `csrs-rust-i686` image;
  `csrs-assets profile`, `stage --overlay --shared` and `serve --objects` locally (no upload).

## S4-R remediation (read and run 2026-12-16)

- **Read:** `docs/s4-independent-completion-review.md` (the review, accepted unchanged); Xash3D `sv_client.c`
  (`SV_UserinfoChanged`), `sv_custom.c:99-106` (consistency answers), `net_websocket.c:173-181`, `common/xash3d_types.h:21`,
  `public/xash3d_mathlib.h:21`, `public/matrixlib.c:379-400`, `sv_move.c:210-226`; ReGameDLL `dlls/maprules.cpp:433-455`,
  `dlls/weapons.cpp:543-598`, `dlls/multiplay_gamerules.cpp:4229`; `csrs-spy/src/record.rs` (`name_of`) and
  `ffi_calllog.rs` (the spy's keys).
- **Read:** the Rust `libm` crate 0.2.16 from the offline cargo registry (`src/math/atan2.rs`, `src/math/atan.rs`, both
  "origin: FreeBSD /usr/src/lib/msun/src/e_atan2.c, s_atan.c" with the SunSoft notice; `LICENSE.txt`, MIT, copied to
  `licenses/rust-libm/`). https://github.com/rust-lang/compiler-builtins (libm).
- **Ran:** `crates/csrs-math/tests/atan2f.rs` on i686, x86_64 and wasm32 (Emscripten, Node); `experiments/synth-run`
  (three targets, and a negative control with the platform `atan2f`); `scripts/gamedll-m1.sh`; the four zBot sessions
  and the level changes through `zbot_ref.rs` and `level_changes.rs`; Miri (`cmd_buffer`); `scripts/cargo.sh`,
  `scripts/clippy.sh`, `scripts/test-math.sh`.
