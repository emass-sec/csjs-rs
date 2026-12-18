# Server configurations

**The reference stays as it is.** The CSJS reference configuration is the fork's
`~/code/csjs/server/defaults/cstrike/` (fork commit `f648675`), baked into the `csjs-public-server` image as
`/csjs/cstrike/`. Neither the fork nor the image has a `game_init.cfg`, so ReGameDLL's bots and its Condition Zero
hostage AI are off. Nothing in this folder changes that. Every harness keeps running the reference unless a profile
is asked for by name. The SHA-256 of the reference files, checked 2026-12-15 in the fork and in the image (the same):

| File | SHA-256 |
|---|---|
| `server.cfg` | `eecd528e99f17d00caed8c624817914cfd06925747acadb71f85d1fc175dd04e` |
| `mapcycle.txt` | `9f4b90ca4624338e6f369045a539bc03245ea1eefd1bfec2ee0dc4d81cbf037e` |
| `gameinfo.txt` | `df2ee9aae6e2d5a9cebf8d29141a146f8f602ffe760436aa284ad0f70d62e714` |

**Test profiles** (`docs/zbot-audit.md` section 6). Each profile is a `game_init.cfg` and a `server.cfg`. Its
`server.cfg` repeats the reference lines and adds the profile's own.

| Profile | `game_init.cfg` | Needs in the server's game folder (none present yet) |
|---|---|---|
| `zbot/` | `bot_enable 1` | `BotProfile.db`, `BotChatter.db`, `sound/radio/bot/*.wav` (server: profiles, phrases, voice lengths); `maps/<map>.nav` |
| `hostage-ai/` | `hostage_ai_enable 1` | `models/hostageA.mdl` to `hostageD.mdl` (and the `01` stubs), `sound/hostage/<group>/*.wav`; `maps/<map>.nav` |

Why `game_init.cfg`: ReGameDLL runs `exec game_init.cfg` inside `GameDLLInit` (`dlls/game.cpp:505-506`), and then
decides once whether bots are allowed (`regamedll/regamedll.cpp:35`, `UTIL_AreBotsAllowed`, `dlls/util.cpp:1661-1690`:
on a dedicated server, `bot_enable`). A `bot_enable` set later (`server.cfg`, the console) has no effect until the
library loads again. `hostage_ai_enable` is read when each hostage spawns (`dlls/hostage/hostage.cpp:272`, `:355`), so
it works from either file. It is put in `game_init.cfg` so both profiles work the same way.

**How a profile is run.**
- C reference: `e2e/a0/run.sh` with `GAME_INIT_CFG=configs/<profile>/game_init.cfg SERVER_CFG=configs/<profile>/server.cfg`,
  mounted over `/csjs/cstrike/`. The extra game files come from a private overlay (`PROFILE_DATA`, section 6 of the
  audit), never from the repo.
- Rust server: `hostage-ai` through `--cvar hostage_ai_enable=1`. `--cvar` is applied after the game's init and before
  the map loads (`crates/csrs-host/src/server.rs`), which is early enough for this variable. Both profiles run through `--game-dir`
  (S4 task 9): the engine runs the game's `exec game_init.cfg` from the game folder, then `server.cfg`, as C does
  (`docs/s4-results.md` 9-4). The private profile folders (`private/s9/game-zbot`, `game-hostage-ai`,
  `game-zbot-hostages`) hold the archive files (checked against `refs/upstream/regamedll-extra-members.tsv`) and the
  pinned meshes (`refs/upstream/nav-meshes.tsv`). Browser delivery is optional, through a profile manifest
  (`csrs-assets profile`, `crates/csrs-assets/rules/profile-*.txt`).
