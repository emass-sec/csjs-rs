# ReGameDLL's zBot, navigation, bot chatter and Condition Zero hostage AI: audit and integration plan

Date: 2026-12-15 (session 31). Requested by the owner after the S4 completion report. Claims are marked
**[verified]** (read in the source, ran or measured this session), **[inherited]** (from earlier sessions' documents,
cited) or **[inferred]**/**[recalled]**. Nothing here was uploaded. The two resource archives were read in memory in
the gitignored `target/zbot-audit/`; neither they nor anything from them is in the repo. The repo has only names, sizes
and hashes (`refs/upstream/`).

## 1. Summary

- **`BUILD_BOTS=OFF` turns off YaPB only** [verified]. It is the option of the fork's `game/cs16-client/CMakeLists.txt:21`
  ("Build YaPB and download bot navigation graphs"), used at `:66`, `:83`, `:98`, `:121`; the server image passes it at
  `server/Dockerfile:28`. ReGameDLL's own CMake has no such option and compiles every bot, navigation, chatter and
  hostage-AI source unconditionally (`ReGameDLL_CS/regamedll/CMakeLists.txt:181-188` and 36 source entries under
  `dlls/bot` and `dlls/hostage`). **The reference `cs_server.so` contains zBot.** Ran against the unmodified
  reference image: with a `game_init.cfg` holding `bot_enable 1`, the bot commands exist and the game looks for its
  data files (section 6). Without that file, `bot_enable` stays 0 and `bot_add_t` is an unknown command.
- **The bundled source** (`game/cs16-client/3rdparty/ReGameDLL_CS`, `version.h` 5.30.0; the reference prints
  "ReGameDLL version: 5.30.0.0-dev") **is upstream `2195b47` (2026-07-10) in these folders, with two local changes**. It
  lacks one later upstream fix that matters: **`2b31a76`, the hardened `.nav` loader** (section 3).
- **The two resource archives are pinned** (`refs/upstream/regamedll-extra.lock`, members in
  `regamedll-extra-members.tsv`). They are unchanged upstream since 2016 and identical at release 5.30.0.814 and at
  master `856e0d2`. They are complete for the code that uses them: 487 of 487 chatter WAVs, 113 of 113 hostage WAVs
  (plus 13 the code never names), and 4 hostage models.
- **None of their 623 files is in the private game data**, by path or by content (section 4).
- **Neither archive has navigation meshes.** Bots and the improved hostages both need `maps/<map>.nav`, which no
  file on this machine provides (section 5). This is the main gap.
- **Licensing:** the code is MIT. The archives are Condition Zero game content (Turtle Rock Studios is named as the
  author in both `.db` files) with no licence of their own. Treat them as Valve game data. **You need to decide** how
  they may be sourced (section 7).
- **Plan:** ReGameDLL bot compatibility on the Rust engine becomes S4 task 9. Native Rust bots, navigation, chatter
  and the improved hostage AI go into the S5 roadmap (`BUILD-PLAN.md`). Delivery stays local until reviewed. R2 gets
  nothing until you approve.

## 2. What the code needs at run time [verified, source]

| Piece | Turned on by | Reads | Engine functions (slot) |
|---|---|---|---|
| zBot allowed | `bot_enable` before the game finishes `GameDLLInit`: `exec game_init.cfg` (`dlls/game.cpp:505-506`), then `g_bAllowedCSBot = UTIL_AreBotsAllowed()` (`regamedll/regamedll.cpp:35`; `dlls/util.cpp:1661-1690`: always on a listen server, else `bot_enable`) | — | `ServerCommand`/`ServerExecute` must run `game_init.cfg` |
| Bot commands and variables | allowed bots (`Bot_RegisterCVars`, `dlls/bot/cs_bot_init.cpp:94-140`; commands `dlls/bot/cs_bot_manager.cpp:262-300`) | — | `AddServerCommand`, `CVarRegister` |
| Profiles | bot manager start (`cs_bot_manager.cpp:55-80`) | `BotProfile.db` (`bot_profile_db`), via `LOAD_FILE_FOR_ME` | `LoadFileForMe`, `FreeFile` |
| Chatter phrases | the same | `BotChatter.db` (`cs_bot_chatter.cpp:419-660`); per WAV, `g_pFileSystem->FileExists` and the length | `FileExists` (the file-system object, `crates/csrs-fs-stdio`), 147 `GetApproxWavePlayLen` |
| Chatter playback | a bot speaking (`cs_bot_chatter.cpp:1137-1184`) | — | `CBasePlayer::Radio(file)` sends `SendAudio` with the path; `BotVoice` (`cs_bot_radio.cpp:220-245`) |
| Navigation | map start (`CCSBotManager::LoadNavigationMap`, `cs_bot_manager.cpp:1331-1378`) | `maps\<map>.nav` via `LOAD_FILE_FOR_ME` (`game_shared/steam_util.h:48-53`); the `.bsp`'s size to check the mesh is for this map (`nav_file.cpp:740-760`) | `LoadFileForMe`, 146 `GetFileSize` |
| No mesh | a bot's first spawn starts the in-game analysis (`cs_bot_init.cpp:337-352`, `cs_bot_learn.cpp`); `bot_nav_analyze` asks for it (`cs_bot_manager.cpp:570-572`); the result is written with `creat()` into the game folder (`cs_bot_learn.cpp:476-490`, `nav_file.cpp:567-580`) | — | many traces; a direct file write |
| Bots themselves | `bot_add*`, `bot_quota` | — | 103 `CreateFakeClient`, 104 `RunPlayerMove` (inside the game's `StartFrame`) |
| Improved hostages | `hostage_ai_enable` at each hostage's spawn (`dlls/hostage/hostage.cpp:272-307`, `:355-367`; `dlls/player.cpp:4313`) | `models/hostageA.mdl` to `D` (`FileExists`; missing, the game sets the variable back to 0, `:306`); a loaded `.nav` (without it the classic AI runs); `sound/hostage/...` (`SimpleChatter::AddSound`, `:1579-1595`: `FileExists`, the length, `PRECACHE_SOUND`) | `FileExists`, 147, `PrecacheSound`/`PrecacheModel` |

The improved hostages load the navigation mesh themselves when bots are not allowed (`hostage.cpp:1446-1461`, from
upstream `d3401d7`). **The browser client is ready** [verified]: it hooks `SendAudio` and `BotVoice`
(`cs16-client/cl_dll/hud/radio.cpp:36-73`, `:138`), and a `SendAudio` whose text is a path is played as a file
(`Broadcast`, `:46-53`).

## 3. The bundled source against upstream [verified, ran]

Upstream cloned to `target/zbot-audit/regamedll-upstream` (https://github.com/rehlds/ReGameDLL_CS, read 2026-12-15,
master `856e0d2`, 2026-12-09; latest release tag `5.30.0.814` = `781a68a`, 2026-05-05, published 2026-05-18). The
folders compared: `dlls/bot` (with `states/`), `game_shared/bot`, `dlls/hostage` (with `states/`). That is 65 files and about
39,600 lines (`wc -l`: 16,470 + 3,850 + 12,822 + 5,566 + 939, comments and blank lines included).

| Compared with | Files that differ |
|---|---|
| `5.30.0.814` (the release) | `cs_bot_chatter.cpp`, `hostage.cpp`, `hostage_improv.cpp`, `nav_file.cpp`. The bundled hostage files are newer: they have `d3401d7` (improved hostages froze after a map change with bots off) and `815c3f3` (`mp_hostage_fear`) |
| `2195b47` (closest, as `docs/licensing.md` found in D17) | `cs_bot_chatter.cpp`: an `#ifdef __APPLE__` `std::shuffle` (a cs16-client change; Linux keeps `std::random_shuffle`, which draws from libc `rand()`). `nav_file.cpp`: the writer stores each connection count in 4 bytes, the change upstream committed later as `50bcd6d` |
| `856e0d2` (master) | `nav_area.cpp`, `nav_area.h`, `nav_file.cpp`, `nav_file.h`: **upstream `2b31a76` (2026-11-04), "reject a nav file that ends early or overruns its arrays", is missing**. Plus the Apple shuffle |

**Why `2b31a76` matters.** The bundled loader does not check its reads. In `PlaceDirectory::Load` a stored name length
is read and that many bytes are copied into a 256-byte stack buffer (`placeName`, `nav_file.cpp:110-121` in the
bundled copy) with no bound. The area, hiding-spot and connection counts are likewise trusted. A malformed or hostile
`.nav` file is therefore memory corruption in the server process [verified: read; not exercised]. Consequences:
- **Only `.nav` files we generated ourselves, or whose hashes we pinned, are loaded.** None are downloaded at run
  time, and none come from players. *Corrected by S4-R R6 (2026-12-16; review M2): as first written this was a
  practice, not a check; the scripts printed hashes into run records and nothing refused a mismatch. Since R6 the
  adapter refuses, before the library sees it, any `.nav` whose path, size and SHA-256 are not pinned in
  `refs/upstream/nav-meshes.tsv`, unless the operator passes `--allow-unpinned-nav` (`csrs-gamedll/src/navpin.rs`).*
- The Rust port's loader implements upstream's hardened behaviour (`2b31a76`), not the bundled one, with a fuzz
  target. On well-formed files both behave the same, so this does not affect C-parity tests.
- Writing nav files: `50bcd6d` only matters where `size_t` is 8 bytes. The i686 reference writes 4-byte counts, and
  wasm32 also has a 4-byte `size_t`. The Rust writer uses 4 bytes explicitly.

Everything else in these folders is the same code as upstream's July 2026 state. No CSJS change touches bot behaviour.

## 4. The two archives, against the private game data [verified, ran]

Pinned in `refs/upstream/regamedll-extra.lock`:

| Archive | Size | SHA-256 | Last changed upstream | Members |
|---|---|---|---|---|
| `regamedll/extra/zBot/bot_profiles.zip` | 7,251,139 | `39e6e8a1…5d693e38` | `ba1e521`, 2016-02-24 | 489 files, 10,184,372 B |
| `regamedll/extra/HostageImprov/host_improv.zip` | 3,800,272 | `1795a214…8cbeee0cc` | `905064d`, 2016-05-31 | 134 files, 6,674,328 B |

The release's binary package (`regamedll-bin-5.30.0.814.zip`, 2,124,158 B) does not include either. Contents by
folder:

| Archive | Files | Bytes | What |
|---|---|---|---|
| zBot | `cstrike/BotProfile.db` | 10,588 | 157 bot personalities (text) |
| zBot | `cstrike/BotChatter.db` | 31,794 | 124 places and the chatter phrases (text) |
| zBot | `cstrike/sound/radio/bot/*.wav` × 487 | 10,141,990 | the chatter voice |
| HostageImprov | `cstrike/models/hostageA.mdl` … `hostageD.mdl` | 3,086,172 | 67 sequences each, all in the model itself |
| HostageImprov | `cstrike/models/hostageA01.mdl` … `D01.mdl` | 4 × 76 | empty `IDSQ` sequence-group stubs: group 1 is named but no sequence uses it |
| HostageImprov | `cstrike/sound/hostage/<17 groups>/*.wav` × 126 | 3,587,852 | the hostages' voices |

**Completeness against the code.**
- Every WAV that `BotChatter.db` names is in the archive: 487 of 487, none missing, none unused.
- `hostageSoundStruct` (`dlls/hostage/hostage.cpp:42-193`) names 113 WAVs, all present. 13 more in the archive are
  named nowhere in the code (`hreactions/awww1`, `awww3`, `nervous1`–`3`, `startle1`–`3`; `hseenbyct/finallyhere`;
  `hseezone/thereitis`; `hwarn/behindyou1`–`2`; `hwavect/overhere2`). They are left out of delivery.
- The four models are the names the code asks for (`hostage.cpp:280-292`).
- **The improved hostage models do not reach `Mod_LoadCacheFile`.** That is the open S4 item for the classic
  `hostage.mdl`, whose 88 sequences live in external groups (6e-6). The CZ models keep all 67 sequences in group 0.

**Against the private game data** (`private/manifest.scan.json`, 5,095 files: 4,017 `valve/`, 1,078 `cstrike/`; it
covers the whole private game-data tree):
- **Missing:** all 623 files. No path matches (case folded) and no content matches (SHA-256).
- **Duplicates:** none.
- **Differing versions:** none, because nothing overlaps. The private data has only the classic hostages
  (`models/hostage.mdl`, `hostage01`–`08.mdl`, `sound/hostage/hos1`–`5.wav`), which the archive does not replace.
- **Not searched:** a Condition Zero installation. There is none on this machine's Linux file system (no
  `BotChatter.db`, `BotProfile.db` or `host_improv*` outside the clones); the Windows drive was not searched.

## 5. Dependencies: server, browser, both

| Files | Server | Browser | How the browser gets them today |
|---|---|---|---|
| `BotProfile.db`, `BotChatter.db` | yes (parsed) | no | never: server-only |
| `maps/<map>.nav` | yes | no | never: server-only |
| `sound/radio/bot/*.wav` (487) | yes: `FileExists` and the WAV header for the length, when the phrases load | yes: played when a bot speaks | **not reachable**: they are not precached, so they are not in the server's resource list. The fork's loader has no per-file fallback, and it accepts only the set names `base` and `global` (`game/client/src/manifest-assets.ts:55-63`, `:171-175`). Without an up-front set, a bot's chatter is silent, exactly like the 36 radio files of 6e-3 |
| `models/hostageA`–`D.mdl` (+ the four stubs) | yes: `FileExists`, `PRECACHE_MODEL` (the studio data the game reads through `GetModelPtr`) | yes: drawn | **reachable as soon as they are in the manifest's file table**: precached, so in the server's list, which `onMapResources` resolves file by file (`manifest-assets.ts:135-153`) |
| `sound/hostage/<group>/*.wav` (113 used) | yes: `FileExists`, the length, `PRECACHE_SOUND` | yes | the same: precached, so in the server's list |

**The navigation meshes are the gap.** Neither archive has any, the private data has none, and CS 1.6 never shipped
them [recalled: Condition Zero ships `.nav` files for its own maps]. Options:
1. **Generate them on the C reference** with `bot_nav_analyze` (bots allowed, one bot on the map). The mesh is written
   into the game folder. In the reference image that is `/csjs/cstrike/maps`, so a writable private folder is mounted
   there. Each file is derived from your own `.bsp`, so it is private game data. It is pinned by SHA-256 and stays
   server-only. *Recommended:* it needs nothing beyond the files already here, and the mesh then comes from the
   reference itself.
2. Condition Zero's own meshes for the shared maps, if you have Condition Zero.
3. Community packs: no.

## 6. Configurations [verified, ran]

**The reference configuration stays as it is.** The fork's `server/defaults/cstrike/{server.cfg,mapcycle.txt,gameinfo.txt}`
match the image's `/csjs/cstrike/` byte for byte (SHA-256 in `configs/README.md`). Neither has a `game_init.cfg`.
Two separate test profiles are added: `configs/zbot/` and `configs/hostage-ai/`. Each has a `game_init.cfg` (the only
place `bot_enable` takes effect on a dedicated server) and a `server.cfg` that repeats the reference lines and adds
the profile's own. `e2e/a0/run.sh` mounts them on request (`GAME_INIT_CFG`, `SERVER_CFG`) and mounts a private
overlay of extra game files (`PROFILE_DATA`, each `cstrike/<entry>` read-only over `/csjs/cstrike/<entry>`; the
engine's `-rodir /data` keeps the game data visible). By default, nothing changes.

Plumbing check on the unmodified reference image, `de_dust2`, no network, **no Condition Zero data**
(commands by its console):

| | Reference (no profile) | `configs/zbot` |
|---|---|---|
| `bot_enable` | `"0"` | `"1"` |
| `bot_quota` | `Unknown command` | `"0"` |
| `bot_chatter` | (not tried) | `"normal"` |
| `hostage_ai_enable` | (not tried) | `"0"` (the profile does not set it) |
| at map start | — | `WARNING: Cannot access bot phrase database 'BotChatter.db'`, `... profile database 'BotProfile.db'`, `ERROR: Failed to load 'maps/de_dust2.nav' ... not found` |
| `bot_add_t` | `Unknown command` | `All bot profiles at this difficulty level are in use.` (no profiles) |

So the profile is read and bots are allowed. What stops them is exactly the missing data of section 4 and the mesh
of section 5. `configs/hostage-ai` was not run: without the models the game sets the variable back to 0. 6e-6 showed
this on the Rust engine (one `FileExists`, answered false).

## 7. Licensing [verified where marked; not legal advice]

- **Code:** MIT [verified: `LICENSE`, "Copyright (c) 2015–2025 ReGameDLL_CS Contributors"; `LICENSE-TRANSITION.md`:
  GPLv3 until July 2025, then MIT with the major contributors' agreement]. This repo already records that
  (`docs/licensing.md` section 4).
- **The archives:** no licence file in either archive or in `regamedll/extra/` [verified]. Both `.db` files name
  "Michael S. Booth, Turtle Rock Studios" as author [verified]. The voices, models and sounds are Condition Zero's
  [recalled: CS 1.6 shipped no bot chatter and no CZ hostages]. The MIT grant is the ReGameDLL contributors'. It can
  cover only what they own, not Valve's or Turtle Rock's content [inferred]. **Treat the archives as Valve game data**
  under the same rules as your existing files: never in this repo, private storage only, and on R2 only with your
  approval. Their names and hashes in `refs/upstream/` follow the rule for manifests (names and hashes, never content).
- **The decision is yours** (it decides where the files come from, not whether the code can use them):
  1. If you own Condition Zero, the cleanest source is your own installation. Its files can be checked against the
     pins (the same bytes or not) and taken from there.
  2. If not, whether to use ReGameDLL's redistributed copies for this private lab is your call. Technically they are
     complete (section 4).
  3. Either way: no upload to R2 until you have reviewed the set (your instruction).

## 8. Integration into the asset system [proposal; nothing done beyond the pins and configs]

1. **Private intake** (after your decision in section 7): verify the archive's SHA-256 against the lock, extract into
   `private/extra/regamedll-5.30.0.814/cstrike/` (gitignored), and verify every member against
   `regamedll-extra-members.tsv`. Keep only the files the code names: the 2 `.db` files, 487 chatter WAVs, the 4
   models with their 4 stubs, and 113 hostage WAVs (the 13 unnamed WAVs stay out). If they come from your Condition
   Zero installation instead, record its hashes beside the pins.
2. **Server-only versus browser.**
   - **Server-only:** `BotProfile.db`, `BotChatter.db`, `maps/*.nav`. These go only to the server's private overlay
     (`PROFILE_DATA` for the C reference; `--game-dir` for `csrs-server`).
   - **Both:** the WAVs and models are in the overlay and also in the browser manifest.
   - A new rule file in `crates/csrs-assets/rules/` (like `client-base.txt`) names the server-only patterns, and
     `csrs-assets` refuses to put them in a browser manifest.
3. **Optional, staged browser delivery.**
   - *Improved hostages:* no set is needed. Adding the files to the manifest's file table is enough: the server
     precaches them only when the profile is on, and the loader fetches whatever the server's list names. The
     reference manifest gains files that no reference session asks for. It downloads nothing more.
   - *Bot chatter* must arrive before a bot speaks, and nothing precaches it. The current loader rejects unknown set
     names, so a new `sets.zbot` in the reference manifest would break today's client. Two ways, to decide at task 9's
     review:
     - **(a) A profile manifest** (no client change): a second build whose `sets.base` adds the 487 WAVs (10.1 MB),
       with its own `m/latest.json` and the same content-addressed objects. Locally, `csrs-assets serve` gets a
       profile stage that shares `a/` (a small `serve` option). On R2 the client reads `m/latest.json` beside `a/`,
       so a profile needs either its own prefix with copies of the objects or a rewrite rule at the asset host. That is
       an infrastructure change, for your approval.
     - **(b) A small change to the fork's loader**: optional sets that are fetched when the page or the server names
       them. This is a client change and needs established cause (your rule).
     - *Recommendation:* (a), locally, for S4 task 9. Decide (b) in S5, when bots become a feature players use.
4. **Hygiene:** names and hashes may be committed; content never. `scripts/hygiene.sh` already rejects game files. The
   pins are text.
5. **R2:** ~~nothing uploaded.~~ *Corrected (S4-R R11, review M11):* true when written; later the Condition Zero profile was uploaded to R2 and, because access to the store is not authenticated, deleted again (608 objects and its manifest; D34). After your review: the objects (content-addressed, as today), a new manifest build, the
   rollback pointer kept, as in 6e-2 and 6e-13.

## 9. Plan

**S4 task 9 (new): ReGameDLL bot compatibility on the Rust engine.** It is part of the remaining S4 work and does not
block S4's review of the existing exit criteria. It starts after your decision in section 7 and your go-ahead.
1. Data: intake (section 8.1); meshes for `de_dust2` (and `cs_office` for the hostages) generated on the C reference
   (section 5, option 1), pinned.
2. C reference recordings with the `zbot` profile: two bots and one probe on `de_dust2`, with the spy's call log. This
   is the oracle for the slots and the call order.
3. Engine: run `game_init.cfg` at the game's `exec` (a minimal command buffer for `ServerCommand`/`ServerExecute`,
   today kept as text, 6c); slots 103 `CreateFakeClient`, 104 `RunPlayerMove` (nested inside `StartFrame`, open in
   `crates/csrs-engine/src/bot.rs`), 146 `GetFileSize`; `LoadFileForMe` for `.nav` and `.db`.
4. Tests: bots join, buy, fight and finish rounds in process (`csrs-gamedll/tests/bots.rs`). The world queries and
   random draws stay bit-for-bit against the C recordings. One browser plays with bots, with chatter heard, through
   the local profile manifest. The improved hostages on `cs_office` (rescue and kill, as 6e-6).
5. *Done when:* the same as S4's other paths: no fail-stop on the bot paths, the call log matches C's shape, and a
   manual session with bots passes the PT phase 2 report.

**S5 roadmap additions** (`BUILD-PLAN.md` S5): native Rust bot AI (`CCSBot` state machine, profiles, difficulty,
buying, combat), navigation (the mesh: hardened loader, `2b31a76`'s checks plus a fuzz target; path finding; the
analysis that generates meshes, compared file for file with the reference's), chatter (phrase database, places,
radio events; the voice set delivered as in section 8.3), and the Condition Zero hostage AI (`CHostageImprov`, its
states and local navigation). Each is ported behind S5's per-feature loop against ReGameDLL with the profiles above.
Determinism: the chatter shuffle draws from libc `rand()` (`cs_bot_chatter.cpp:375-387`). The Rust port must either
reproduce the draw order or be compared on behaviour, not byte streams.
