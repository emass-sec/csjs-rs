# S4 results: a Rust engine that hosts the unmodified ReGameDLL

Status: **in progress** (started 2026-12-11, session 14, D20; native game interface added by D21). Done: tasks 1, 2 (2a-2d)
and 3 (3a-3d, `csrs-text` and `csrs-bsp`), task 4 (`csrs-world`, the collision and world queries, studio hitboxes
included; accepted), and the 5a design (`docs/game-interface.md`, **awaiting architectural review**). Next, after
review: 5b. Plan: `BUILD-PLAN.md`, stage S4.
Claim tags: **verified** (read in code, ran, measured), **inherited**, **inferred**.

## Approach (D20)

- **References.** The unmodified browser client and the original ReGameDLL stay the compatibility references. The
  SSE2 engine is the strict numerical reference for collision; the x87 engine is for diagnosis only.
- **Oracle first.** Reference recordings for BSP facts, collision and engine callbacks come before the Rust code they
  judge.
- **Reuse S3.** The protocol crates carry all networking.
- **State.** Full-precision authoritative state (edicts as the game library writes them) is kept apart from the
  quantized network state (per-client `entity_state_t` frames, quantized only by `csrs-delta`).
- **FFI isolated.** `unsafe` only in `csrs-gamedll` and `csrs-abi`; `#![forbid(unsafe_code)]` elsewhere.
- **Census order** for the engine functions; **no S5 rules work**.

## Task 1: licensing and provenance

Done 2026-12-11; details in `docs/licensing.md`, section 5 [verified, headers read]:
- All 43 engine files whose behaviour S4 follows carry GPL-3.0-or-later headers. Two of them also name earlier
  holders: `zone.c` (id Software, DarkPlaces) and `filesystem_engine.c` (Mathieu Olivier, DarkPlaces).
- The algorithms descend from Quake (GPL-2.0-or-later since 1999 [recalled]). GPL-3.0-or-later covers both, so this
  repo's licence needs no change [inferred].
- `studio.h` and `r_studioint.h` carry Valve's 1996-2002 notice. Mirroring them for hitbox traces brings them under
  NOTICE's Half-Life SDK paragraph.
- ReGameDLL is hosted as the user's own unmodified local binary, not ported or distributed, so its `git blame` review
  stays with S5.
- **Gap fixed:** NOTICE did not name the S3 protocol crates as derived from Xash3D's network code. It now does, and it
  says the same for the S4 engine crates.

## Task 2a: what the SSE2 collision oracle already holds

`crates/csrs-spy/examples/wq_inventory.rs` reads the four `sse2full-cov-*` recordings (SSE2 ReGameDLL and SSE2 engine,
D15) and counts the world queries the engine answered. Nothing is replayed; this maps coverage. Run on 2026-12-11
[verified, measured].

`usehull` is pmove's hull selector, not the clip-hull number. `PM_HullForBsp` (`pm_trace.c:148-158`) maps usehull 0 to
clip hull 1 (standing), 1 to clip hull 3 (ducked), 2 to clip hull 0 (point) and 3 to clip hull 2 (large) [verified].

| Recording (map) | `PM_Move` calls | `PM_PlayerTrace` (usehull 0/1/2) | `PM_TestPlayerPosition` (0/1) | `PM_PointContents` (0/1) | `PM_HullPointContents` / `PM_TraceModel` | `PM_TraceTexture` |
|---|---:|---:|---:|---:|---:|---:|
| `basics` (`de_dust2`) | 12,137 | 29,148 / 1,971 / 0 | 11,436 / 383 | 19,938 / 763 | 0 / 0 | 49 |
| `ladders` (`de_nuke`) | 2,120 | 5,202 / 246 / 0 | 2,008 / 62 | 5,066 / 123 | 1,773 / 1,037 | 19 |
| `oilrig` (`as_oilrig`) | 3,168 | 9,017 / 304 / 522 | 3,016 / 101 | 11,382 / 606 | 329 / 111 | 7 |
| `shallow-water` (`de_aztec`) | 3,921 | 23,483 / 0 / 0 | 3,904 / 0 | 11,673 / 0 | 0 / 0 | 37 |

What the traces hit:

| Recording | clear (fraction 1) | world | brush entity | player | startsolid (= allsolid) | partial fraction |
|---|---:|---:|---:|---:|---:|---:|
| `basics` | 7,610 | 21,873 | 0 | 1,636 | 1,442 | 217 |
| `ladders` | 3,034 | 2,412 | 2 | 0 | 382 | 24 |
| `oilrig` | 5,862 | 2,481 | 1,500 | 0 | 656 | 266 |
| `shallow-water` | 7,489 | 15,841 | 153 | 0 | 2,667 | 555 |

- **Entities:** at most 10 physents per call. Brush entities (inline `*n` models): 0 on `de_dust2`, 25 on `de_nuke`,
  10 on `as_oilrig`, 23 on `de_aztec`. Players appear only in `basics` (two players), traced as boxes.
- **Contents seen:** `EMPTY`, `SOLID`, `WATER` (11,540 water answers on `as_oilrig` and `de_aztec`). No ladder contents
  through `PM_PointContents`; ladders are reached through `PM_HullPointContents` and `PM_TraceModel` (`de_nuke`,
  `as_oilrig`).
- **Flags:** every `PM_PlayerTrace` used `PM_NORMAL` (0): no studio, glass or world-only traces.

**What the oracle already covers:** about 67,000 player traces, 21,000 position tests and 49,000 point-contents
queries over four maps, with world, brush entities (moving ones included: the `as_oilrig` elevator), water and
player boxes, on the standing and ducked hulls, and some point-hull traces (usehull 2).

**Gaps that 2b and 2c must fill:**
- **The game library's own traces.** `pfnTraceLine` (2,004 calls in the census), `pfnTraceHull`, `pfnPointContents`
  and `pfnTraceTexture` go through the engine's `SV_Move`, not pmove. None is in these recordings. Bullets, line of
  sight and grenades depend on them.
- **The large hull and studio hitboxes.** No pmove trace used usehull 3 (clip hull 2) or a studio model. Hitbox traces
  against players are the bullet path.
- **The point hull is thin in pmove** (522 traces with usehull 2, one map), and the ducked hull is missing on
  `de_aztec`.
- **Ordinary movement only.** The queries cluster where the scenarios walked. Random queries (2c) cover the
  rest of each map.

## Task 2b: the engine-call log

**Tool** [verified, by tests and runs]:
- Format `csrs-calllog` version 1, specified in `docs/calllog-format.md`. One JSON line per call across the
  engine/game boundary, in order, with nesting, typed arguments, results, output parameters and the state the call
  changed.
- Writer: `crates/csrs-spy/src/calllog.rs` (target-independent, 4 unit tests) and `src/ffi_calllog.rs` (i686
  hooks); 159 logging trampolines and an `AlertMessage` stub generated by `build.rs`. Reader and checks:
  `crates/csrs-spy/examples/calllog_report.rs`.
- `CALLLOG=1 SERVER_ARGS="+sv_hibernate_when_empty 0" e2e/s05/scenario.sh <scn> <map> <name>`. Without `CALLLOG`,
  nothing changes: the hooks forward at once.
- **Stable references, never pointers.**
  - Entities are written as `index.serial:classname`; the serial is the engine's `serialnumber`, bumped on free.
  - `string_t` values are written as their text.
  - Files are written as name, length and SHA-256.
  - `PM_Move` lines carry their sequence number in the `pmove-v2.bin` of the same run.
- **Every engine slot has a class**, listed in the log's header:
  - typed: 82 slots;
  - counted only: 7 index conversions (`IndexOfEdict` alone is called 285,000 times in a browser session);
  - message writes: 8, counted, with their values in the `MessageEnd` line;
  - summarized: 1, `IsCareerMatch`;
  - untyped: 61 slots, logged by name only.
  All 55 game functions are typed.

**Scenarios** (fake players, the director of S0.5):
- `e2e/s05/scenarios/calllog-dust2.scn`, `de_dust2`, two players: walk, jump, duck, `drop`, walk over the dropped
  weapon.
- `e2e/s05/scenarios/calllog-oilrig.scn`, `as_oilrig`, one player: rides the elevator, then walks.

**Runs, 2026-12-11** (SSE2 engine `ef17efa2…`, original ReGameDLL `32da0f80…`, hibernation off) [verified, measured]:

| Recording | Lines | Frames | Slots called | Census and log disagree | Deepest line |
|---|---:|---:|---:|---:|---:|
| `calllog-dust2-v3` | 54,063 | 864 | 66 of 159 | 0 slots | depth 4 |
| `calllog-dust2-v3-repeat` | 54,063 | 864 | 66 | 0 | 4 |
| `calllog-oilrig-v3` | 33,966 | 965 | 67 | 0 | 3 |

- **Census and log agree** on every slot in all three runs. The census counts every call, so no call was missed. Both
  files are written together after the `ServerDeactivate` and `GameShutdown` exits.
- **Nesting is valid** in all three: every `enter` has its `exit`, and no exit is unmatched.
- **Untyped calls:** none on `de_dust2`. On `as_oilrig`, the first recording showed 5 `EmitAmbientSound` calls (the
  `ambient_generic` entities), so it was typed and the map recorded again.
- **Reproducible.** The two `de_dust2` runs have identical map loads once time, random numbers and command seeds are
  masked, and an identical call structure (`calllog_report --same`). After the map load, they drift apart with the
  frame timing.
- Frame time 0.0099 s in 843 of 864 frames: `1/(fps+1)` at 100 fps (`Host_Autosleep`).
- About 37 MB for the three, gitignored, with each run's `calllog-report.md`.

**Map load** (`de_dust2`; `as_oilrig` has the same shape) [verified]:
- Top level, in order: `GetGameDescription`, `GameInit`, `GetHullBounds` ×4, `PM_Init`, `RegisterEncoders`,
  `ResetGlobalState` ×2, `GetGameDescription`, then per entity `KeyValue`… `Spawn` (101 entities), then
  `ServerActivate`. This matches `sv_game.c:5231-5341` and `sv_init.c:598`.
- Every `Spawn` returned 0.
  - `de_dust2`: 11 classes, 414 key/values, 398 handled by the game.
  - `as_oilrig`: 17 classes, 532 key/values, 521 handled.
- `CreateBaseline` was called 47 times on `de_dust2` and 56 on `as_oilrig`. Each line holds the 340-byte
  `entity_state_t`.
- The engine finds an entity class through `dlsym` on the class name (`sv_game.c:1064`), not through the tables. So
  the class factory's `PvAllocEntPrivateData` appears at depth 0, right after the `classname` key/value.

**Precache order** (`de_dust2`) [verified]. For each kind, the same name always got the same index, and each new name
got the next one:

| Function | Calls | Names | First index |
|---|---:|---:|---:|
| `PrecacheModel` | 223 | 170 | 44 (1 is the map, 2-43 its inline models: task 2d) |
| `PrecacheSound` | 399 | 298 | 1 |
| `PrecacheGeneric` | 5 | 5 | 1 |
| `PrecacheEvent` | 33 | 29 | 1 |
| `RegUserMsg` | 84 | 84 | 60 |

`DecalIndex` (42 calls, 41 names) is a lookup in the engine's decal list, starting at 181. It does not register
anything.

**Frames and commands** [verified]:
- **A frame** is `StartFrame`, then the director's player commands, then the relinks of other entities (`SetAbsBox`,
  and `Touch` on contact).
- **A player command** is `CmdStart`, `PlayerPreThink`, `AllowLagCompensation` (once for each other player in the
  physents), `PM_Move`, `SetAbsBox`, `Touch` (when touching), `PlayerPostThink`, `CmdEnd`.
- **The drop** is `CreateNamedEntity("weaponbox")`, with `PvAllocEntPrivateData` nested inside, then `SetSize` and
  `SetModel` (each relinking through `SetAbsBox`); the box is then touched.
- **`as_oilrig`:** `Use` once (the elevator), `Think` 102 times; the `func_door` was relinked 512 times, with its
  velocity (z = 100 during the ride).
- **100 commands were not run** (2.90-3.39 s), a fake-client artefact of the engine [verified in source; the timing
  matches exactly]:
  - A real client's `connecttime` is set at `begin` (`sv_client.c:2185`). Fake clients never send `begin`, so theirs
    is set by the first once-a-second `SV_CheckCmdTimes` (`sv_main.c:247-290`).
  - That check then finds about 0.9 s of commands already run, more than `clockwindow` (0.5 s), and makes the engine
    ignore commands for 0.5 s (`sv_pmove.c:891-905`).
  - A Rust engine that follows the C code inherits this. M2 uses real clients, which are not affected.
- **100 commands ran without `AllowLagCompensation` or `SetAbsBox`:** those before `jointeam`/`joinclass` at 2.52 s.
  Before joining, the players are not in the physents of the other [inferred].

**Engine facts found on the way** [verified in source and by measurement]:
- **Hibernation counts only real clients.** `sv_hibernate_when_empty` (default 1) ignores bots (`host.c:196-198`,
  `:458-468`). With fake players alone, the dedicated server sleeps 50 ms per frame: about 20 Hz instead of 100. The
  first recording ran so (179 frames in 9 s) and was superseded. Every call-log recording now sets
  `+sv_hibernate_when_empty 0` through `SERVER_ARGS`. The earlier fake-player-only recordings (the S2 `*-cov-*`
  sets, 2c) were made with the same script and the default, so presumably at about 20 Hz. Their oracles record each
  call with its inputs, so they stay valid; only their pacing differs [inferred].
- **The random generator is seeded from the clock** on first use (`common.c:109-117`), so `RandomLong` and
  `RandomFloat` results differ per process. The Rust engine can seed it however it likes, as long as the game sees
  the same distribution [inferred].

**Coverage** (what fake players confirm, and what they cannot):
- **Confirmed by these recordings:**
  - map load, entity spawning, precache and user-message registration;
  - cvars, server commands and light styles;
  - player commands with movement, touching, jumping, ducking;
  - dropping a weapon and picking it up;
  - a moving brush entity (`Use`, `Think`, pushes);
  - `TraceLine` (72 calls, all inside `PlayerPreThink`);
  - session end (`ServerDeactivate`, `GameShutdown`).
- **Not exercised by fake players, used by the browser sessions** (S0.5 `session4`, S3 `cap1`): engine slots
  - `ModelIndex` (13,949 calls in `session4`), `TraceTexture` (180), `DropToFloor` (2);
  - `Cmd_Args`, `Cmd_Argc`;
  - `GetPhysicsInfoString`, `PlaybackEvent`, `SetFatPVS`, `SetFatPAS`, `CheckVisibility` (228,085).

  They come from shooting, events and the per-client network path. The engine skips that path for fake clients
  (`sv_frame.c:781`, `:826`, `:915`; `sv_pmove.c:923-924`): `SetupVisibility`, `AddToFullPack`, `UpdateClientData`
  and `GetWeaponData` were never called. **These are typed and will be logged as soon as a session reaches them, but
  only a browser session can.** M2 and M3 are where they are checked. Fake-player logs do not replace browser
  integration tests.
- **Game functions never called in either map** (28 on `de_dust2`): save and restore (single-player only), the
  per-client network functions above, `ClientDisconnect` and `ClientKill`, the spectator functions, `Blocked`,
  `PM_FindTextureType`, `ShouldCollide`, `CvarValue`/`CvarValue2`, `ConnectionlessPacket`, `InconsistentFile`. On
  `de_dust2` alone, `Use` and `Think` were also never called; `as_oilrig` calls both.
- Studio hitboxes stay with task 4 (D20 scope).

## Task 2c: random world queries through the SSE2 engine

**Tool** [verified, by tests and runs]:
- `crates/csrs-spy/src/ffi_wqrandom.rs` (i686 FFI) and `crates/csrs-spy/src/wqr.rs` (format and generator,
  target-independent, 3 unit tests).
- `WQRANDOM=<n>[,<seed>] e2e/s05/scenario.sh e2e/s05/scenarios/wq-random.scn <map> <name>`, with the SSE2 engine
  (`ENGINE=target/refs/engine-sse2/xash`) and the original ReGameDLL. Two fake players stand at their spawns. At the
  director's `end`, the spy asks the running engine generated questions and records each answer as given. Nothing
  is compared at that point.
- The spy's own calls go to the engine's original functions, so they do not appear in the census.

**Outputs** (gitignored, in `e2e/s05/out/<name>/`):
- **`sv-random.bin`**, format `CSRSWQ01` (`wqr.rs`): the engine functions ReGameDLL calls, through the engine's
  `SV_Move` path: `pfnTraceLine`, `pfnTraceHull`, `pfnTraceModel`, `pfnTraceTexture`, `pfnPointContents`.
  - Chunks as in v2: `STREAM_INFO`, then one `EDICT` per entity in use (index, serial number, classname, model,
    raw i386 `entvars_t`), then `SV_QUERY` (ordinal, kind, arguments, result).
  - A `TraceResult` is recorded raw (56 bytes), with `pHit` replaced by the hit edict's index (-1 for null).
  - Added in task 4: `AREA_LINKS` (`0x54`, the engine's area tree and link lists) and `STUDIO_BONES` (`0x56`, every
    bone setup the engine asked the game for, with its arguments and matrices; in `pmove-random.bin` too). See 4b, 4g.
- **`pmove-random.bin`**: the pmove callbacks (`PM_PlayerTrace`, `PM_PointContents`, `PM_TestPlayerPosition`), as a
  v2 stream.
  - Asked in the engine's `playermove_t` as the last live `PM_Move` left it, with `usehull` 0-3 in turn.
  - They go through the recording hooks, so they are encoded exactly as in a live recording.
  - Their calls have **entry 2** (synthetic: no movement call). `pmq::validate` accepts it and counts it
    separately.

**What is asked:**
1. Points uniform in the world model's bounds. Every probe is a recorded `pfnPointContents`. A point is kept as a
   trace start when it is neither solid nor sky.
2. From each kept point:
   - a `pfnTraceLine` and a `pfnTraceHull` (hulls 0-3 in turn, `no_monsters` alternating) in a random direction;
     one direction in eight is axial; lengths run from 1 to 4096 units, log-uniform; one trace in 16 has zero
     length;
   - a `pfnTraceTexture` for one point in eight.
3. At each hit: a point at one of 11 distances from the surface (0 to 2 units, clustered around
   `DIST_EPSILON` = 0.03125), on either side, and short traces from there.
4. At each player: traces aimed at a random point of the player's box, from an open point 16 to 1024 units away.
5. Through each brush entity (`SOLID_BSP`, inline model): `pfnTraceModel` on hulls 0-3, plus `pfnTraceLine` and
   `pfnTraceTexture` across its box widened by 64 units.

**Fixed during development** [verified]:
- The world edict's `mins`/`maxs` are zero: `SV_SpawnEntities` sets only its model, solid and movetype
  (`sv_game.c:5131-5135`). The bounds therefore come from the engine's own `PM_GetModelBounds` on the world model.
- Aimed traces that started anywhere on the map hit a player 44 times in 800. Starting them within 1024 units
  raised that to 362.

**Runs, 2026-12-11** (n = 4000, seed 1; SSE2 engine `ef17efa2...`, original ReGameDLL) [verified, measured]:

| Map | `sv-random.bin` queries | entities | `pfnPointContents` (SOLID / EMPTY / SKY / WATER / LADDER) | `pfnTraceLine` / `pfnTraceHull` (0/1/2/3) | `pfnTraceModel` / `pfnTraceTexture` | `pmove-random.bin` queries |
|---|---:|---:|---|---|---|---:|
| `de_dust2` | 47,807 | 98 | 25,784 / 5,077 / 3,330 / 0 / 0 | 6,458 / 1,400 1,416 1,414 1,428 | 800 / 700 | 20,000 |
| `de_nuke` | 49,803 | 165 | 18,263 / 5,127 / 1,148 / 0 / 1 | 11,642 / 1,425 1,395 1,451 1,451 | 5,920 / 1,980 | 20,000 |
| `as_oilrig` | 24,991 | 105 | 3,675 / 4,728 / 638 / 162 / 0 | 7,424 / 1,420 1,422 1,403 1,419 | 1,760 / 940 | 20,000 |
| `de_aztec` | 46,317 | 254 | 12,364 / 4,685 / 6,334 / 16 / 0 | 10,539 / 1,313 1,288 1,284 1,294 | 5,360 / 1,840 | 20,000 |

- **Hits.** Traces hit the world, players (between 56 and 248 hull traces per map, and a similar number of line
  traces), and these brush and other entities: `func_breakable`, `func_wall`, `func_door`, `func_door_rotating`,
  `func_button`, `cycler_sprite`.
  - Across the four maps, a few thousand traces start in solid and several thousand end at a partial fraction:
    edge cases are well represented.
  - Every usehull 0-3 appears in `pmove-random.bin` (about 2,000 traces and 2,000 position tests each per map).
- **Reproducible.** A second `de_dust2` run in a new process asked the same 47,807 and 20,000 questions and got
  identical answers (`wq_inventory --same`). The file hashes differ only because the entity snapshots and stream
  information hold process pointers and times.
- **Size:** about 21 MB for the four maps, gitignored.

**Limits of this oracle** [verified unless tagged]:
- **pmove queries see only the last live call's physents**, the entities near the players. Water brush entities
  elsewhere are not in that list. So on `as_oilrig`, `PM_PointContents` answers EMPTY at points where
  `pfnPointContents` answers WATER [inferred: Xash3D's pmove contents checks only the physents list]. The water
  answers of pmove are in the `sse2full-cov-*` recordings (about 11,500).
- **Studio hitboxes:** players were hit, but whether the engine used their hitboxes or their boxes for those traces
  is not determined yet. That is task 4's last step.
- One seed per map; more seeds or a larger n are one command each.

## Task 2d: BSP facts, seen from outside

**Tool:** `crates/csrs-spy/examples/map_facts.rs` [verified, by runs]. It builds nothing new. Instead, it checks the
map file against oracles that already exist:
- the map CRC from `csrs_signon::map_crc` (S3, after `experiments/bsp-map-crc`);
- the key/values and `GetHullBounds` results in the call log (2b);
- the resource lists and `svc_serverdata` the unmodified server sent in the S3 captures. These are decoded by
  `csrs-msg`'s verifier, with its new option `--resources <file>`. The capture still verifies with no mismatches;
- the WADs a map uses, from A0's `csrs_assets::deps`.

It prints counts and key names only. Its outputs (`map-facts.md`, the captures' `resources.tsv`) hold file names, so
they stay in the gitignored folders.

**Runs, 2026-12-11** (`calllog-dust2-v3` with `cap2` and `cap1`; `calllog-oilrig-v3`; the engine's own map CRC from a
short run of the SSE2 engine with logging on) [verified, measured]. **All checks pass on both maps:**

| Check | `de_dust2` | `as_oilrig` |
|---|---|---|
| Map CRC: ours = the engine's log = every `svc_serverdata` | 1159425449, equal (3 sign-ons in `cap2`, 2 in `cap1`) | 3821752478, equal (no capture) |
| Entities in the lump = key/value blocks passed = spawned | 101 | 101 |
| Blocks equal to the file once the engine's rewrites are applied | 101 of 101 | 101 of 101 |
| Inline models (`*n`); `SetModel` bounds against the file | 42; all 42 widened by exactly 1 unit on every side | 50; all 50 widened by 1 |
| First model the game precaches = 1 + inline models + 1 | 44 | 52 |
| Resource list entries at the call log's index (game names), engine's own entries explained | sounds 298/298, models 170/170 + 43, generic 5/5 + 2, events 29/29; nothing unexplained | (no capture) |
| Player hulls: `GetHullBounds` = `svc_serverdata` | equal | (no capture; same `GetHullBounds` results) |

**What the engine does with a map, so `csrs-bsp` and `csrs-engine` must do it too** [verified in source and by the
checks above]:
1. **Map CRC.** CRC-32 of lumps 1-14 without the final XOR (`mod_bmodel.c:4000-4067`). Already in `csrs-signon`.
2. **Entity key/values.** The engine reads the lump and does not pass it to the game as written (`SV_ParseEdict`,
   `sv_game.c:4862-5040`):
   - it skips empty keys or values and `wad`;
   - it passes `classname` first, before the entity has private data, and drops any later `classname` (one entity
     on `de_dust2` has two);
   - it cuts trailing spaces from the other keys;
   - it passes `angle` as `angles`: `"x yaw z"`, where x and z are the entity's angles so far. So a key the game
     handled earlier can set them (2 such entities on `as_oilrig`). `-1` becomes `"-90 0 0"` and `-2` becomes
     `"90 0 0"`.

   Keys starting with `_` are dropped only on sky-sphere maps; here they are passed (`_light`, `_ah`).
3. **Inline model bounds** are the file's, widened by one unit on every side (`mod_bmodel.c:2237-2239`). The game
   sees the widened bounds through `SetModel`.
4. **Model indices.** 1 is the map (`maps/<name>.bsp`), and `*n` is at n + 1 for every submodel
   (`sv_init.c:1025-1027`, `:1038-1042`). The game's models follow.
5. **Resources the engine adds itself** after `ServerActivate` (`SV_CreateGenericResources`, `sv_init.c:350-367`):
   - the map's `.res` list and `reslist.txt` (none here);
   - every WAD whose textures the map uses: 2 on `de_dust2`, the same set A0 computes.

   A sentence marker `!` would be added once for sentence sounds (`sv_init.c:398-404`); none on these maps.
6. **Hull sizes.** The game sets hulls 0-2. It returns 0 for hull 3, which keeps the engine's ±32
   (`sv_pmove.c:437-455`). All four are sent, as chars, in `svc_serverdata` (`sv_client.c:1507-1511`).

**Gaps** [verified]: only `de_dust2` has captures, so the resource-list and hull checks ran on one map. Decals do not
appear in the server's resource list on this engine (it sends only the names of `host.draw_decals`, which is empty on
a dedicated server [inferred]).

## Task 3: `csrs-bsp`, oracle first (D21)

D21 (2026-12-11) keeps task 3 as planned and adds `csrs-text`. The engine's text routines move out of `csrs-signon`, so the
console tokenizer and the entity lump share one tested copy. `csrs-bsp` and `csrs-text` have no `unsafe`, no I/O and no
globals, so they serve the native engine, the C ABI adapter and WebAssembly alike.

### 3a. The oracle: the engine's own brush models

- **Layouts** [verified, ran]: `experiments/model-layout` compiles a probe with the exact defines and flags of
  `mod_bmodel.c` in the SSE2 engine and prints `sizeof`/`offsetof` for the 16 structures the dump reads (`model_t` is
  392 bytes, `msurface_t` 92, `mextrasurf_t` 324, ...). Node children are pointers in this build (BSP 30).
- **Spy mode `BSPDUMP=1`** [verified, in code and by runs]. The spy exports `Server_GetPhysicsInterface`; the engine
  looks it up in the game library and hands it its physics API (`sv_phys.c:2101-2128`). The spy keeps the API and
  forwards the call when the real library has the export. The original ReGameDLL has none (`nm -D`), so the spy returns 0,
  which the engine treats like a missing export: it prints one console warning (`sv_game.c:5303-5306`) and nothing else
  changes. At the first `StartFrame` it walks every model slot through `pfnGetModel` (`SV_ModelHandle`, `server.h:492-497`)
  and the area tree through `pfnGetHeadnode`, and writes `models.bin` (format `CSRSMD01`, `crates/csrs-spy/src/mdump.rs`)
  with pointers turned into indices and floats as bits. The walk checks every pointer it follows against the array it
  should be in and counts anomalies.
- **Recordings** (SSE2 engine, original ReGameDLL, private) [verified, measured]:

| Map | brush models | leafs dumped | vis row bytes | anomalies |
|---|---:|---:|---:|---:|
| `de_dust2` | 43 | 1,455 | 151 | 0 |
| `de_nuke` | 95 | 2,742 | 233 | 0 |
| `as_oilrig` | 51 | 1,728 | 173 | 0 |
| `de_aztec` | 96 | 1,951 | 100 | 0 |

### 3b. `csrs-text`

- **What** [verified, in code]: `COM_ParseFileSafe` with all seven `PFILE_*` flags and the engine's buffer-size
  behaviour, `Q_atoi`, `Q_atof` (double accumulation, last `.` wins, hex and `'c'` forms, no exponent) and `Q_atov`, ported
  from `public/crtlib.c:743-875` and its number routines. `csrs-signon`'s console tokenizer now calls it.
- **Parity** [verified, ran; `experiments/text-parity`]: 935,670 texts (300,000 random, plus the entity lumps of the 150
  maps and each of their quoted values) answered by the engine's `crtlib.c` built with the SSE2 flags: 4,678,350 numbers
  and 25,223,279 tokens under eight flag and buffer settings, **0 differences**. A planted one-bit change in the answers is
  found.
- **No regression in S3** [verified, ran]: `csrs-signon`'s tests pass. Both S3 captures still verify with no mismatches.
  The two sign-on fuzz corpora (5,198 and 7,911 inputs) replay cleanly.

### 3c. `csrs-bsp`

**What it does** [verified, in code; `crates/csrs-bsp`]: a version 30 file becomes the brush-model data the server holds,
in `Mod_LoadBmodelLumps`'s order. `src/load.rs` names the engine function and lines for each step:
- **lumps and entities:** the lump checks, Blue Shift's swapped directory, the worldspawn check and model origins;
- **geometry:** planes, submodels, vertexes, edges, surfedges;
- **textures:** names, defaults, animation chains, then visibility and texinfo;
- **surfaces:** flags, bounds, texture extents, face bevels, the light sample count, light offsets;
- **leaf tree:** mark surfaces, leafs, nodes and parents, clip nodes;
- **hulls:** hull 0, then the four hulls, bounds, radius, flags and origin of every submodel. That includes the
  engine's copy-the-previous-model chain and `MODEL_WORLD`.

It keeps no light data or pixels. A dedicated server needs neither: `pfnGetEntityIllum` has 0 calls in every recording,
and `light_level` comes from the user command (`sv_pmove.c:941`). Unsupported and refused: versions 29, BSP2 and BSP30EXT.
It reads no `.lit` file and no BSPX lump; a map with one-byte light is reported as monochrome, as the engine expands it.

**Engine quirks kept** [verified, in code; each covered by a unit test]:
- an inline model named by no entity takes the last entity's origin;
- a mark surface that is negative in 16 bits becomes surface 0 while the map has at most 32,767 surfaces;
- a texinfo texture out of range becomes texture 0;
- an animated texture with a missing frame resets the base's total but keeps the links made before the gap;
- the bevels take `v[1]` for surfedge 0 and the bounds take `v[0]`;
- a node reached twice keeps its last parent and is counted twice in hull 0;
- a face whose edges run past the surfedges is skipped and stays empty;
- a hull whose head node is out of range keeps the previous model's clip-node array with no planes.

**Deviations, all refusals (`Error::OutOfRange`)** where the engine would read or write outside its arrays
[verified, in code; unit tests]:
- **short or unreadable data:** a texture lump too short for its table or headers, or texinfo without textures;
- **bad indices:** a face's plane or texinfo, a node's plane or child, or a surfedge's vertex out of range;
- **edge counts:** a negative edge count (the engine sizes the face's bevel allocation with it and writes past it,
  `mod_bmodel.c:1723-1729`);
- **leaf contents:** a leaf child whose contents are 0 or more (it would be walked as a node), or below -32,768
  (hull 0's 16-bit child would wrap into a node index);
- **empty arrays:** a mark-surface fix-up with no surfaces at all, and no nodes, or a world without submodels or leafs;
- **bad graphs:** a node graph with a cycle or more than 2^24 paths.

The engine stops (`Host_Error`) in the same places it does, as `Error::Host`.

**The id promise** [verified, in code, by fuzzing and on every map]: `Bsp::check_ids` states what a loaded map
guarantees. Every typed id names an element that exists, hull 0's node children are in range, and the edge vertexes the
engine reads exist. Later stages can index without checks. Raw integers that the engine keeps unchecked are documented
as such: clip-node children, hull ranges, leaf mark ranges and visibility offsets.

**Unit tests** [verified, ran]: 21 tests on synthetic maps (`src/testkit.rs`, a builder that also writes broken files)
and 20,000 corrupted files, each loaded both as a world and as another brush model.

**Mutation check** [verified, ran]: 11 hand-made changes to `load.rs`, each run against the dump parity on `de_dust2` and
against the unit tests.
- **Caught by the maps:** 2 of the first 8 (single-precision extents, bounds not widened).
- **Equivalent everywhere:** 2, which no check can catch:
  - the aguirRe clip-node wrap is undone by the 16-bit store;
  - the "water" name test cannot see case, because names are already lowercase.
- **Equivalent on the map only:** dropping the light offset's ×3 changes nothing when every offset is a multiple of 3.
  The one-byte-light unit test catches it.
- **Needed synthetic data:** 3 (surfedge 0 in a bevel, a node reached twice, an animation gap). Tests were added for the
  first two; the third was already caught.
- **Three more mutants** (-0.0 sign bits, signed texinfo flags, the 32,767 fix-up limit) survived the unit tests until a
  test was added for each.

Every non-equivalent mutant is now caught.

### 3d. Strict parity

| Check | Result |
|---|---|
| **Engine dump, field by field, floats by bits** (`csrs-spy` example `bsp_parity`) | `de_dust2` 138,674 comparisons, `de_nuke` 199,400, `as_oilrig` 148,318, `de_aztec` 166,677: **0 differences** [verified, ran] |
| **2d facts through `csrs-bsp`** (`map_facts` now reads entities with the engine's spawn tokenizer and bounds from `csrs-bsp`) | identical reports on `de_dust2` (`cap2` and `cap1`) and `as_oilrig`, except one line: the `SetModel` bounds now **equal** `csrs-bsp`'s model bounds (42/42, 50/50) instead of "file widened by one" [verified, ran] |
| **Every map in the game data** (`csrs-bsp` example `bsp_sweep`) | 150 of 150 read, ids checked, 0 refused, 0 panics, 0 warnings; all have 3-byte light, none is Blue Shift or has BSPX; slowest load 137 ms natively (release) [verified, ran] |
| **`goldsrc-rs` 2.0.0 on the raw lumps** (`experiments/bsp-goldsrc-xcheck`) | 150 of 150 maps the same, 3,580,017 comparisons; a planted one-bit change makes all 150 differ [verified, ran] |
| **Fuzzing** (`fuzz/fuzz_targets/bsp_load.rs`, synthetic seeds only) | three findings, all fixed (below); then a clean 600 s run (22,081,910 inputs, no crash), and the whole corpus (1,715 inputs) plus the three crash inputs replayed on the final code [verified, ran] |
| **wasm32** (`scripts/wasm-check.sh`; `experiments/bsp-wasm`) | `csrs-text` and `csrs-bsp` build for `wasm32-unknown-unknown`. Run in Node 22 as a module with no imports, `load` gives the same digest as the native build on all 150 maps (1,255 MB of `Debug` text hashed, 150 distinct digests) [verified, ran] |

**What the checks found** [verified]:
1. **A wrong test constant, not a loader bug.** The first parity run differed in one value per model: hull 3's
   `maxs.z`, 32 in the engine against 18 in `csrs-bsp`. ReGameDLL's ducked hull is (-16,-16,-18)/(16,16,32)
   (`dlls/util.h`, `VEC_DUCK_HULL_*`; set through `GetHullBounds`, `dlls/client.cpp:5375-5402`). The 18 is the engine's
   default before the game is asked (`pm_trace.c:29-45`), and I had taken it by mistake. Fixed in the tests, the
   parity tool and the fuzz harness.
2. **Fuzzing found three problems:**
   - **A checker that was too strict.** A face with a negative first edge and no edges reads nothing. The engine keeps
     it, and so does `csrs-bsp`; `check_ids` now accepts it.
   - **Leaf contents below -32,768**, which hull 0 wraps into a node index. Now refused.
   - **A real panic.** A mark-surface fix-up in a map with no surfaces indexed an empty array. Now refused.

   A review after these findings made three spots of C `int` arithmetic wrap explicitly instead of panicking: the
   light sample detection, the clip-node count and the texture table bounds on 32-bit targets.

**Not covered yet** [verified, by what the checks contain]:
- the area tree in the dump (task 4, `csrs-world`, owns it);
- brush models loaded as separate files (the dumps hold the world and its inline models only, so `world: false` is
  covered by unit tests alone);
- Blue Shift files, BSPX and one-byte light (no such map in the game data; synthetic tests only);
- the renderer's data.

## Task 4: `csrs-world`, the collision and world queries (D21)

`crates/csrs-world` answers the engine's world queries in Rust, on top of `csrs-bsp`: the movement callbacks
(`pm_trace.c`, `pm_surface.c`) and the game library's queries (`sv_world.c` and the `pfn*` wrappers in `sv_game.c`).
`#![forbid(unsafe_code)]`, no I/O, no globals, no C ABI types: entities are typed values (`PhysEnt` for movement, `Body`
for the server), and whoever owns the edicts (task 5) fills them in. Every walk is index-checked and bounded; where the
engine would crash, loop or stop the server, the crate returns an `Error` instead (below, "Legacy engine defects").

**Status (2026-12-11): done.** Part 1 (everything but studio hitboxes) and part 2 (studio hitboxes, 4g) are checked bit
for bit against the SSE2 engine. The bones themselves are the game's: `csrs-world` takes them through a trait.

### 4a. What is ported [verified, by reading the engine and by the parity runs]

| Engine code | `csrs-world` | Notes |
|---|---|---|
| `PM_HullPointContents`, `PM_RecursiveHullCheck`, the box hull (`pm_trace.c`, `mod_bmodel.c:568-592`) | `hull.rs` | the `goto` walk, `DIST_EPSILON`, the clamp, the backup loop and its "backed up past 0" case |
| `PM_PlayerTraceExt`, `PM_TestPlayerPosition`, `PM_PointContents`, `PM_TraceModel`, `PM_HullForBsp`, `PM_TraceTexture` | `pm.rs` | physent filters, rotated and transformed boxes, `usehull` to hull mapping |
| `PM_RecursiveSurfCheck` with face bevels | `map.rs` | bevel contents as on a dedicated server (no texture pixels) |
| `CreateFromEntity`, `VectorITransform`, `TransformPositivePlane`, `World_TransformAABB` (`matrixlib.c`, `world.c`) | `math.rs` | single-precision `sinf`/`cosf` from `csrs-math`, operations in C order |
| area tree: `SV_CreateAreaNode`, link and unlink (`sv_world.c:401-693`) | `area.rs` | lists kept in the engine's order (append at the tail, relink moves to the tail) |
| `SV_HullForBsp`, `SV_HullForEntity`, `SV_ClipMoveToEntity`, `SV_ClipToEntity`, `SV_ClipToLinks`, `SV_Move`, `World_MoveBounds`, `World_CombineTraces` | `sv.rs` | group masks, owner rules, `MONSTERCLIP`, `NOMONSTERS`, `ignoretrans`, missile box |
| `SV_PointContents` with `SV_WaterLinks`; `pfnTraceLine`, `pfnTraceHull`, `pfnTraceModel`, `pfnTraceTexture`, `pfnPointContents` | `sv.rs` | each wrapper's own rule (`TraceLine` reports the world for no hit; `TraceModel` clips a brush model as a pusher) |
| `Mod_HullForStudio`, `Mod_SetStudioHullPlane`, the studio cache, `Mod_HitgroupForStudioHull` (`mod_studio.c:205-433`) | `studio.rs` | part 2; the engine's studio globals kept as one state shared by movement and server; bones through the `Bones` trait |
| `SV_HullForStudioModel`, `SV_StudioPlayerBlend`, `SV_CheckSphereIntersection`, the hitbox loop of `SV_ClipMoveToEntity` | `sv.rs` | part 2 |
| `PM_HullForStudio`, `PM_AllowHitBoxTrace`, the hitbox loops of `PM_PlayerTraceExt` and `PM_TestPlayerPosition` | `pm.rs` | part 2 |
| the subset of a `.mdl` the world reads (header flags, bone count, hitboxes, sequence boxes and blend ranges) | `studio.rs` | `StudioModel::parse`, every table bounds-checked |

Engine configuration as for `cstrike` [verified in source]: no `ENGINE_PHYS_PUSHER_EXT`, no `QUAKE_COMPATIBLE`;
`FWORLD_SKYSPHERE` never set on a dedicated server; `sv_clienttrace` 1. ReGameDLL exports no `ShouldCollide` and no
physics interface (`dlls/cbase.cpp:57-64`), so no world query calls game code, apart from the studio bones (4g).

### 4b. The oracle, extended: the engine's area links [verified, ran]

The first server-side run left 2 differences in 45,862 on `de_aztec`. In both, a player (edict 2) and a `func_wall`
(edict 207) hang in the same area node, the move starts inside both, and the engine reports the wall's trace while
`csrs-world` reported the player's. When two entity traces start solid, the later one in the node's list replaces the
total, so **link order is behaviour**: players are relinked every frame and sit at the tail. The snapshot of 2c holds no
order, so I had linked in edict order.

The fix is in the oracle, not a guess: `sv-random.bin` gains a chunk `AREA_LINKS` (kind `0x54`, `wqr.rs`): every area
node's axis, distance, children and its three lists in the engine's order, read through the physics interface's
`pfnGetHeadnode` (`ffi_wqrandom.rs`, `area_links`; `areanode_t`, `engine/physint.h:57-65`; every pointer checked against
the node array or the edict array). It is written before the first query and after the last; the two are equal in every
run (the queries link nothing). Older readers skip it. The parity tool links in the recorded order, then offers every
other edict to `link` and compares the whole tree.

New recordings, same command as 2c with `WQRANDOM=4000,1` and the SSE2 engine (old folders kept):
`wq-dust2-s1-area`, `wq-nuke-s1-area`, `wq-oilrig-s1-area`, `wq-aztec-s1-area` (same query counts as the `-s1` runs),
and **`wq-airstrip-s1-area`**, recorded because none of the four maps has a brush entity with angles: `de_airstrip`'s
`func_rotating` turns all the time.

### 4c. Strict parity (`crates/csrs-spy/examples/world_parity.rs`) [verified, ran]

Floats compared by bits, whole `pmtrace_t` and `TraceResult` records by bytes. Movement: `sse2full-cov-*` (`pmove-v2.bin`)
plus the 2c `pmove-random.bin`; server: `sv-random.bin`. Reports beside each recording (`world-parity.md`).

| Map | Compared | Different | Deferred (studio hitboxes) | Area tree |
|---|---:|---:|---:|---|
| `de_dust2` | 127,185 | **0** | 4,312 | equal |
| `de_nuke` | 86,714 | **0** | 400 | equal |
| `as_oilrig` | 70,559 | **0** | 158 | equal |
| `de_aztec` | 104,961 | **0** | 455 | equal |
| `de_airstrip` | 83,870 | **0** | 4,415 | equal |
| **total** | **473,289** | **0** | 9,740 | |

Edge cases inside the equal server traces (counted by the tool, five maps together): 105,958 traces; 29,934 start solid,
19,304 all solid, 10,630 start solid and get out; 2,500 zero-length moves; 37,658 with 0 < fraction < 1; 6,989 non-axial
plane hits; 22,919 entity hits and **89 hits on a rotated brush entity** (`de_airstrip`, its transformed plane included).
Every hull of every query kind is represented (the table per hull is in each report).

Also run: the old `-s1` streams without `AREA_LINKS` (edict-order linking) still give 0 differences on `de_dust2`,
`de_nuke` and `as_oilrig` and exactly the 2 order cases on `de_aztec`.

### 4d. Unit tests, fuzzing, depth, wasm32 [verified, ran]

- **Synthetic map tests** (`crates/csrs-world/tests/synthetic.rs`, 14 tests, on `csrs_bsp::testkit::Builder::minimal`):
  point contents on and off a plane; the `DIST_EPSILON` stop; starting on a plane; starting in solid (staying in, getting
  out); zero-length moves; every hull, the out-of-range hull number; the box hull's half-open faces; `NOMONSTERS` and the
  passed entity; a brush entity offset by its origin; a rolled and a yawed brush model; `TraceModel` on a non-solid brush
  entity; water links; `TraceTexture`; the engine's fatal errors as `Err`; link-order ties both ways. Unit tests: area
  tree shape and order, box hull, malformed hulls, shared nodes, NaN. Part 2 added `tests/studio.rs` (11 tests, 4g) and
  unit tests for the studio planes, cache, shield rule, `.mdl` parsing, the player blend and the sphere test: 37 tests in
  the crate.
- **Depth and work bounds, measured on all 150 maps of the game data** (the parity tool's `deepest`): the deepest clip
  path is 199 nodes (`rocket_frenzy`); the walkers allow 1,024 (and never more than the node count). Four Half-Life maps
  (`contamination`, `disposal`, `pool_party`, `rocket_frenzy`) **share clip nodes between paths**: their graphs are not
  trees, so "one visit per node" is not a valid bound. The largest unfolded graph (every path from a head) is 12,244
  node entries. Each walk gets a budget of 4 x nodes + 65,536 visits (`hull::visit_budget`), above every measured graph,
  linear in the file for a hostile one.
- **Fuzzing** (`fuzz/fuzz_targets/world_query.rs`): raw BSP files, or the minimal map with nodes, clip nodes, planes and
  model heads rewritten from the input, then up to five hostile entities and eight queries of every kind. **One finding:**
  a first run stalled after about 179,000 inputs. A rerun with a 5 s per-input limit saved the input. It was the NaN
  backup loop (4f, item 1), and with the guard the input runs in 1 ms. Then a clean 600 s run: 3,848,479 inputs, no
  crash, no timeout. That run started from the whole earlier corpus, so the corpus replays clean on the final code.
  Log in `private/s4/world/`.
- **wasm32** (`scripts/wasm-check.sh csrs-world`; `experiments/world-wasm`): builds for `wasm32-unknown-unknown`. In Node
  22, with every inline model placed as a brush entity (half of them turned) and 20,000 queries of every kind per map,
  **the answers equal the native build's on all 150 maps** (3,000,000 answers, 150 distinct digests). The 1.2 % that
  are refusals are equal too.
- **Clippy** clean (host, i686, fuzz); hygiene clean; workspace tests 286 passed, 1 ignored (part 1; part 2 in 4g).

### 4e. Required behaviour that looks odd (kept, tested)

These are what the engine does on valid data; the client and the game library see them, so they stay.
1. **The box hull is half open** (`mod_bmodel.c:568-592` with `PlaneDiff < 0` choosing the back side): a point on the
   maxs face is outside, on the mins face inside.
2. **A trace that starts exactly on a plane and moves into solid** ends with fraction 0, not `startsolid`.
3. **The hit plane's distance is recomputed through the end point** for an entity that is not rotated
   (`SV_ClipMoveToEntity`): `dist = endpos · normal`, not the plane's own distance.
4. **The ducked hull on the server.** `pfnTraceHull` with hull 3 passes CS's ducked box (50 units tall).
   `SV_HullForBsp` picks hulls by size (x <= 36, z > 36), so it gets the standing hull 1, offset by the difference of
   the mins (18 units).
5. **Ties follow link order.** Two entity traces that both start solid: the later in the area node's list wins. If the
   first is all solid, the walk of that list stops there and the first wins.
6. **`pfnTraceLine` reports the world when nothing is hit** (a null or freed hit becomes edict 0).
7. **Water links count any non-empty hull 0 contents** of a non-solid brush entity, so the leaf contents above a
   plane count as much as those below.
8. **An empty-hull test that is off by one** (`pm_trace.c:217`, `firstclipnode >= lastclipnode`): a hull whose head is
   the last clip node of the lump counts as empty and never collides. On compiled maps the head is the first node of
   its block (pre-order), so it can only meet a one-node hull. Kept, tested on the synthetic map.
9. **Model names are case-insensitive** (the engine's file system): `de_airstrip` names `models/PG-150.mdl` for the file
   `models/pg-150.mdl`. The parity tool resolves names the same way.

Studio hitboxes (part 2):

10. **Which traces use hitboxes.** On the server: when the model has `STUDIO_TRACE_HITBOX`, or the move has no size and no
    `FTRACE_SIMPLEBOX` (a line). A client then needs `sv_clienttrace` (0 means its box), and its hitboxes are widened by
    `sv_clienttrace` x 0.5 on every axis instead of by the trace's size. In movement: the model's flag or `usehull` 2,
    unless `PM_STUDIO_BOX`. The trace is not offset: the box's centre is traced against widened planes.
11. **Each plane is widened by `DotProductFabs(normal, half size)`**, so a turned bone widens its box by more than the
    half size on the turned axes (`Mod_SetStudioHullPlane`).
12. **A client's bones use the engine's blend, not the entity's.** `SV_StudioPlayerBlend` truncates `pitch x 3` to an
    integer, compares it with the sequence's first blend range, gives 0, 255 or a scaled value (127 if the range is
    under 0.1), and leaves the pitch 0 inside the range. Controllers are all 0x7F. The pitch reaches the game negated.
    The float-to-int conversions follow the SSE2 reference (`cvttss2si`: `INT_MIN` for a NaN or an out-of-range value,
    where C leaves it undefined), so a NaN pitch blends as "below the range".
13. **The client sphere test is not a sphere of the sequence box.** It applies to clients that are not
    `SOLID_SLIDEBOX` (`sv_world.c:1138`; live players are slide boxes, so it rarely runs). Its "squared radius" is the sum
    over the axes of the larger `|bound|`, not a sum of squares (`sv_world.c:107-139`); a 32 x 32 x 72 sequence box gives
    a radius of about 10. A line through the box but outside that radius skips the client. A NaN counts as an
    intersection.
14. **One hitbox is a plain trace**: no hitgroup. Two or more: the first, any solid one or a nearer one replaces the
    result (a result that started solid stays so), and the hitgroup is the last replacing hitbox's.
15. **No hitbox left** (one hitbox and the shield rule, item 17): the server keeps the initial trace, all solid with
    fraction 1, and reads hitgroup slot 0. The movement code clears `allsolid` instead.
16. **The studio cache.** 16 entries, cleared when the hulls it holds would reach 128; keyed by model, frame, sequence,
    angles, origin, size, controllers and blending, compared with `==`. Movement and server share it. A hit returns
    planes without asking the game, so the game sees fewer bone setups than traces.
17. **The shield rule** (`mod_studio.c:413-425`, "CS stuff"): for an entity with `gamestate == 1` (ReGameDLL: a player
    without a shield), hitbox 21 is skipped and the count drops by one. CS player models have 21 hitboxes (0-20), so
    there is no hitbox 21 to skip, and the rule **drops the last hitbox, 20**, for every player without a shield.
    Measured on the five sessions: all 10 player snapshots had `gamestate` 1, and the engine's answers equal ours,
    computed with 20 hulls. Movement traces pass no entity and use all 21.
18. ~~**A physent with neither a brush nor a studio model is skipped by `PM_PlayerTrace` but tested as a box by
    `PM_TestPlayerPosition`**~~ **Withdrawn in task 5c (5c-12): this was a misreading, and the "fix" was the bug.**
    `PM_PlayerTraceExt` traces such a physent as its box at its origin (`pm_trace.c:396-401`), exactly as part 1 did
    and as `PM_TestPlayerPosition` does (`:567-575`); nothing in `:362-403` skips it. No recording has such a physent,
    so the oracle could not tell either way. The browser demo found it: a player walked into the synthetic game's
    crate and stuck there.

### 4f. Legacy engine defects (not reproduced; documented separately)

Inputs on which the engine would hang, crash or read out of bounds. `csrs-world` returns an `Error` instead; none of
them can occur on the recorded maps, and none changes an answer on valid data.
1. **A NaN in a move hangs the server** (fuzz finding). In the backup loop of `PM_RecursiveHullCheck`
   (`pm_trace.c:296-306`), a NaN fraction never drops below 0, so `frac -= 0.1` loops forever. A finite fraction is
   clamped to [0, 1] and leaves within 11 steps. `csrs-world`: `Error::Malformed`. The game library can pass any vector
   to `pfnTraceLine`; how the engine reacts to this error is task 5's choice.
2. **Clip-node or node cycles** recurse until the stack overflows; **node indices out of range** read outside the
   arrays; **planes out of range** likewise. Refused (`Error::Malformed`).
3. **`Host_Error` cases** (the engine stops the server): a node number outside the hull's range
   (`PM_RecursiveHullCheck: bad node number`), `SOLID_BSP` without `MOVETYPE_PUSH`/`PUSHSTEP`, `SOLID_BSP` with a model
   that is not a brush model, a trigger in the clipping list. Returned as `Error::Host` with the engine's message.
4. **`SOLID_CUSTOM`** and `SOLID_PORTAL`'s CSG are not ported: no entity on the recorded maps uses them (ReGameDLL has
   no physics interface). `Error::Unsupported`, counted as refused if ever met.

Studio hitboxes (part 2):

5. **A client's sequence is not range-checked** in `SV_HullForStudioModel` (`sv_world.c:330`, before
   `SV_StudioPlayerBlend`): an out-of-range sequence reads past the table. `Error::Malformed`. (The sphere test clamps
   it to 0 first; that is kept.)
6. **The skipped hitbox keeps stale planes.** With the shield rule on a model that does have a hitbox 21, slot 21 keeps
   whatever planes and hitgroup the previous call left there, and since the count drops by one, the last hitbox is the
   one that is never traced. With CS's 21-hitbox player models only the second half happens (item 17 above). Ported as is
   (it is the behaviour on valid data); listed here because it is an engine bug, not a design.
7. **The cache key holds neither the entity nor `gamestate`.** An entry built for a player without a shield (20 hulls)
   is served to any later request with the same key, a movement trace included, and the reverse. On the recorded
   sessions the keys never met (the movement and server sizes differ), but a native game must not depend on it.
8. **The engine trusts the game's bones and the model**: a hitbox on a bone the game did not set up, more than 128
   hitboxes, or a table outside the file read out of bounds. `StudioModel::parse` and the hull builder refuse them
   (`Error::Malformed`).

### 4g. Part 2: studio hitboxes [verified, ran]

**Design.** ReGameDLL computes the bones (`Server_GetBlendingInterface`, `dlls/animation.cpp:527`). Its
`SV_StudioSetupBones` reads **private player state**: blending from the player's pitch and yaw, the gait sequence and
the gait yaw (`animation.cpp:1054-1055`, `:1147`, `:1180`; `player.cpp:9193-9233`). So bone setup is game logic and
stays out of `csrs-world`, which asks for bones through a trait, `studio::Bones` (one call per cache miss, with the
engine's arguments: model, frame, sequence, angles with the pitch negated, origin, controllers, blending, bone -1 and
the entity). The engine side is in `csrs-world`:
- `studio::StudioHulls`: `Mod_HullForStudio` with the engine's globals (planes, hitgroups, cache) as one state;
- `studio::Studio`: models, that state and the bone source, owned by the server world and lent to movement queries
  (`PmWorld::studio`), as the engine's globals are shared;
- the server's `SV_HullForStudioModel` with the client blend and sphere test, and the movement hitbox paths.

ReGameDLL keeps its bones behind the C adapter (task 5); a native game implements `Bones` itself.

**The oracle: the game's bones per call.** A new spy module (`crates/csrs-spy/src/ffi_blend.rs`) exports
`Server_GetBlendingInterface`, forwards it to ReGameDLL's and wraps the returned `SV_StudioSetupBones`. While the random
queries run, each call is recorded after the game returns: its arguments, the entity's index and the model's bone
matrices. Chunk `STUDIO_BONES` (`0x56`, `wqr.rs`), written before the query that caused it, in `sv-random.bin` and
`pmove-random.bin`. New recordings (same command as 4b, old folders kept): `wq-{dust2,nuke,oilrig,aztec,airstrip}-s1-bones`,
same query counts. The engine's bones are then the game's, bit for bit, whatever precision ReGameDLL was built with.

**Replay.** `world_parity --session <dir>` runs a session's server stream, then its movement stream, with one shared
`Studio`, in the order the spy asked them, so the cache sees what the engine's saw. The bone source looks up the
recorded matrices by the request's full key (model, every argument by bits, entity). No frame runs during the queries,
so the game's private state is constant and a key fixes the bones. `.mdl` files are read from the game data (`--game`).

**Results** (five maps, every query of both streams, movement coverage streams as before):

| Map | Compared | Different | Deferred | Bone setups: engine / ours |
|---|---:|---:|---:|---:|
| `de_dust2` | 131,498 | **0** | 0 | 3 / 3 |
| `de_nuke` | 87,115 | **0** | 0 | 2 / 2 |
| `as_oilrig` | 70,718 | **0** | 0 | 3 / 3 |
| `de_aztec` | 105,417 | **0** | 0 | 9 / 9 |
| `de_airstrip` | 88,286 | **0** | 0 | 44 / 45 |
| **total** | **483,034** | **0** | **0** | 61 / 62 |

- The 9,740 queries deferred in part 1 are all compared now and all equal. Among the server traces: 1,789 hits on a
  studio entity, 960 of them with a hitgroup.
- **Bone setups in order.** Besides the answers, the tool checks that the engine's bone calls are ours, in order. The
  one extra call on `de_airstrip` is explained: the engine's cache is cleared only at a map change and was warm when the
  session began, so the engine had that key cached and we did not. The check accepts an extra call only for a key the
  engine had not asked for earlier in the session. A sweep of every possible initial cache fill (0-127 hulls) did not
  remove the extra call, which rules out a different clear moment. The spy cannot clear the engine's cache: the
  function is not exported.
- Bone setups are few because of the cache: the bots stand still, so one setup per player and size serves thousands of
  traces.

**Tests.**
- `tests/studio.rs` (11 tests, synthetic model on the minimal map): nearest hitbox and its group; between boxes; boxes
  for sized traces; `STUDIO_TRACE_HITBOX` widening; the cache (hit, pitch negation, cache off); clients with and
  without `sv_clienttrace` and the engine's blend; the sphere quirk (a `SOLID_BBOX` client, and a slide box that is not
  tested); the shield rule; no hitbox left; no bone source;
  movement with `usehull` 2, `PM_STUDIO_BOX`, `PM_STUDIO_IGNORE` and the position test; the model-less physent (4e, 18);
  malformed bones and an out-of-range client sequence.
- **Fuzzing:** `world_query` now also builds a studio model, bones (NaN included, sometimes too few) and studio entities
  (clients too) from the input, runs movement traces and position tests, and feeds the input to `StudioModel::parse`.
  A 600 s run: 3,008,781 inputs, no crash, no timeout; then, after the last code change (`c_int`, 4e item 12), a
  120 s run on the final code that first replays the whole corpus: 615,022 inputs, clean. **Full 600 s on the final
  code** (`628dfb1`, session 18): 2,824,274 inputs, no crash, no timeout, no new artifact. Logs in `private/s4/world/`.
- **wasm32:** `experiments/world-wasm` places eight studio entities with a synthetic three-hitbox model and bones made
  from the request (half clients, half with `STUDIO_TRACE_HITBOX`, half without a shield) and asks movement queries with
  every `usehull`. **Native and wasm32 answers are equal on all 150 maps** (150 distinct digests); 21,453 answers carry a
  hitgroup.
- Workspace tests 301 passed, 1 ignored; Clippy clean (host, i686, fuzz); hygiene clean.

Not part of task 4, though the plan's crate table lists them under `csrs-world`: the adapter from `csrs_pmove::World`
(C `playermove_t`, raw model pointers) to `csrs-world`, and PVS/PAS. Both serve the engine core and belong to task 5.
Both are now placed in task 5's steps (`docs/game-interface.md`, section 14).

**Accepted (session 18):** task 4, with the warm-cache limitation as documented. **Open coverage item:** a player with
a shield (all 21 hitboxes traced) has not been recorded with the bones oracle.

## Task 5a: the native game interface, designed from measurement (D21)

Design document: **`docs/game-interface.md`**, written for architectural review before any interface code. Inputs, all
measured or read on 2026-12-11 [verified]:
- the census and the two call logs (union: 77 of 159 engine slots ever called; 29 of 55 game functions in the call logs,
  plus 5 browser-only ones and the blending interface);
- a nesting analysis of the call logs, which finds that **only `SetAbsBox` and `OnFreeEntPrivateData` are ever
  re-entered, and neither calls the engine** (0 nested calls on both maps);
- the entity lifecycle: the reuse rule, which gives 50 serials on one slot during the map loads; 108 and 100
  create-and-remove calls inside `Spawn`; 96 frees at session end;
- the frame order and the `globalvars_t` channels, from the engine source.

What it proposes, in short:
- **One engine core, generic over where entity fields live:** typed Rust records for native games, C edict memory for
  ReGameDLL. Exactly one authoritative copy either way.
- **Ownership split:** shared fields in the store; slot bookkeeping in the engine; private state in the game; resources,
  simulation and network state in the engine.
- **`EntityId { index, serial }`**, with stale handles checked natively and C pointers left unchecked as in C.
- **No re-entry into a native game.** The two measured re-entries and the bone callback become hook data (an abs-box
  rule, published bone inputs) and a top-level notification.
- **Typed services and events** mapped to the measured slots; globals become parameters.
- **`csrs-gamedll`** translates both ways. **`csrs-game-synth`** proves the interface natively and on wasm32.
- **Crate changes:** `csrs-world` reads entity fields through a view instead of its `Body` copy. The
  `csrs_pmove::World` adapter goes in `csrs-engine` (5b); PVS/PAS goes in `csrs-world`, oracle first (5c).
- Eight decisions (G1-G8) for review.

**Spike** (`experiments/game-interface-spike`, throwaway, std only) [verified, ran]:
- one generic engine core drives a native game and a C-style game (raw pointers, `extern "C"` re-entry) to the same
  state and the same call structure;
- 6 of 6 tests on x86_64 and i686, Clippy clean on both, builds for `wasm32-unknown-unknown`.

Found on the way:
- the C store must be fixed-capacity;
- the borrow checker enforces "no record reference across a game call";
- direct field writes by a C game are invisible until the next read, so the engine may not cache fields.


## Task 5b: the first native slice (D21; decisions G1-G8 approved)

Accepted 5a and approved G1-G8 on 2026-12-11; 5b built the first slice. The rules settled by it (field writes,
timing, handles, the C boundary, S5 coexistence, layering, determinism) are in `docs/game-interface.md`, section 17.
This section has what was built and what was measured, all on 2026-12-11.

### 5b-1. What was built [verified, code]

- **`crates/csrs-game`**: `EntityId`/`ClientId`, the `Record` accessor trait and the flat `NativeRecord` (G2), the
  `EntityStore` trait and `NativeStore` (G1), the `Context` services and the `Game` events, the hook data
  (`AbsBoxRule`, bone inputs), the movement state passed to the game, and `XashRng` (G7).
- **`crates/csrs-engine`** (minimal): slots with serials and the reuse rule, the string pool, precache tables (load
  phase only), `init`, `load_map` (the C entity-lump path), activation and deactivation, the frame
  (`StartFrame`, commands, physics for `NONE`, `NOCLIP`, `TOSS`/`BOUNCE`/`FLY`/`FLYMISSILE`/`BOUNCEMISSILE` and `PUSH`, think,
  touch and impact), player commands (`SV_RunCmd`: msec chop, `CmdStart`, pre-think, movement through the game,
  `FinishPMove`, touch links, impacts, `PostThink`, `CmdEnd`), a call log in the `csrs-calllog` shape, and a state
  hash. `FOLLOW`, `STEP`, `PUSHSTEP` and `COMPOUND` are reported as not implemented (5c). No lag compensation.
- **`csrs-world` refactor** (13, items 1 and 3): entity fields read through the `Entities` view at query time instead
  of the `Body` copy; `trigger_contains` (the brush-trigger test of `SV_TouchLinks`) added.
- **`crates/csrs-pmove-world`** (G5, as its own crate): the `csrs_pmove::World` backend over `csrs_world::PmWorld`,
  and `PlayerMover`, which writes the `SV_SetupPMove` fields into `playermove_t`, runs `PM_Move`, and reads the
  `SV_FinishPMove` fields and touches back. Model and hull pointers are integer tokens, never dereferenced.
- **`crates/csrs-game-synth`**: the test game. Doors (linear and rotating, used on a timer), a counting trigger,
  brushes, point entities, tossed and bouncing crates with the `CWeaponBox` abs-box rule, a missile that kills
  itself on touch (`FL_KILLME`), a timer, a spawner whose children must think in their creation frame, removals in
  `Spawn`, rejected spawns, unknown classes, probes created and removed in `worldspawn`, and a player walking a
  script through `csrs-pmove`. Every lookup goes through serial-checked handles.
- **No `unsafe`** in `csrs-game`, `csrs-engine`, `csrs-game-synth` or `csrs-pmove-world` (`#![forbid(unsafe_code)]`).

### 5b-2. Checks against the C engine [verified, ran]

| Check | Result |
|---|---|
| `world_parity --session` on the five `-bones` recordings, after the `Entities` refactor | 483,034 queries equal, 0 deferred (unchanged from 4g) |
| `experiments/world-wasm`, native against wasm32 | all 150 maps equal |
| Movement corpus through the adapter (`csrs-spy/examples/pm_adapter_replay.rs`): `PM_Move` with every world answer computed by `csrs-world`, not taken from the recording | 21,346 of 21,346 calls exact (state, touch list, callback order) |
| ReGameDLL's map-load decisions replayed through the Rust engine (`csrs-spy/examples/game_load_shape.rs`), `de_dust2` and `de_oilrig` call logs | slot and serial of every lump entity 101/101, key-value counts 101/101, creates inside `Spawn` 48/48 on each map: "shape: equal" |
| `XashRng` against every random number in the call logs (`csrs-spy/examples/rng_oracle.rs`) | 11,061 of 11,061 (`de_dust2`) and 8,044 of 8,044 (`de_oilrig`) game draws and bot seeds reproduced bit for bit, seeded from the capture's clock second |

The RNG oracle had to model the engine's own draws, which the log does not show. The C engine seeds from
`time(NULL)` at its first draw and then draws for itself too: `challenge_salt` (16 at server spawn), one seed per
bot command in `pfnRunPlayerMove` (logged as `CmdStart`'s `seed` only when the command gets that far), and others. The
oracle searches the second (a window around the log's start) and skips unseen draws where the next logged values
demand it. Found: 17 unseen draws before the first logged one; one stretch of 100 (`de_dust2`) or 50 (`de_oilrig`)
while the bots join, of which 78 or 39 fall at bot commands that never reached `CmdStart`; and two single draws.
Every logged value matches; none needed a different algorithm.

### 5b-3. The synthetic game on three targets [verified, ran]

`experiments/synth-run/` (README there): `de_nuke`, one scripted player, 3000 ticks, seed 7.
- **i686 and wasm32 equal to x86_64 on all 3,001 per-tick hashes** (engine state and game state).
- Counts, identical on all three: 211 spawned, 51 removed in `Spawn`, 167 entities at the end, 61 thinks, 18,072
  touches, 34 door moves, 2 engine frees notified, the child thought in its creation frame (1/1), 0 movement errors,
  0 stale handles resolved, 0 world errors, 59 movement sounds.
- Rerun after the last refactor (the `Push` parameters struct in `phys.rs`): same hashes, same counts.

`crates/csrs-game-synth/tests/real_map.rs` (with `GAME_DATA`): 1500 ticks on `de_nuke` pass, 0 world errors, 0 movement
errors, a 2,559-unit player path, 3 crates of which 2 come to rest.

### 5b-4. Interface invariants as tests [verified, ran]

`crates/csrs-game-synth/tests/lifecycle.rs`, 12 tests, on a synthetic map built in memory: load order and slot reuse
as in C; the engine's call log has the C shape for map load; stale handles after reuse and after a map change;
engine frees notified in order at top level; an entity created during a frame thinks in that frame; services never
call the game; rule F1; removing a client or the world is refused; `FL_KILLME` set by the game is freed after the
event and notified; the same scenario on a second store representation (`ChunkedStore`) gives equal hashes; runs
are deterministic and the seed matters; a pusher that cannot move its rider is blocked and moved back.

### 5b-5. The C boundary under Miri [verified, ran]

`experiments/miri/` (README there): Miri in a container with a pinned nightly (`nightly-2026-12-08`: rustc
1.102.0-nightly 0d885462f, miri 0.1.0); the workspace stays on stable 1.100.0. The spike gained 4 boundary tests
(bad pointers, a pointer kept across slot reuse, calls after shutdown, nested callbacks). 10 tests pass in three Miri
modes (Stacked Borrows, strict provenance, Tree Borrows with strict provenance), and natively on x86_64 and i686.

**Miri found undefined behaviour in the 5a spike's adapter** that every native test had missed: the store pointer
published to the trampolines was derived from a shared reference, and a later `&mut` borrow invalidated it. Fixed by
publishing only the raw allocation base and capacity (`Region`). This is now a rule for `csrs-gamedll`
(`docs/game-interface.md` 17.4). Miri checks the Rust model of the C side; it is no substitute for running ReGameDLL.

### 5b-6. Found on the way

1. **The studio cache doc was wrong in one detail**, caught at review: `csrs-game`'s field-write rule claimed the
   cache key held `gamestate`. It does not, in C or in our port (4f item 7). The doc now says so and adds the
   consequence for a native `Bones`.
2. **The testkit maps cannot host physics scenarios that need expanded hulls**: `csrs-bsp`'s testkit builds hulls as
   unexpanded half-spaces, so crates sank 18 units. Pusher blocking is tested with a hull-0 box instead.
3. **A child spawned during a frame can take a lower free slot** than the spawner and so think only in the next
   frame, exactly as in C (the frame walks slots in order). The synthetic game counts both cases; the invariant is
   that one created above the current slot thinks in the same frame.
4. **`%g`** for `angle` → `angles` on load is reproduced (`lump.rs`, unit test `percent_g_matches_c`).

### 5b-7. Build checks

- Workspace tests: 320 passed, 0 failed. The new crates' tests also on i686: 19 passed.
- Clippy with `-D warnings`: host workspace, the i686 crates, the new crates on i686, the fuzz targets, the spike
  (x86_64 and i686) and `synth-run`: clean.
- Fuzz: `world_query` updated for the `Entities` view and extended with `trigger_contains`; 605,574 runs in 120 s,
  clean.
- Hygiene: `scripts/hygiene.sh` on the staged files, clean (see the commit).

## Task 5c: the engine core (D21)

Accepted 5b on 2026-12-11; 5c in committed parts. Part 1 is visibility, oracle first.

### 5c-1. PVS and PAS, oracle first [verified, ran]

**Oracle** (`crates/csrs-spy/src/ffi_visrandom.rs`, format `CSRSVQ01` in `crates/csrs-spy/src/vqr.rs`, file
`vis-random.bin`): `VISRANDOM=<n>[,<seed>] e2e/s05/scenario.sh e2e/s05/scenarios/wq-random.scn <map> <name>`, with the SSE2
engine and the original ReGameDLL, as in 2c. At the director's end the spy records, from the running engine:
- every entity in use with the `headnode`, `num_leafs` and 48 `leafnums` the engine stored at its last link;
- `pfnSetFatPVS`/`pfnSetFatPAS` answers (`visbytes` bytes each) at the centre and a random point of every leaf in a
  cluster (so every PVS and PAS row is reached), at 13 offsets from random node planes (0, ±0.001, ±0.5, ±7.999, ±8,
  ±8.001, ±16: the walk's `d > radius` and `d < -radius` edges), and anywhere in the world's box, solid included;
- `pfnCheckVisibility` for every entity against 16 recorded sets and a null set, with the entity's state after each
  call (the headnode path writes into the edict) and a beam owner's state;
- a probe entity the spy creates and links with `pfnSetSize`/`pfnSetOrigin` at generated boxes: random, huge (past
  48 leafs), with a face exactly on an axial node plane, zero-sized at a plane offset, and `MOVETYPE_FOLLOW`; some are
  `FL_CUSTOMENTITY` beams owned by a client; each link is tested with two `CheckVisibility` calls.
The spy places points with the map as `csrs-bsp` reads it; every answer is the engine's.

**Port** (`crates/csrs-world/src/vis.rs`): `Mod_DecompressPVS`, `Mod_CompressPVS`, `Mod_PointInLeaf`, `Mod_CalcPHS`,
`Mod_FatPVS`, `SV_FindTouchedLeafs` with the leaf part of `SV_LinkEdict`, `pfnCheckVisibility` and
`Mod_HeadnodeVisible`. `SvWorld` holds the map's `Vis` (PAS built only for more than one client slot, as the engine
does); the engine keeps each slot's leaf state (`Slot::leafs`), across frees and map changes, because the engine
allocates its edicts once and clears only `v`. The game reaches it through `Context::fat_set` and
`Context::check_visibility`.

The recordings use `VISRANDOM=2000,1` (500 probes) with 4 client slots, so the engine built the PAS, and
`sv_novis 0`.

**Strict parity** (`crates/csrs-spy/examples/vis_parity.rs`), five maps, 0 differences:

| Map | Fat sets (PVS + PAS) | Entities linked / never linked | `CheckVisibility` 0 / 1 / 2 | Probe links (past 48 leafs, FOLLOW) |
|---|---:|---:|---:|---:|
| `de_dust2` | 8,804 | 52 / 46 | 790 / 1,625 / 251 | 600 (74, 100) |
| `de_nuke` | 11,436 | 135 / 30 | 1,799 / 1,746 / 260 | 600 (62, 100) |
| `as_oilrig` | 9,512 | 57 / 48 | 771 / 1,659 / 355 | 600 (85, 100) |
| `de_aztec` | 7,196 | 208 / 46 | 1,662 / 3,503 / 153 | 600 (48, 100) |
| `de_airstrip` | 12,844 | 357 / 47 | 3,555 / 3,977 / 336 | 600 (64, 100) |
| **total** | **49,792** | **809 / 217** | **22,442** (1,355 by headnode) | **3,000** (333, 500) |

Every fat set is equal byte for byte; every link equal in all 48 slots (including the stale slots past `num_leafs`);
every `CheckVisibility` result equal with the state it left.

**Required behaviour that looks odd (kept, tested):**
1. A link leaves the leaf slots past `num_leafs` as they were; freeing an entity does not clear them; a `FOLLOW` link
   copies all 48 slots of the aiment. The probe runs compare these stale slots too.
2. Past 48 leafs the slots become -1, `num_leafs` 0, and the headnode is the first node the box straddles in
   depth-first order (child 0 first).
3. `CheckVisibility` through the headnode stores the leaf it found in slot `num_leafs` and advances it modulo 48:
   a query with a side effect, so the native service takes the context mutably.
4. A never-linked edict has headnode 0 (the zeroed edict), not -1, so `CheckVisibility` takes the headnode path for
   it and answers visible when cluster 0 is in the set. 217 entities on the five maps were never linked (the world
   never is; `SV_LinkEdict` returns before the leaf code for edict 0).
5. The PAS row of a cluster is its PVS row OR'ed with the PVS rows of the clusters in it: one step, not a closure.
   Both sets use a fat radius of 8, and a plane at exactly 8 sends the walk down one side.

**Legacy engine defect found (not reproduced):** `pfnSetFatPVS(NULL)` and `pfnSetFatPAS(NULL)` crash the engine. The
null check only sets `fullvis`, but `Mod_FatPVS` calls `Mod_PointInLeaf` on the point before it looks at `fullvis`
(`sv_game.c:4223-4236`, `mod_bmodel.c:1207`). Found by the first oracle run (signal 11 in `Mod_PointInLeaf`). Natively
the point is not optional.

**Deviations on invalid data only:** more clusters than `MAX_MAP_LEAFS` (the engine would overrun its static fat
buffers): no visibility; more clusters than leafs (`Mod_CalcPHS` would read past the leaf array): no PAS; a row
running past the visibility data: ends there; a negative or out-of-set cluster: not visible; a node walk that does
not end: `Error::Malformed`.

**Other checks:**
- `csrs-world` unit tests for the codec (round trip, the engine's edge cases) and `CHECKVISBIT`.
- An engine test (`visibility_follows_links_upcasts_beams_and_hides_stale_handles`): links fill the slot state, a
  `FOLLOW` entity copies it, a beam owned by a client is tested as the client, a stale handle is hidden.
- `experiments/world-wasm` extended with the PAS build, fat sets at every cluster centre and random points, and
  random box links with visibility tests; run on **x86_64, i686 and wasm32**: all 150 maps equal on all three.
- The `world_query` fuzz target extended with fat sets, links and visibility tests on hostile maps: 1,349,196 runs in
  300 s, clean.
- `world_parity` after the change: 483,034 queries equal, 0 deferred (unchanged); the synthetic scenario still equal
  on x86_64, i686 and wasm32 (3,001 ticks; its state hash now includes the leaf state).
- The Miri regression case for the 5a aliasing bug is kept (`experiments/game-interface-spike/tests/miri_regression.rs`):
  `experiments/miri/run.sh` requires Miri to report undefined behaviour on it, and it does.

### 5c-2. Time and the server frame [verified, source, measured and tests]

**What the reference does** (`host.c:615-768`, `sv_main.c:247-292` and `675-797`):
- The host loop passes elapsed wall-clock time, scaled by `sys_timescale`, into `host.realtime`. A dedicated server
  runs a frame once `1/(sys_ticrate + 1)` of that has passed since the last frame (`Host_Autosleep`). The frame's
  length is **the host time that actually passed**, clamped to `[0.0001, 0.25]` s (`Host_FilterTime`). The bounds
  are C floats widened to double.
- With `sv_fps 0` (the default), the simulation advances by exactly that length: `sv.frametime = host.frametime`,
  then `SV_Physics`, then `sv.time += sv.frametime`. With `sv_fps` set, an accumulator steps `1/(sv_fps - 0.01)`
  (subtracted in float) as often as it holds, possibly zero times. A frame with no step sends nothing.
- Frame order: `SV_CheckCmdTimes`, `SV_ReadPackets` (client commands), movevars, missing resources, timeouts,
  `SV_RunGameFrame`, `SV_SendClientMessages`, `SV_PrepWorldFrame` (clears `EF_MUZZLEFLASH` and `EF_NOINTERP`).
- **Measured in the reference call logs** (`calllog-dust2-v3`, `calllog-oilrig-v3`, `sys_ticrate 100`): of 1,827
  steps between `StartFrame` calls, 16 are the zero-length settle frames at map load, 1,727 are within 1.5 µs of
  `1/101` s (as precise as `globals->time`, a float, can show), and 84 are later: 33 by more than 50 µs, the
  longest 0.22 s, the first frame after a load. None is shorter than `1/101` s beyond float rounding. So the
  frames are `1/101` s apart, and the timestep is variable but nearly constant on an idle machine. The task 5a plan said a fixed 100 Hz tick "unless measurement says
  otherwise"; measurement says otherwise, so the C rule is kept.

**Port** (`crates/csrs-engine/src/time.rs`, `Engine::server_frame`):
- `HostTimer::poll(now)` takes a wall-clock reading from a `Clock` the host owns and answers whether a frame is
  due, and with what host time and length. `until_next` is for hosts that sleep, such as a browser timer.
- `SimClock` holds the `sv_fps` accumulator. `Engine::server_frame(game, HostFrame, cmds)` runs the C frame order;
  the transport attaches where `SV_ReadPackets` and `SV_SendClientMessages` sit.
- Three clocks are kept apart: the **wall clock** is outside the engine (never read by it); **host time**
  (`Engine::realtime`) is used by transport timing and the command clock; **simulation time** (`Engine::time`)
  advances only by frames.
- The game reads `globals->time` and `->frametime` rounded through `f32`, as C stores them. 5b returned the
  doubles; this is fixed now.

**Checks:**
- 9 unit tests: the launch offset (0.1 s), the `1/101` gate at 1 ms polling, a late host getting one clamped frame
  rather than a burst, `sys_ticrate 0`, `sys_timescale` (frames keep their wall-clock cadence and each is longer),
  `until_next`, and the `sv_fps` step and clamp.
- Feeding exactly `1/101` s per call can land one rounding step short, so C skips that frame; the test shows the
  port does the same.
- 2 engine tests: 0.2 s of 1 ms polling gives 20 frames whose lengths sum to the simulation time, with the game
  seeing float times; `sv_fps 50` steps once every other 10 ms frame; one-frame effect bits are cleared and others
  kept.

### 5c-3. Client commands, checked against a real session [verified, ran]

**Port** (`crates/csrs-engine/src/client.rs`, `Engine::client_move`, the gate in `pmove::run_cmd`):
`SV_ParseClientMove`, `SV_EstablishTimeBase`, `SV_RunCmd`'s speed-hack gate and long-command halving, and
`SV_CheckCmdTimes`. The decision (`plan_move`) and the halving (`split`) are pure functions, so the oracle runs the
production code. The rules are listed at the top of the module. Some are easy to get wrong:
- C stores commands newest first, and seeds are `incoming_sequence - i`.
- A lost packet is made up for by repeating **the previous packet's last command** with seed 0 while more packets
  were lost than backups sent, then by the backups.
- `SV_EstablishTimeBase` assigns, rather than adds, the repeated command's length, so several repeats count once
  in the time base (kept).
- A frozen or paused client's view angles come from the **oldest** new command.
- A long command is halved recursively, and an odd millisecond is lost each time (205 ms runs as eight pieces of
  25 ms).

**Oracle** (`crates/csrs-spy/examples/cmd_replay.rs`):
- The S3 captures hold every WebSocket message between two unmodified browser clients and the original server;
  the spy's movement stream from the same run holds every `PM_Move` the server ran.
- The oracle replays each client's packets through S3's netchan and `clc` decoders, then through `plan_move` and
  `split`. The commands it decides to run must equal the C server's, **in order and byte for byte**, per player.
- Command: `cmd_replay --delta-lst <cstrike/delta.lst> --spy <spy/pmove-v2.bin> <capture.cap>`.

| Capture | `clc_move` packets (after a loss) | Commands equal in order | Of them, pieces of halved commands | Not compared |
|---|---:|---:|---:|---:|
| `cap1` (truncated by its writer; read to the damage) | 2,931 (620) | 7,277 of 7,277 | 5,286 | 32 after the spy stream ends |
| `cap2` (with a level change and rejoin) | 5,704 (1,669) | 14,767 of 14,767 | 10,150 | 2 after the spy stream ends; 2 packets in flight at the level change, which C did not read |

- Every command C ran for these four connections, 22,044 in all, is reproduced in order. This covers
  unspawned packets (ignored), backups, halving, and the time base's sequence seeds.
- Two rules cover what a capture cannot show. A level change inactivates clients at some moment between the
  server's last ordinary packet and its `reconnect`. A client packet recorded in that window is taken whole or not
  at all, whichever C's sequence shows; both such packets were not read. Commands after the spy stream's last one
  are counted, not compared.
- Not covered by these sessions: a pause, `FL_FROZEN` (0 commands with the flag), repeats of the last command
  (losses here were within the backups), and the clock gate. Those are covered by unit and engine tests only.
- Engine test `client_moves_run_with_the_c_rules_for_losses_splits_and_the_clock_window`: a two-packet loss with one
  backup runs the repeat twice (seed 0), then the backup and the new command. A 120 ms command runs as four 30 ms
  pieces. The time base ends at `sv.time + sv.frametime`. A client ahead of the window is refused while its
  `cmdtime` advances. Too many commands drops the client (`ClientDisconnect`).

### 5c-4. The unexplained random draws, investigated [verified, ran; one stretch still open] *(resolved in 6a-1: no draw is unexplained)*

`rng_oracle` has two new options. `--pm <pmove-v2.bin>` places the movement code's own draws (`pmove->RandomLong`
and `RandomFloat` call `COM_RandomLong` directly, so the call log cannot show them; the movement stream records
them) at their `PM_Move`. `--where` lists the functions the log shows around each place with hidden draws.

| Draws the log does not show | `de_dust2` | `as_oilrig` | Explanation |
|---|---:|---:|---|
| Before the first logged draw | 17 | 17 | 16 `challenge_salt` at server spawn (`sv_init.c:953-955`) plus 1 qport at `Netchan_Init` (`net_chan.c:174`; the server runs without `-qport`) [inferred: counts and order fit] |
| Single draws inside a player command | 2 | 2 | **Explained:** the movement code's draws, placed at their `PM_Move` from the movement stream. With them, 11,063 of 11,063 and 8,046 of 8,046 draws reproduce bit for bit [verified] |
| While fake players join (40 frames) | 100 | 50 | 78 / 39 are `pfnRunPlayerMove` seeds (`sv_game.c:3822`) of commands that `SV_RunCmd`'s clock gate refused before `CmdStart`. **22 / 11 are still unexplained: 11 per joining player** *(6a-1: these are refused-command seeds as well; all 50 per bot are)* |

Eliminated for the 11 per player, each checked in the source: `sv_world.c:196` (only under `RANDOM_HULL_NULLIZATION`,
which nothing defines, so not compiled); master heartbeats (`masterlist.c:187`: the server is not `public`, and
`sv_nat` is 0); `SV_NewChaseDir` (`sv_move.c:469,487`: no `pfnMoveToOrigin` call in the logs); netchan setup
(`net_chan.c:254`: fake clients get no netchan, `SV_FakeConnect` `sv_client.c:538-582`); water sound lists
(`sounds.c:111`: no water transitions in the stretch); net fake loss (`net_ws.c:1214`: off). The calls logged in
the stretch (`MessageBegin`/`End`, `AlertMessage`, `FindEntityByString`, `Voice_SetClientListening`, `SetAbsBox`,
`StartFrame`) draw nothing. Next step when the join path is ported: a spy hook on the join (team selection and
spawn) that records the generator's position. Production code skips no draws: the native engine draws only where
C does (movement sounds and water sounds now; the challenge salts, qport and netchan sequence when the connection
layer draws them).

### 5c-5. Transport, connection slots and a scripted client [verified, tests; challenge checked against source and RFC 1321 only]

**What was built** (`crates/csrs-engine/src/net.rs`):
- `Transport`: `recv() -> Option<(Peer, Vec<u8>)>` and `send(Peer, Vec<u8>)`, nothing else. A `Peer` is an opaque
  id plus the four address bytes the challenge hashes. `MemoryTransport` is two queues. The engine never names
  a socket; a WebSocket or UDP backend lives in a host crate and turns its frames into datagrams (one binary
  WebSocket message is one datagram, as `net_ws.c` frames them; inherited from S3, `docs/protocol.md`).
- Challenges as `SV_GetChallenge` computes them (`sv_client.c:75-120`): MD5 over the address, the 16 salts and the
  5 s window number (`CHALLENGE_WINDOW_SECONDS`, `sv_client.c:24`); `connect` accepts this window and the one before
  (`SV_ValidateChallenge`). MD5 is written out in the module (RFC 1321 test vectors pass) to keep the engine's
  dependency tree free of outside crates.
- The salts are drawn at each map load from the engine's generator, after `spawncount++`, as `SV_SpawnServer` does
  (`sv_init.c:950-955`). A connected client's netchan draws its initial `outgoing_sequence` from the same generator
  (`net_chan.c:254`) through `EngineRng`, an adapter from `XashRng` to `csrs_netchan::random::RandomLong`. These are
  real draws at their C sites: three of 5c-4's "draws the log does not show" now come from the code that makes
  them, and no draw is skipped anywhere.
- `NetServer::frame` runs `Host_ServerFrame` with the network in it: the engine's frame start (time, `sv_fps`,
  `SV_CheckCmdTimes`), every waiting datagram (out of band, or through the client's netchan and the `clc`
  decoder), `SV_CheckTimeouts`, the game frame, then one datagram per connection, then `SV_PrepWorldFrame`. To make
  this possible, `Engine::server_frame` is split into `frame_begin`, `frame_simulate` and `frame_end`, and the
  existing callers go through the same three.
- Admission reuses S3's decisions unchanged (`csrs_signon::server::on_oob` and `admit`, with a `Policy` that
  checks challenges and reports the slot placement). The game's `ClientConnect` may still refuse, answered with
  the engine's three-message rejection. The connect path is split as C splits it: `client_connect` at `connect`,
  `put_in_server` at `spawn` (edict cleared, clocks reset, `ClientPutInServer`, `svc_signonnum 1`), and `begin` at
  `begin` (the command clock restarts, and this fork's `PlayerPreThink` runs once, `sv_client.c:2175-2193`).
  `Engine::connect` keeps both first steps for fake clients and tests.
- String commands go through S3's sign-on machine (`csrs_signon::server::Slot`). Commands that are not the engine's
  go to the new `Game::client_command` (`ClientCommand`). `clc_move` is decoded with the `delta.lst` tables, its
  checksum checked with `CRC32_BlockSequence` over whole bytes (`MSG_GetRealBytesRead` is unpadded), and it then
  goes to `Engine::client_move` from 5c-3.
- `SV_CheckTimeouts` (`sv_main.c:508-560`): a spawned client silent for 65 s of host time, or a connecting one past
  60 s since both connect and last packet, is dropped. A dropped slot stays a zombie until the next check.

**Check**: `crates/csrs-game-synth/tests/net.rs`. A scripted client built only from S3's client-side code (sign-on
machine, client netchan, `svc` decoder) connects over the memory transport, gets a challenge, and signs on with
`new`, `sendres 1`, `spawn 1`, `begin`. It then sends one `clc_move` per frame. Every move it sends runs once, in
order, as a `CmdStart` in the game, and the server drops no packet. Host time comes from a `ManualClock`, so the
test is deterministic. It passes on x86_64 and i686.

**Found on the way**: my first test client padded the `clc_move` checksum to the end of the last partial byte, and
the server rejected every move. The C client and server both stop at the last whole byte (`cl_main.c:971-1001`).
The server was right; the test client was fixed.

**What this was not yet** (when part 5 was committed; done since in 5c-8 to 5c-11): the server sent a real
`svc_serverdata` but an empty resource list, and no delta descriptions, user messages, baselines, consistency list or
per-frame snapshot, so the unmodified browser client could not join. Still open: the challenge is checked against the source and the MD5 vectors but not
against a C server's answer: a real server seeds its generator from the clock, so its salts cannot be reproduced
from a capture. It remains open for M2.

**Unsafe code**: the engine now depends on the S3 crates `csrs-netchan`, `csrs-msg`, `csrs-signon`, `csrs-delta`,
`csrs-bitio` and `csrs-lzss`. None had `unsafe` code; each now has `#![forbid(unsafe_code)]`, so the whole
dependency tree of `csrs-engine` forbids it by construction. `cargo tree` still shows no `csrs-abi` [verified].

Fuzzing (added with this part): `fuzz/fuzz_targets/net_server.rs` connects one honest client first (the target
asserts that the handshake connected), then feeds raw datagrams from the client's address and from strangers,
arbitrary payloads inside the client's own netchan (unreliable and reliable), and clock jumps that cross challenge
windows and timeouts. Invariants: no panic, at most 64 datagrams out per frame, and the state hash is computable
after every frame. 104,212 runs in 601 s, no failure [verified, ran]. It is slow per run (each run loads a map), so
the count is low next to the decoder targets.

### 5c-6. The remaining move types: FOLLOW, COMPOUND, STEP, PUSHSTEP [verified: FOLLOW against the C engine; the others source-ported and tested against the C rules]

`csrs-engine/src/phys.rs` now runs every move type `SV_Physics_Entity` dispatches (`sv_phys.c:1692-1750`); `WALK`
and unknown values get C's "bad movetype" message.

| Move type | C | Rust | Checked how |
|---|---|---|---|
| `FOLLOW` | `SV_Physics_Follow`, `sv_phys.c:1197-1216` | think; origin = parent origin + `v_angle`; angles = parent angles; relink with touches; a parent that is gone sets `MOVETYPE_NONE` | **Against the C engine**: `csrs-spy/examples/follow_oracle.rs` reads every relink the call log records (`SetAbsBox`, with the origin) and checks each `weapon_*` relink against its player's latest relink: **5,270 of 5,270 bit for bit** (`de_dust2` 3,614, `as_oilrig` 1,656; ReGameDLL attaches carried weapons with `MOVETYPE_FOLLOW`), and no weapon switched players. Plus a unit test with a non-zero `v_angle` offset and a removed parent |
| `COMPOUND` | `SV_Physics_Compound`, `sv_phys.c:1225-1295` | glue to a `PUSH`/`PUSHSTEP` parent: the first frame only remembers the parent (`ltime` 0); later frames carry the child by the parent's motion (old frame inverted, new one applied), with Quake's pitch inversion unless `ENGINE_COMPENSATE_QUAKE_BUG` | unit test: a translation carries the child exactly; a quarter turn about the parent puts a child 16 units along +x at 16 units along +y with yaw 90. No recording uses it (Xash extension) |
| `STEP`, `PUSHSTEP` | `SV_Physics_Step`, `sv_phys.c:1555-1680`, with `SV_WaterMove` (`sv_move.c:106-200`), `SV_CheckBottom` (`sv_move.c:34-104`), `SV_FlyMove` (`sv_phys.c:567-701`), `SV_CheckMover`, `SV_Submerged`, `SV_RecursiveWaterLevel` | ported whole: water clocks and drag, gravity unless on ground, flying or swimming, buoyancy for `FL_FLOAT`, friction on the ground (or half on a moving platform), the four-plane slide, the corner probes, the retouch path | unit tests: one frame of free fall (z 49.92, vz -8); grounded by the corner probes up to 1 unit above the floor with the velocity kept (C does this); rest 1/32 above the floor (`DIST_EPSILON`); friction 100 to 96 and `friction` reset to 1; a stepping entity lands on a `PUSHSTEP` one and takes it as ground. No recording contains either type (the spawned-entity census of both call logs has only `NONE`, `PUSH` and `NOCLIP`) |

Added for these: five record fields (`oldorigin`, `air_finished`, `pain_finished`, `dmgtime`, `radsuit_finished`),
`matrix_concat` and `matrix_to_entity` in `csrs-world::math` (`public/matrixlib.c:262-276`, `:379-400`, the latter
in double where C promotes), the `EntityWaterEnter`/`Exit` sound list (`pl_wade1-4`, one draw, `CHAN_BODY`), and
`Features::compensate_quake_bug`.

**Three targets**: the synthetic game now also creates a stepping monster, a pushable and a carried weapon
(`FOLLOW`). `experiments/synth-run` (3,000 ticks, 170 entities): i686 and wasm32 equal to x86_64 on every tick hash.
The move-type tests pass on i686.

**Deviation by design**: `FOLLOW` and `COMPOUND` reach the parent through a handle. C keeps a raw pointer, so after
the parent is freed and its slot reused, C follows the new occupant; here the stale handle does not resolve and the
entity becomes `MOVETYPE_NONE`, as C does for a freed parent. The 5,270 oracle relinks contain no such case.

**Found on the way** [verified, source]: the engine treats a clip hull whose head node is the **last** clip node of
the lump as empty (`firstclipnode >= lastclipnode`, `pm_trace.c:217-223`). The port keeps the check. A compiler
writes the world's nodes first, so real maps are not affected, but my first test map put its hull-1 node last and
every box fell through the floor. The testkit's plain map also gives every hull the unexpanded floor plane, so the
falling tests use their own map with the hull-1 plane at z = 36.

**Still open**: STEP and PUSHSTEP against the C engine. ReGameDLL's hostages use a stepping move type [recalled, not
checked in this session]. The natural oracle is task 6: ReGameDLL running on the Rust engine through `csrs-gamedll`,
its relinks compared with a C run of the same scenario on a `cs_` map.

### 5c-7. Toward continuous movement: a chain without restoring recorded state [verified, ran]

Until now every movement check started each `PM_Move` from the recorded state. `pm_adapter_replay --chain` gives
each player an edict (`NativeRecord`) that is filled from the recording **once**, at the player's first command,
and never again. After each `PM_Move`, Rust's result goes into the edict through the engine's own `SV_FinishPMove`
rules; before the next command, `SV_RunCmd`'s view-angle write (`sv_pmove.c:935`) and the engine's own
`SV_SetupPMove` rules (`sv_pmove.c:515-590`) rebuild the input from it. For that, `csrs-engine` exposes the two
field rules as `pmove::setup_from_record` and `pmove::finish_to_record`, which the engine itself now calls. The
synthetic run's hashes and `player_bits` are unchanged by the split. Where the rebuilt input differs from the
recorded one, something outside the movement code changed the player between the commands. That value is taken from
the recording and counted by field. The per-command clock (5c-3 checked it), the command itself, the entity lists and
the shared struct's leftovers stay recorded inputs.

| Stream | Commands chained | Exact | Needed an edit from outside movement | Edited fields (count) |
|---|---:|---:|---:|---|
| `sse2full-cov-basics` (`de_dust2`, bots) | 12,134 | 12,134 | 10,965 | angles 10,937, dead 482, effects 31, origin 24, velocity 12, others ≤ 4 |
| `sse2full-cov-ladders` (`de_nuke`, bots) | 2,118 | 2,118 | 2,104 | angles 2,103, origin 5, others 1 |
| `sse2full-cov-oilrig` (`as_oilrig`, bots) | 3,166 | 3,166 | 3,165 | angles 3,165, origin 108, flags 5, velocity 3, others 1 |
| `sse2full-cov-shallow-water` (`de_aztec`, bots) | 3,919 | 3,919 | 3,919 | angles 3,919, flags 12, origin 6, others 1 |
| S3 cap1 (`de_dust2`, a human in the browser) | 7,275 | 5,570 | **418 (5.7 %)** | dead 152, velocity 124, punchangle 63, origin 59, effects 48, angles 18, clientmaxspeed 18, flags 7, deadflag 6, movetype 6, iuser1-3, view_ofs 4 |
| S3 cap2 (`de_dust2`, a human) | 14,765 | 13,325 | **311 (2.1 %)** | dead 111, punchangle 74, velocity 59, effects 43, origin 34, angles 26, clientmaxspeed 25, flags 11, … |

What it shows:
- **The movement state runs in Rust alone.** On the strict SSE2 corpus all 21,337 chained commands are bit for bit
  exact, each started from Rust's previous output carried through the engine's edict rules.
- **For a human player, 94 to 98 % of commands need nothing from outside movement.** The rest are the game's doing,
  and each field names a subsystem a continuous server must run [inferred from the field and the game's role, not
  traced call by call]: `dead`/`deadflag` (health, death), `punchangle` (weapon recoil), `velocity` (knockback and
  the hit slowdown), `origin`/`angles` with `fixangle` (respawn and teleports), `clientmaxspeed` (weapon speed),
  `effects`, `iuser1-3` (spectator modes), `movetype` (death and spectating).
- **Bots differ**: the game edits their `angles` before almost every command, because the bot code writes `v_angle`
  itself while the command carries a zero pitch (seen in the values, for example a recorded pitch of -348.72 against
  the command's 0) [verified for the values; the bot source not read in this session].
- **The S3 captures are not a bit-exact oracle for movement**: they were recorded with the x87 movement library, so
  about 20 % of calls differ from the SSE2 Rust code by one ulp in `forward` even per call. The chain adds no
  difference beyond those (5,570 chained exact of the 5,573 exact per call; the other 3 are the unchained first
  commands).

Found on the way: the adapter replay needs `--game` to point at the game-data root, not at `cstrike/`. With
`cstrike/`, `PM_Init` finds no `sound/materials.txt`, every texture type falls back to concrete, and 50 of the
21,346 corpus calls differ in `chtexturetype`. With the root, 21,346 of 21,346 are exact again, as in 5b.

The next step toward a continuous server, outside this part: let the Rust engine itself run the commands
(`Engine::client_move`) with the edits above applied as game events, and take the entity lists from the engine's
own world, which needs the game's entities (task 6, ReGameDLL through `csrs-gamedll`).

### 5c-8. The sign-on payload [verified: reference comparison against two C captures, tests]

**Three representations, kept apart** (the user's requirement). The engine's records are authoritative and full
precision. At send time the game's network events turn them into native values (`csrs_game::net`: `EntityState`,
`ClientData`, `WeaponData`, all `f32`/`i32`, no wire types). `csrs-engine/src/wire.rs` copies those, member by
member and without rounding, into the byte images `csrs-delta` encodes (laid out as `entity_state_t` and friends,
because `delta.lst` addresses members by offset). Quantization happens only when `csrs-delta` writes a field's bits,
and nothing is read back into the simulation. The game's network events get a read-only context (`NetCx`, through
the new `Query` supertrait of `Context`), so the send phase cannot change the world.

**What was built** (all in `csrs-engine`, `#![forbid(unsafe_code)]`, ported from the C files named in each module):

| Module | C | What it does |
|---|---|---|
| `cvar.rs` | `sv_main.c:20-170`, `cvar.c` | The engine's cvars with C defaults and flags, plus the game's (`CVarRegister`). Movement cvars carry `FCVAR_MOVEVARS`: a change sends a movevars delta next frame (`SV_UpdateMovevars`). The server info string is written only by `FCVAR_USERINFO` cvars, a quirk of the dedicated server that the comparison below confirmed. |
| `info.rs` | `infostring.c:240-460` | The info-string writers the server needs. Reading reuses S3's `csrs_netchan::info`. |
| `msg.rs` | `sv_game.c:350-460` and the `pfnWrite*` functions | User-message registry (the first is 60), the C writers' encodings, light styles, sounds, and `SV_Multicast` routing to the per-client `reliable`/`datagram` buffers and the server's `signon`, `reliable_datagram` and `datagram`. An unspawned client gets only the engine's reliable messages. |
| `signon.rs` | `sv_client.c` (`SV_ConnectClient`, `SV_New_f`, `SV_SendServerdata`, `SV_SendRes_f`, `SV_PutClientInServer`, `SV_UserinfoChanged`, `SV_FullClientUpdate`), `sv_custom.c:544-566`, `sv_init.c:376-430` | Per-client network state and userinfo (name, rate, `cl_updaterate`, `cl_lw`, `cl_lc`), and the payloads of `new` (banner, `svc_serverdata`, the 240 delta descriptions, full movevars, user messages, light styles, `fullserverinfo`, other players), `sendres` (request, list with generic files from the map's `.res`, `reslist.txt` and the WADs the map uses, sizes and fatal flags, then the consistency list) and `spawn` (the signon buffer, `svc_setview`, `svc_signonnum 1`). At activation: `svc_voiceinit` and the baselines from the game's `baseline` event, in C's order. |
| `consistency.rs` | `sv_custom.c:82-280`, `pfnForceUnmodified` | The game's forced files, marked after the resource list, the index list sent, and the client's answer checked (MD5 prefix, or studio bounds inside the game's box). MD5 (RFC 1321) now lives in `csrs-msg`, shared by the engine and the probe. |

**A fidelity fix found by reading the source:** the game's `ClientConnect` runs at `new`, after the server data is
written (`sv_client.c:1576`), and not at `connect` as 5c-5 had it. Also fixed while porting: `svc_serverdata` sends
the bare map name, the world's `message` as the title and `host.features`, and its hull sizes interleave min and max
per axis.

**Reference comparison** (`crates/csrs-host/examples/signon_compare.rs`). The C side is each S3 capture's first
sign-on (unmodified engine plus ReGameDLL serving the browser client, `private/s3/cap1`, `cap2`), decoded with S3's
reader. The Rust side is the Rust engine on the same map with a **mimic game**. That game repeats only what the game
library did during load, as read from the capture: the same user messages, light styles, precaches in order with
their flags, forced files, hull sizes and movement cvars. Everything else is the engine's own work. A headless probe
joins over memory, and the messages are compared as decoded.

| Run | Differences | What they were |
|---|---:|---|
| first | 17 | 14 light-style clocks (C sends each style's running time; Rust sent 0); `max_edicts` (the C server image's `server/defaults/cstrike/gameinfo.txt` sets 2048; Rust used a fixed 1365); `max_models` (the field is `MAX_MODELS`, 4096); hull 3 (the game's `GetHullBounds`, not the engine default); `fullserverinfo` (the game registers one `FCVAR_USERINFO` cvar); a missing `svc_setview` (the game calls `SetView` in `ClientPutInServer`); the consistency list |
| after fixes | 3, then 1 | the consistency list (built from the game's `ForceUnmodified` calls: `consistency.rs`) |
| **final** (re-run on the final code) | **0** on both captures | 445 C messages each: 240 delta tables, 84 user-message registrations, 14 light styles (clocks advanced on both sides), the 547-entry resource list with consistency, server data, both movevars, voice init, `setview` twice, `signonnum`, `stufftext`, all equal. Message order equal. Not compared: the baselines (the game's entities) and other players' userinfo. The game's 94 user messages are not engine output. |

What it means: every byte of sign-on the **engine** produces matches the C engine's on these two sessions. The
baselines and user messages are the game's job, and the real game is task 6.

The fixes found here:
- the engine runs `SV_RunLightStyles`, gets hull sizes from the game, has the `Context::set_view` service, and
  supports `ForceUnmodified` with a consistency check;
- the host reads `max_edicts` as the engine does (`max_edicts` in `gameinfo.txt`, else `edicts` in `liblist.gam`;
  `csrs-host/src/files.rs`, overridable with `--max-edicts`). The comparison configures the Rust engine with the
  capture's value, because it is the C server's configuration, not engine logic.

**Tests**: `crates/csrs-game-synth/tests/consistency.rs` (an honest answer is accepted; a changed file is refused
with the game's message; no list with `mp_consistency 0`), and unit tests in `signon.rs`, `msg.rs`, `wire.rs` and
`cvar.rs`.

### 5c-9. Snapshots, acknowledged history, ordering [verified: tests and a strict decode of the browser's capture]

`csrs-engine/src/snapshot.rs` ports `SV_SendClientDatagram` and its callees (`sv_frame.c`):
- **Frame ring and delta selection.** Each client keeps `SV_UPDATE_BACKUP` (64) frames, indexed by the outgoing
  sequence. A frame holds the client data, weapon data and entity byte images the client was sent. The client's
  `clc_delta` sets the frame to delta from. If there is no acknowledgment, or the acknowledged frame's
  `first_entity` has left the shared entity window (`sv_frame.c:244-252`), the snapshot goes out whole.
- **One snapshot**: `svc_time`; `svc_choke` after choked packets; `svc_setangle`/`svc_addangle` for `fixangle`;
  `svc_clientdata` from the game's `client_data` event (weapon data for `cl_lw` clients); packet entities from the
  game's `setup_visibility` and `add_to_full_pack` over the PVS/PAS of 5c-1 (at most 2047, sorted by number), using
  S3's writers (`csrs_delta::snapshot`: `emit_packet_entities`, `find_best_baseline`, `write_clientdata`); pings when
  the client holds the score key; then the client's unreliable buffer if it fits (dropped otherwise, as in C).
- **Ordering and delivery** (`net.rs`, `SV_SendClientMessages`): before the netchan writes anything of its own, the
  engine's pending reliable bits for a client are moved into it, in the order the engine wrote them. They are
  appended when they fit and fragmented when they do not. A sign-on payload goes after the pending reliable data.
  Rate limiting (`Netchan_CanPacket` and `cleartime`, which S3's `csrs-netchan` leaves out) and the `cl_updaterate`
  interval are in the engine's network layer. Overflowing the reliable stream drops the client, as in C.
- **Reuse of S3**, not duplication: the netchan (`create_fragments`, `transmit`), the sign-on machine and admission
  (`csrs-signon`), the `svc`/`clc` codecs (`csrs-msg`), the delta codec and snapshot writers (`csrs-delta`).

**Checks**:
- `tests/net_probe.rs`: the headless probe (below) joins the synthetic game over memory. It acknowledges every frame
  it decodes, so the server must delta against the frame the client really has; the probe's decoder refuses
  anything else. On fresh frames the decoded origins match the server's records within the wire's precision. It also
  checks the 14 light styles and the single `svc_setangle`.
- The browser run's capture (5c-11), decoded strictly with S3's `verify_capture`: every message read to its end
  and re-encoded bit for bit, "mismatches: none".

### 5c-10. Hosts outside the core: WebSocket, a native server, a headless client [verified: tests and live runs]

The engine core still opens no socket and reads no file. Everything host-side is in separate crates:
- **`csrs-ws`** (no outside crates): RFC 6455 framing and the upgrade handshake, with SHA-1 and base64 written out
  (RFC 3174, 4648 and 6455 test vectors pass). S3's frame parser moved here from `csrs-capture`, which re-exports it.
  It follows the C listener (`net_websocket.c:117-206`, inherited from S3): path `/ws`, binary messages only, one
  message per datagram, at least 4 bytes, `GET /healthz` answers 200, a closed socket drops the client.
- **`csrs-host`**: `DirResources` (game files searched `cstrike` then `valve`), the `WsTransport`, a monotonic clock
  feeding 5c-2's `HostTimer`, and the binaries `csrs-server` and `csrs-probe`.
- **`csrs-probe`**: a headless client built only from S3's client-side code. It sends `clc_move` with the
  whole-byte checksum and `clc_delta` with the last frame it decoded, and it can answer a consistency list with real
  file hashes. It is transport-free; the fuzz target and the tests drive it over memory.

**Game-data root validation** (requested). Before anything loads, `csrs-host` and the spy's `pm_adapter_replay`
check that the root holds `cstrike/` and `valve/`, and that `sound/materials.txt` resolves
(`csrs_engine::validate_game_data`). Checked by running:
- `pm_adapter_replay --game <root>/cstrike` stops with "this looks like a game folder: give its parent" (exit 2);
- a root holding only empty `cstrike/` and `valve/` stops with "sound/materials.txt not found" (exit 2);
- the correct root: the movement corpus is 21,346 of 21,346 exact, as before.

This closes the 5c-7 trap, where a wrong root silently gave 50 differences in `chtexturetype`.

**First live run** (Rust server and probe in containers on an internal network, over WebSocket): the probe became
active in 0.14 s; 744 delta frames, 0 read errors; the player moved. It found that the synthetic game precached only
one footstep sound ("not precached" from `SV_StartSound`). The game now precaches all 47 sounds the movement code
can play, the list S1's thin game uses.

### 5c-11. The unmodified browser client joins the synthetic Rust game [verified, ran]

`e2e/s4/browser.sh` runs `csrs-server` (synthetic game, `de_dust2`), the S3 `csrs-capture` proxy and the stage's
asset server, then **one** headless Chromium. The browser is memory-capped and watched, as `docs/headless-browser-memory.md`
requires. The client is the unmodified browser client from the stage, driven by the A0 harness. No ReGameDLL and
no C code is involved on the server side. Results stay in `private/s4/net/<run>/`.

| Run | What it showed |
|---|---|
| demo1 | Joined, playable at 9.5 s. The capture decodes strictly (213 `svc_time`/client data, 211 delta frames, 240 delta tables, the resource list; mismatches none). The page then stalled at a screenshot and was OOM-killed: the known headless issue, not the server. |
| diag1 (idle) | A clean visit with about 23 client and about 17 server datagrams per second and no console errors. **Found:** the map was dark (the synthetic game set no light styles) and the view faced a wall (no `fixangle` at spawn). Both were the game's job: the synthetic game now sets the 14 standard styles and `fixangle` at `ClientPutInServer`. |
| demo2, demo3 | Lit map, correct view. **Found:** key holds in headless Chromium stretch 3-8× and only part reaches the game. The walk now uses console commands (`+forward` … `-forward`), which hold until released. |
| demo4-7 | Commands arrived on schedule (forward 250 for 3 s, and so on), but the authoritative player moved about 40 units and then froze, healthy and with the command clock in order. Traced to a movement-trace bug (5c-12). |
| **demo8** (final code) | Playable at 9.5 s, 591 asset files loaded. The server's per-second origins show the walk: forward (then along a wall, from the velocity), right, back, then the W key: about 2,100 units of path between the once-a-second samples. Screenshots before and after differ. The capture (1,259 records): 2 full and 518 delta packet-entity frames, 520 `svc_time`/client data, 585 `clc_move`, 14 light styles, 1 `setangle`, 280 entity updates; all decoded strictly, "mismatches: none". Server datagrams stayed steady at 88-103 per 5 s while the client was in the game. |

So the unmodified client joins, enters the map, gets a continuous stream of snapshots with entity updates, and
moves through the native game interface (`Game::player_move`, the synthetic game's mover on the shared movement code).

Two statistics from the decode are measured, not required (S3 reports the same two for the C server):
- for entities in two consecutive frames, the verifier's own choice of changed fields equalled the Rust server's in
  9,330 cases and was a strict subset in 40 (the server sent a field more; the verifier never wanted one the server
  left out);
- 292 of 520 frames re-encode to the same bits from reconstructed values: values do not survive a round trip, as S3
  found on the C server, which is why the server keeps full precision and quantizes only on the wire.

### 5c-12. Found by the browser: a movement-trace bug from task 4 [verified: C source, reproduction, oracles]

**Symptom** (demo4-7): the player froze after about 40 units. Health, flags and the command clock were all fine.

**Reproduction**: `crates/csrs-game-synth/tests/dust2_walk.rs` (needs `GAME_DATA`). It runs the engine and the
synthetic game on `de_dust2`, with the models loaded, and walks from the spawn. Every command pattern froze at the
same spot, overlapping the synthetic `PUSHSTEP` crate by about one unit. From the next command on, the stuck check
saw the player inside the crate and refused every move.

**Cause**: the crate is `SOLID_BBOX` with a studio model lacking `STUDIO_TRACE_HITBOX`, so its physent has neither
a brush nor a studio model. `csrs-world`'s `PM_PlayerTrace` skipped such physents, while `PM_TestPlayerPosition`
tested them as boxes. The player walked into the box, and the next position test found them stuck. C traces the
box (`pm_trace.c:396-401`). Task 4 part 1 had this right. Part 2 "fixed" it to the skip, citing lines that contain
no skip (4e item 18, now withdrawn). The C file is unchanged since its first commit, and the copies on disk are
identical.

**Why nothing caught it**: no recording has such a physent (C players are slide boxes, and CS's bounding-box
entities do not reach movement), so `world_parity` and the movement corpus could not tell. The synthetic tests
load no `.mdl` files, and the engine leaves out a physent whose model is not loaded, so the crate was never solid
there. `dust2_walk` loads the models.

**Fix**: one branch in `crates/csrs-world/src/pm.rs` (the box, at the entity's origin). The crate test
`a_physent_without_any_model_is_a_box_to_traces_and_position_tests` now asserts the hit. `dust2_walk` checks that
the player never ends a frame inside a crate, steps onto it (z −76, the crate top plus the hull) and gets past it,
with one command per frame and with the browser's three per 50 ms. **With the old line restored, it fails** (70 frames
inside a crate).

**Re-checked after the fix**:
- `world_parity --session`: 483,034 queries, 0 different, 0 deferred, unchanged on all five maps;
- the movement corpus on i686: 21,346 of 21,346 per call, and 21,337 of 21,337 chained;
- the synthetic game on three targets: identical per-tick hashes, and the summary is unchanged by the fix (no
  physent of that kind meets the scripted player there);
- the browser walk (demo8, above).

**A divergence noted, not changed**: the engine passes the simulation time as the movement code's
`Sys_FloatTime`, where C passes real time. Only the stuck check's 0.1 s rate limit reads it. This is inferred to be
harmless, but it is not measured; it is left for M2's timing work.

### 5c-13. Checks [verified, ran]

- Workspace tests: 373 passed, 0 failed, 1 ignored (`dust2_walk` skips without `GAME_DATA`; it passed with it).
  Tests of the touched crates on i686: 225 passed. `wasm32-unknown-unknown`
  builds of the engine, game, world, protocol, probe and WebSocket crates (14 crates, `scripts/wasm-check.sh`).
- `experiments/synth-run`: x86_64, i686 and wasm32 equal on all 3,001 tick hashes. The summary now also prints the
  child-order violations (0). Its README had been stale since part 6 and is updated (counts unchanged by parts 8-12).
- Sign-on comparison: 0 differences on `cap1` and `cap2` (5c-8). `world_parity` and the movement corpus as in 5c-12.
- Clippy clean: host, i686, fuzz and `experiments/synth-run`.
- Fuzz `net_server` on the final code: 28,500 runs in 682 s (two forks, capped at 4 GB), 0 crashes, OOMs or timeouts;
  corpus 1,091 (`private/s4/fuzz-net-server-final.log`). Far fewer runs than 5c-5's 104,212 in 601 s, because each input
  now does the whole sign-on with the headless probe (delta tables, resource list, baselines) before its own datagrams.
  The target (rewritten for this part) then mixes stranger and client datagrams, arbitrary bytes inside the client's
  netchan (reaching `clc_move`/`clc_delta`, the frame history, consistency answers and `setinfo`), honest frames and
  clock jumps. Invariants: no panic, bounded output per frame, a computable state hash, and server datagrams the
  probe's netchan handles without panicking.
- **A flaky test fixed**: `csrs-capture`'s proxy test assumed the two directions' records arrive in a fixed order.
  Each direction is pumped by its own thread, which forwards before it records, so only the order within a
  direction is fixed. The test now checks per direction. The race dates from S3 task 1 and showed once here.
- `scripts/fuzz.sh` takes `FUZZ_MEM` (a docker memory cap). This session's first fuzz attempt (four forks beside
  an i686 build) ended in a WSL VM restart; the inferred cause is the Windows host's commit limit. Heavy jobs now run
  one at a time and capped.

### 5c-14. Open after task 5c (for review)

- Retained as the user asked: the 11 unexplained random draws per joining fake player (5c-4), and the move types no
  recording contains (5c-6).
- Same-bounds consistency checks need `Mod_GetStudioBounds` (animation): reported and left unchecked, where C would
  stop with an error. The challenge is checked against the source only (5c-5).
- The sign-on was compared against C captures with a mimic game; the 5c plan also mentioned a C-engine-plus-thin
  oracle for whole frames. Frames are covered instead by the strict capture decode and the probe test, not by a
  C-side frame comparison. Task 6 (ReGameDLL through `csrs-gamedll`) makes the frame comparison possible against the
  same game.
- The synthetic game does not check that a spawn spot is free (neither does C's engine; the game does that).
- No weapon data (the synthetic game predicts no weapons) and no Counter-Strike rules: those are task 6 onward.

---

## Task 6, checkpoint 6a: investigations on the reference engine

*Plan: `docs/game-interface.md` §19. Run 2026-12-12. Captures, traces and recordings stay in `private/` and
`e2e/s05/out/` (gitignored); this section gives counts, names and times only.*

### 6a-1. The random generator, observed directly [verified, ran]

**Instrument.** `refs/patches/engine-rngtrace.patch` on the SSE2 reference engine (`refs/README.md`, instrumented
variants) writes one line per generator call: caller, arguments, result, rejection-loop steps, refills, state
before and after, table hash. `crates/csrs-spy/src/rngtrace.rs` reads it and replays every call on `XashRng`;
`crates/csrs-spy/examples/rng_trace.rs` also joins it with the spy's call log and movement stream.

**Bot sessions** (the spy's director adds two fake players through ReGameDLL's own path):

| Session | Calls | Results and states equal | Game draws (log) | Bot command seeds | of which reached `CmdStart` |
|---|---:|---|---:|---:|---:|
| `rng-dust2-bots-v3cond` | 11,180 | all | 9,629 | 1,532 | 1,432 |
| `rng-oilrig-bots-v3cond` | 8,114 | all | 7,229 | 866 | 816 |
| `rng-dust2-bots` | 11,206 | all | 9,650 | 1,536 | 1,436 |

The other calls are the engine's 17 at start (below) and the movement code's own draws, which equal the movement
stream's one for one. Every `spy.RunPlayerMove` in the call log matches one `pfnRunPlayerMove` seed in the trace, in
the same order.

**What the "11 unexplained draws per joining bot" were.** Seeds of bot commands the engine refused. `pfnRunPlayerMove`
(`sv_game.c:3795-3829`) draws the command's seed (`COM_RandomLong(0, 0x7fffffff)`, `:3822`) *before* `SV_RunCmd`,
whose clock gate (`sv_pmove.c:884-907`) can refuse the command without reaching `CmdStart` (and without a warning for
a fake client, `:893`). The gate closes once per bot at the start: `SV_FakeConnect` zeroes the client
(`sv_client.c:538-583`), so the first `SV_CheckCmdTimes` (`sv_main.c:262-292`, once per second of host time) starts
the bot's clock *at that moment* and finds the commands it already ran ahead of it. Traced numbers on `de_dust2`: the
bots joined at host time 1.13; the first check came at 2.0015 with 0.880 s of commands run; 0.880 is over the 0.5 s
window (`net_ws.c:149`), so commands are refused until 2.5015: **50 per bot** (the last refused at 2.4967, the next
run at 2.5066). 5c-4's oracle counted only 39 of the 50 per bot, because it searched for hidden draws only where a
logged value stopped matching: a logged `RandomLong(0, 0)` matches at any position (always 0, still one step), and
small ranges match a wrong position by chance. Counting each director command as one draw (`rng_oracle`, fixed;
`rngtrace::walk`) leaves **0 unexplained** in all seven logged sessions (the three above and four earlier call logs).

**Real clients** (`e2e/s4/rng-real-client.sh real1`, two headless probes over WebSocket, 8 s apart): 4,088 calls, all
replayed. 4,069 are the game's (4,067 `RandomLong`, 2 `RandomFloat`), 16 the challenge salts (`sv_init.c:955`), 1 the
`Netchan_Init` qport (`net_chan.c:174`, the first call, at host time 0), and 2 `Netchan_Setup` (`net_chan.c:254`),
one per join (host time 6.45 and 14.54). **A real client's commands draw nothing** (no `pfnRunPlayerMove`).

**Purpose.** Salts: challenge hashing. Qport: the client-side channel port, unused by a server but drawn at start.
Netchan sequence: the channel's first outgoing sequence. Bot seed: the command's shared random seed for the game's
`CmdStart` (weapon spread and the like); a refused command's seed is drawn and thrown away.

**Reproduced in Rust at the matching points, no realignment.** `Engine::new` draws the qport after seeding (C: host
start, before the game library loads); the salts were already drawn at map load and the channel sequence at
connection. New `crates/csrs-engine/src/bot.rs`: `fake_connect` (`SV_FakeConnect`: first free slot, a spawned client
without transport, userinfo, flags, no draw) and `run_player_move` (`pfnRunPlayerMove`: the two early returns, the
time base, the seed drawn before the clock gate, `lastcmd`). A fake client counts as spawned where C's `cs_spawned`
test includes it (packet entities, full updates at `new`, userinfo resends, pings at 0), never takes a network slot,
and gets no refusal warnings. Tests: `bot::tests` (the traced clock numbers: refusal from 2.0015 to 2.5015), and
`csrs-game-synth/tests/bots.rs`: refused commands draw one step each, 50 in a row; only spawned fake clients move;
**the engine's own draws follow C's order with nothing in between** (qport; 16 salts; the game's activation draws;
one draw per real join; one per bot command). Production code advances the generator only where C draws.

**Not yet:** bots call `pfnRunPlayerMove` from inside the game's `StartFrame` in C; the Rust engine forbids
re-entry during an event, so the nested call is a 6b design item. Dropping a fake client is not ported.

### 6a-2. The movement time source [verified, ran]

The movement code reads a clock in one place: `PM_CheckStuck` lets a stuck player be pushed out at most once per
0.05 s per player and side, timed by `pmove->Sys_FloatTime` kept as a `float`. C passes `Sys_DoubleTime`
(`sv_pmove.c:465`) = `Platform_DoubleTime` = `CLOCK_MONOTONIC` (`platform/posix/sys_posix.c:108-122`): **seconds since
the machine booted**. The Rust engine passes simulation time (`MoveWorld::real_time`, `cx.rs`).

`crates/csrs-spy/examples/pm_time_source.rs` replays every recorded stuck decision with the C rule, on the 15
recordings that have stuck checks (10,100 checks, 1,704 pushes):

| Clock fed to the rule | Decisions equal to C's |
|---|---:|
| C's recorded clock | **10,100 / 10,100** (every recording) |
| Simulation time (the Rust choice) | 9,745 / 10,100 (96.5 %; 94.0-97.3 % per recording) |
| Simulation time + the run's constant offset, rounded to float | 10,017 / 10,100 (99.2 %) |

The offset between the two clocks is constant within a run (spread at most 1.0 ms), so the difference is the
**float rounding of a large clock**: at 18,000-53,000 s of uptime a float steps by 2-4 ms, coarse against a 50 ms
window; the last 0.8 % is the sub-millisecond drift crossing those steps. C's outcome therefore depends on how long
the machine has been up (past 2^19 s, about six days, the float step is 62.5 ms, longer than the window itself).
**Decision: the Rust engine keeps simulation time** (deterministic, the same on every target and for replays; a
pushed player may come free one frame earlier or later than on a given C server). *Accepted 2026-12-12 as a
deliberate behavioural deviation (decision D23); stuck-player behaviour is to be judged in manual playtesting (PT).* The strict movement replays are
unaffected: they answer `Sys_FloatTime` from the recording (`pm_adapter_replay.rs:105-108`). Regression check:
`pm_time_source` on new recordings must keep the first row at 100 %.

### 6a-3. Same-bounds consistency (`Mod_GetStudioBounds`) [verified against the C client]

`csrs_world::studio::studio_bounds` ports `Mod_StudioComputeBounds` (`mod_studio.c:840-910`) with the position part
of `R_StudioCalcBones` (`public/xash3d_mathlib.c:423-498`), quirks kept: every sequence's bones are sampled with
the **first** bone's animation record (`panim` is not advanced per bone, `:900`); each sequence adds half its bone
box's extent, not its centre (`:823-838`); sequences outside group 0 are skipped; boxes start from the bogus
±999999. The engine uses it for `force_model_samebounds` (`sv_custom.c:223-229`) behind `Mod_GetStudioBounds`'s
gates (name contains `models` and `.mdl`, the file loads, a studio header); if that fails, the map load stops with
`LoadError::Consistency`, as C's `Host_Error`.

**Reference.** For a model forced with a box, the unmodified client sends its own `Mod_GetStudioBounds` result
(`cl_parse.c:1663`). `verify_capture --resources` now writes those answers; `crates/csrs-world/examples/studio_bounds.rs`
recomputes them: **260 answers in the two S3 browser captures, 52 distinct models, all equal bit for bit**. The
first run found a wrong bone field offset that the synthetic unit tests, written with the same mistake, had passed.
ReGameDLL itself never forces a same-bounds model (player models are type 2, `dlls/client.cpp:4184`), so the branch
matters for other games and for completeness. Tests: four unit tests (vertices, half extent with the shared record,
run-length walking and group skip, short files) plus Miri on them; two engine tests (type 1 carries the server's box;
a missing or broken model stops the load).

### 6a-4. Checks [verified, ran]

- Workspace tests with the game data: **390 pass**, 1 ignored. `experiments/synth-run`: x86_64, i686 and wasm32 equal
  on 3,001 tick hashes. `cmd_replay` on both S3 captures: equal. Clippy clean (host, i686, fuzz). `wasm-check` ok.
  Miri: the new studio tests (no new `unsafe` anywhere in 6a). Hygiene clean.
- **Not run:** the browser join (`e2e/s4/browser.sh`): its own guard refused to start with 5.4 GB of host memory free
  (it needs 8 GB). *(Rerun after the review: passed, 6b-0b.)* The headless probe joins over the same WebSocket path passed. `world_parity`, `vis_parity` and the
  movement corpus were not rerun: no code on their paths changed (`csrs-world` only gained a function).

### 6a-5. Open after 6a (for review)

- 6b: nested callbacks (`StartFrame` → `pfnRunPlayerMove`), fake client drop, the adapter foundation.
- The browser join rerun when memory allows.

---

## Task 6 after the 6a review (D23)

### 6b-0. The synthetic game's spawn points, from S4-CF [verified, ran]

Taken from `exp/s4-cf` (`519aaa3`) unchanged: `csrs-game-synth` places clients at the map's spawn points in turn
(`info_player_start`, then `info_player_deathmatch`, each in map order), passing over a point where a standing
player's hull would start in solid (the world, another player, or the props `activate` drops near the first point).
Before, every client got the first `info_player_start`, so a second client spawned inside the first and neither
could move. Tests: `tests/spawns.rs` (in turn with wrap-around; a blocked point passed over).

**Expected state-hash changes:** none for a single-client run, because the first client still gets the first
`info_player_start` and the free-spot test is a trace that changes no state. Measured: `experiments/synth-run`'s 3,001
tick hashes and its summary are identical to the run before the change on x86_64, i686 and wasm32, and the three
targets still agree. Runs with several clients change from the second client on (it now starts at the next free
point). No test pins such hashes; `tests/spawns.rs` pins the placements.

### 6b-0b. The browser join, rerun [verified, ran]

`e2e/s4/browser.sh s6b-join` with the code above (6a plus the spawn fix), once memory allowed (14.1 GB free at the
start; the run's minimum was 11.9 GB). The unmodified client was playable at 9.5 s, loaded 591 asset files with no
failed fetch, and walked: the server's once-a-second samples show 2,130 units of path (forward, right, back, then W),
as in 5c's demo8. The capture (1,281 records) decodes strictly in both directions, "mismatches: none": 3 full and
531 delta packet-entity frames, 14 light styles, 1 `setangle`. No client console errors.


### 6b-1. `csrs-gamedll`: what was built [verified, code and tests]

The adapter that lets the Rust engine host the original ReGameDLL (`cs_server.so`, i686) through the native
`EntityStore` and `Game` traits. The engine still does not depend on `csrs-abi` (`cargo tree -p csrs-engine` has no
`csrs-abi`); `unsafe` is only here and in `csrs-abi` among the S4 crates (`csrs-game`, `csrs-engine`,
`csrs-game-synth`, `csrs-pmove-world`, `csrs-host` keep `#![forbid(unsafe_code)]`).

| Module | Job |
|---|---|
| `store` | `CEdictStore`: `max_edicts` × `edict_t` (i386 layout) in one zeroed allocation; `CEdict` wraps each record in an `UnsafeCell`. Implements `EntityStore` and `Record` field by field (`string_t` ↔ `StrId`, edict pointers ↔ `Option<EntityId>` through the region, model indexes, flags). The string arena sits next to the edicts (D24). The slot hooks run the game's `OnFreeEntPrivateData` inside a free and its `SetAbsBox` inside a relink, nested, context withdrawn |
| `region` | the edict block's address range: pointer → index by address arithmetic only (rule 2), serial and `free` read from the C record, the pointer of a handle only while its serial matches |
| `cmem` | C-visible memory the adapter owns: private data (`PvAllocEntPrivateData`), lent files (`LoadFileForMe`, NUL-terminated), fixed blocks (`sv.name`), and the readable spans of the library's own segments, so a `string_t` that points into `.rodata` (a `MAKE_STRING` literal) reads as text |
| `library` | `dlopen` (`RTLD_NOW`) of the i686 library, `dlsym` of the exports and of class names, `dl_iterate_phdr` for its readable `PT_LOAD` segments; never closed. On other targets opening reports `WrongTarget` |
| `adapter` | the C-visible engine state: `globalvars_t`, `playermove_t`, `cvar_t` links (the game's own structs, or ours for engine cvars) synced before every call into C, info buffers (`localinfo`, `serverinfo`), argv for `CheckParm`, the open message |
| `engfuncs` | the 159-slot `enginefuncs_t` in census order: 62 implemented, 97 stubs that report themselves (`unsupported`, counted) and return zero. Every trampoline catches panics. `AlertMessage` is variadic: a 12-instruction `global_asm!` entry forwards the `va_list` to `vsnprintf` (x86 only) |
| `game` | `CGame`: `Game<C>` for any context over a `CEdictStore`. Map load as `SV_ParseEdict` does it (the `KeyValue` of `classname` before the class exists, then the class function by `dlsym`, else the `custom` export, else free), `ServerActivate` with C's count, `StartFrame`, `Think`, `Touch` (trace globals from the contact), `Blocked`, `ServerDeactivate`, `GameShutdown` |
| `active`, `report` | the published context (rules 4 and 5); the call log (depth, name, edict, argument, answer), counters per slot, notes |

Changes in the native crates for it: the string pool moved from the engine into the store (`csrs-game`
`strings.rs`; `EntityStore::alloc_string`/`string`/`clear_strings`), so a C store's `StrId` can be the `string_t`
itself (D24); store hooks `slot_init`, `slot_free` and `link_abs_box`; context additions (`cvar` views,
`cvar_set_float`, `load_file`, `decal_index`, `map_name`); `Game::map_start` (`ResetGlobalState`); the engine's
decal list from `decals.wad` (225 names; `{shot1` = 181 as in C); `colormap` and `scale` cleared on free; four engine
cvars (6b-5).

**Soundness rules** (`csrs-gamedll/src/lib.rs`): (1) pointers given to C come from raw allocation bases, never from
references; (2) pointers from C are checked by address only, never dereferenced to find out what they are; (3) no Rust
reference into edict memory while C runs; (4) the context is published only for a call into C and withdrawn during
hooks (a call from a hook into the engine is refused and counted, not executed against a context that is borrowed);
(5) `catch_unwind` in every trampoline; (6) one thread, one library per process.

### 6b-2. The boundary under Miri, with a C-shaped stand-in [verified, ran]

`tests/boundary.rs`: a stand-in library written like C (raw tables, `extern "C"`, integer `string_t` arithmetic)
loads a small testkit map through the real engine. It checks the nested paths (`CreateNamedEntity` →
`PvAllocEntPrivateData`; `RemoveEntity` → `OnFreeEntPrivateData`; `SetOrigin` → `SetAbsBox`), a call from a hook
refused and counted (`AllocString` from `SetAbsBox`, slot 67), a `string_t` into the stand-in's own data, cvar
links following `CVarSetFloat`, the info buffer, `ServerActivate`'s count, a second game refused on the same thread,
and that deactivation frees every private block through the game. Stand-in failures are recorded, not panicked,
because a panic cannot leave an `extern "C"` function.

| Run | Result |
|---|---|
| native x86_64 and i686 | 10 unit tests + the boundary test pass |
| Miri (`experiments/miri/run.sh`, now including `csrs-gamedll`): default (Stacked Borrows), `-Zmiri-strict-provenance`, `-Zmiri-tree-borrows`, both | 10 + 1 pass in each; no undefined behaviour, no warning |
| the kept 5a regression case | reported as undefined behaviour under Stacked Borrows, as required. Not under Tree Borrows, which accepts the pattern [inferred why]; `run.sh` failed in that mode before and now shows it without failing (`experiments/miri/README.md`) |

The stand-in derives each `STRING()` pointer from the allocation it names (the engine's arena or its own block),
which is where C's address arithmetic lands, so strict provenance checks the adapter rather than the stand-in.

On a 64-bit host a `string_t` (32-bit offset) reaches only ±2 GiB around the arena: the stand-in's literals had to
live in a heap block next to it, not in the test binary's statics. On i686, the real target, every address is
reachable. This limits only host-side tests.

### 6b-3. M1: the real ReGameDLL loads `de_dust2` under the Rust engine [verified, ran]

`tests/map_load.rs` (i686; `CSRS_GAMEDLL=target/refs/regamedll-x87/cs_server.so`, `GAME_DATA`): `CGame::open`,
`Engine::new` with four clients and `max_edicts` from the game folder (1800, `liblist.gam`), `init`, the reference server's command line
(`+mp_freezetime 0 +mp_roundtime 9 +mp_timelimit 0 +mp_limitteams 0 +mp_autoteambalance 0 +sv_cheats 0`,
`e2e/s05/scenario.sh:90`, applied after `GameInit` as Xash does), `load_map("de_dust2")`. The log is compared with the
C reference `e2e/s05/out/calllog-dust2-v3/calllog.jsonl` (x87 library, SSE2 engine) through `ServerActivate` and
the eight settle frames, up to C's first `CreateBaseline`.

| Measured | Result |
|---|---|
| Calls, in order and at the same nesting depth | **6,271 of 6,271** |
| Edicts (`index.serial`) of the calls that name one | **893 of 893** |
| Arguments (class names, models, sounds, cvars, `key=value` pairs, strings, message destinations and every written argument, random-draw bounds, private-data sizes) | **5,955 of 5,955** |
| Answers (precache indexes, message ids, decal indexes, cvar values, the entity `CreateNamedEntity` made, file lengths or `null`) | **817 of 817** |
| Unsupported slots called, refused calls, bad arguments, panics, unresolved strings | 0 |
| Teardown: `ServerDeactivate`, frees, `GameShutdown` | 89 private blocks before, 0 after, 89 `OnFreeEntPrivateData` |
| Coverage | **62 of 159** slots implemented, 42 called during the load; 5 called slots are partial (below) |

Allowed differences, each named in the test:
- C calls `ResetGlobalState` twice in a row before the map; the adapter once (the cause in C was not determined;
  `SV_ShutdownGame` and the save code are the callers). Repeats are folded.
- One `ForceCam` message in the first `StartFrame`, sent by our run and not by C's: ReGameDLL compares three members
  its constructor never sets (`m_flForceCameraValue`, `m_flForceChaseCamValue`, `m_flFadeToBlackValue`,
  `gamerules.h:826-828`, compared at `multiplay_gamerules.cpp:2415-2417`, constructor `:366`, plain `operator new`).
  Whether it is sent depends on what `malloc` returned. Its three bytes are the same zeros C would send.
- Random results are not compared (C seeds from the clock); their bounds are, for all 4,066 draws.

### 6b-4. Partial slots and limits (carried to 6c unless noted) [verified, code]

| Item | State |
|---|---|
| `ServerCommand`, `ServerExecute` | no command buffer: the texts (`exec game_init.cfg`, `exec game.cfg`) are kept, not run. The game data has no `.cfg` file; whether the reference image's own game folder had one was not checked. Every cvar value the game read during the load equals C's, so a `.cfg` there, if any, changed nothing the load read [inferred] |
| `AddServerCommand` | recorded, no console |
| `DeltaAddEncoder` | recorded; the engine's delta writer does not call the game's encoders yet. Needed for 6c (players and entities on the wire) |
| `SetKeyValue` on serverinfo | kept in the adapter (`\pmove\1.0`), not forwarded to the engine's serverinfo |
| `GetInfoKeyBuffer` for a client | empty buffer (no userinfo in the adapter yet) |
| `MSG_SPEC` messages | dropped and counted |
| `PlayerMove`, client events, `CreateBaseline` through C | 6c |
| `g_pFileSystem` | ReGameDLL's `FileSystem_Init` cannot load `filesystem_stdio.so` and prints so; the pointer stays null. Only `hostage.cpp` and `cs_bot_chatter.cpp` use it, not reached on `de_dust2`. Hostage maps and bot chatter will need an answer |
| `force_retouch` and other globals the game writes | not read back into the engine yet |
| Cvar sync | every link synced before every call into C (linear); a generation counter is the obvious fix |
| `CVarGetPointer` flags | the documented flags only; C's include Xash's internal bits (`270336` for `skill`) |
| `AngleVectors`/`MakeVectors` | double `sin`/`cos` of the float radians, as the engine does; equal to C where the platform `libm` is |
| One library per process | not enforced across threads (one game per thread is) |

### 6b-5. Found on the way [verified]

- **Four engine cvars were missing** from the native engine: `sv_aim`, `sv_clienttrace`, `skill` (`sv_main.c:25`,
  `:43`, `:78`) and `sv_alltalk` (`sv_main.c:946`). ReGameDLL fetches their pointers at `GameInit` and dereferences
  `sv_clienttrace`'s at the first `Think` without a check (`multiplay_gamerules.cpp:2404`): the first M1 run crashed
  there. Added with C's defaults and flags; no state hash includes cvars, and the synthetic run's hashes are
  unchanged.
- **ReGameDLL reads uninitialized members** of its rules object (the `ForceCam` difference above). A latent defect
  of the reference; harmless here (no clients during the settle frames).
- **A wrong reason in a comment**: `create_resource_list` said a dedicated server's decal list stays empty. The list
  holds 225 names; C's loop (`sv_init.c:422`) starts at index 0, which is always empty because names are kept from
  index 1 (`host.c:555-568`), so it adds no decal. The code was right; the comment is corrected.
- **The `synth-run` README was stale**: 170 entities and 17,820 touches now, against 17,900 recorded after 5c. Not
  from this task: the committed `9331637`, built in a scratch worktree, gives identical tick hashes. Nor from the D23
  spawn fix, whose commit measured identical hashes before and after. So from 6a, most likely through the engine's
  own draws added there (the qport at start, the salts at map load), which shift the numbers the synthetic game
  draws [inferred, not traced]. The README is updated.
- `USE_QSTRING` (the open question in `game-interface.md` §11): defined (`regamedll/CMakeLists.txt:386`); on 32-bit
  `string_t` is an unsigned offset from `pStringBase` and `MAKE_STRING` a pointer difference (`dlls/qstring.h:34-41`, `:76-89`).
  M1 reads every such class name correctly.

### 6b-6. Checks [verified, ran]

- Workspace (native, with game data): 405 passed, 0 failed, 1 ignored (394 before plus the 11 new tests).
- `csrs-gamedll` on i686: 10 unit, boundary, M1; Miri (four modes): 10 unit and boundary.
- Clippy clean: host workspace, i686 (`csrs-gamedll` added to `scripts/clippy.sh`), fuzz targets.
- `wasm32-unknown-unknown` builds: 15 crates (text, bsp, world, math, pmove-world, game, game-synth, engine, bitio,
  delta, msg, netchan, signon, probe, ws).
- `experiments/synth-run`: three targets equal on 3,001 tick hashes; identical to `9331637`.
- `cmd_replay`: equal on `cap1` and `cap2`.
- Hygiene: clean.
- **Not run: the browser join** (`e2e/s4/browser.sh`). Its guard needs 8,000 MB of host free commit: 7.8 GB were free when
  the rebuilt binaries were ready, 5.9 GB at the last check before the commit. This task changed the engine's string handling, so the rerun
  matters; the native network path is covered meanwhile by the headless probe tests (sign-on and snapshots through
  S3's client code) in the workspace run.

Commands:
```
MOUNT="src=<game-data>,dst=/data,readonly" ENV=GAME_DATA=/data scripts/cargo.sh test --workspace
docker run ... -e CSRS_GAMEDLL=/src/target/refs/regamedll-x87/cs_server.so -e GAME_DATA=/data csrs-rust-i686 \
  cargo test -p csrs-gamedll --target i686-unknown-linux-gnu     # CSRS_GAMEDLL_TRACE=1 streams the log to stderr
experiments/miri/run.sh       # and with MIRIFLAGS=-Zmiri-strict-provenance, -Zmiri-tree-borrows, or both
```
M1 writes `target/gamedll-m1/` (both sequences, the per-function field table, the coverage table, notes).

### 6b-7. Open after 6b (for review)

- The independent architectural and memory-safety review you asked for at this point.
- The browser join rerun, when memory allows.
- D24 (the string pool in the store, `StrId` = `string_t`) is proposed, not decided.
- 6c: `PlayerMove` through ReGameDLL's `PM_Move`, client connection events, baselines and delta encoders through the
  game, the browser join of ReGameDLL (M2). Carried: the nested `StartFrame` → `pfnRunPlayerMove` path, fake
  client drop, `ResetGlobalState`×2.

## Task 6b-R: architectural and memory-safety remediation

*2026-12-13. You accepted the independent review of 6b ("approve with required corrections", committed unchanged as
`docs/s4-task6b-independent-review.md`), accepted D24 with the review's five modifications (D26), approved UA (D25),
and asked for C1, C2, C3, H1, H2 and H3 to be implemented and verified before 6c. The design was committed before any
code (`docs/game-interface.md` section 20, `879edb4`); 20.7 records what differs as built. Tags as elsewhere:
**[verified (ran)]**, **[verified (read)]**, **[inferred]**, **[assumption]**.*

### 6b-R-1. Remediation matrix

"Confirmed" means a test or run shows the defect is gone; "assumption" names what still rests on reasoning.

| Finding | What changed | Regression tests | Verification | Remaining limits |
|---|---|---|---|---|
| **C1** memory freed while the library can run | `CHeap` (edict block, side table, arena blocks, `CMemory`) owned jointly by store and game (`Rc`); installs the thread's region for exactly its lifetime; under a real library (`GameLibrary::process_global`) the game leaks its share and the adapter on drop and on a failed load; every top-level call asserts the region is the game's heap | `probes.rs` P4 (both variants), `store.rs` `the_memory_outlives_the_store_while_shared`, `two_maps.rs` drop orders | **Confirmed** [ran]: P4 refused (`RegionInUse`); stand-in heap freed with its last owner (Miri leak check clean); real library: store and game dropped in the other order, region kept for good | Leaks are intentional and bounded by one hosting; the P4 process-global variant is not run under Miri (it leaks on purpose) |
| **C2** self-referencing record accessors | `CEdict` wraps `UnsafeCell<entvars_t>` only; the slot words (`free`, `serialnumber`, `pvPrivateData`) are read and written through the block's raw base; `Region` carries the side table | `probes.rs` P1, P2, P3; `store.rs` unit tests | **Confirmed** [ran]: P1, P2, P3 pass under Miri with Stacked Borrows and Tree Borrows, strict provenance, on x86-64 and i686 | none known |
| **C3** one library per thread, not per process | `SharedObject::open` claims a process-wide `AtomicBool` (`compare_exchange`), never released; `OpenError::AlreadyHosted` | `two_maps.rs` (second `open` after the game is dropped) | **Confirmed** [ran] on the real library | none known |
| **H1** public safe internals | modules private; public surface: `CEdictStore`, `CEdict`, `CGame`, `Config`, `OnUnsupported`, `LoadError`, `StoreError`, `MAX_EDICTS`, `ClassFn`, `GameLibrary` (now an `unsafe trait`, with `process_global`), `OpenError`, `library::SharedObject`, `report`; `Region` and `CMemory` crate-private; `try_cx` **takes** the published pointer; safe `slot_of`/`slot_in_use` replace the tests' use of `region::current()` | `compile_fail` examples (P5, P6, safe `impl GameLibrary`); `boundary.rs` | **Confirmed** [ran]: the examples fail to compile, as required | `GameLibrary::readable_spans` stays a promise of the implementer (that is what `unsafe trait` marks) |
| **H2** nested hooks refused; 6c's nesting does not fit | the context is lent down (section 20.2): `with_active` publishes a reborrow from a `&mut` the caller holds, `try_cx` takes it; `csrs_game::LegacyHooks` (own module, three engine call sites) carries `free_private` and `abs_box`; `CGame::legacy_hooks()`; the engine re-reads slot state after each hook | `boundary.rs`: `OnFreeEntPrivateData` that allocates, sends a message and removes a second entity (nested `OnFree`); `SetAbsBox` that allocates and moves another entity (nested `SetAbsBox`); `the_game_refuses_to_run_without_its_legacy_hooks` | **Confirmed** [ran]: every chain runs, nested one level per call in the log, nothing refused; Miri clean under both models, strict provenance, x86-64 and i686 | `run_player_move` arrives in 6c on the same mechanism [design] |
| **H3** fixed arena answering 0 | growable arena of never-moved blocks (wrapping 32-bit `string_t`; ±2 GiB check on 64-bit hosts), reused across maps; a refused allocation reports and panics (server stops) | `cmem.rs` growth and reuse tests; `two_maps.rs` (1 KiB first block) | **Confirmed** [ran]: the real library's strings span 4 blocks of 1 KiB; the second and third loads allocate nothing new | A refusal can only happen on a 64-bit test host or on allocation failure |
| **M1** stubs return with out-parameters unwritten | stubs abort by default after the report line; `Config::on_unsupported = Continue` (exploration) zero-fills the out-parameters of the 12 slots that have them | `a_stub_stops_the_process_by_default` (child process, `SIGABRT`), `a_stub_in_continue_mode_reports_zero_fills_and_returns_zero` | **Confirmed** [ran]; also live: maps other than `de_dust2` stop at their first unimplemented slot with the report line (20.7) | — |
| **M2** panics do not stop the server | whole trampoline body inside `guard`; first caught panic poisons (payload kept), later entries refused, re-raised after C returns by `CGame` and by the legacy hooks; `rust-version = "1.81"` | `a_panic_poisons_and_every_later_entry_is_refused`; `boundary.rs` `a_panic_in_a_nested_trampoline_poisons_and_is_re_raised_in_rust` (fault injected two calls deep) | **Confirmed** [ran], Miri clean | A C++ exception from the library would still unwind through Rust (out of scope, as designed). After a re-raised panic the engine is not reusable either (its own re-entry check fires); the server stops |
| **M3** M1 compares too little | the adapter's log records facts read back through the store's `Record` accessors; M1 flattens the reference's `a`/`r`/`st`/`t` and compares every key both record; `MALLOC_PERTURB_=255` is the standard form; `scripts/gamedll-m1.sh` fails without inputs | `map_load.rs` | **Confirmed** [ran]: **3,160 of 3,160** facts equal over 45 (function, key) pairs; 6,271/6,271 calls, 893/893 edicts, 5,955/5,955 arguments, 817/817 answers; no `ForceCam` filter needed at fill 255 | 66 (function, key) pairs recorded only by the reference stay uncompared (listed in `target/gamedll-m1/facts.tsv`; mostly trace and message details); random results still bounds only |
| **M4** Miri stand-in missed the defects | probes, nested chains, panic case, dual-store scenario under Miri | `probes.rs`, `boundary.rs`, `dual_store.rs` | **Confirmed** [ran] on x86-64 and **i686** (real i386 layouts, 32-bit `string_t`) | `Think`, `Touch`, `Blocked` and a full arena under Miri: not added (6c) |
| **M5** C store never ran the engine scenario; `AbsBoxRule` dropped | side table holds the native rule; `SetAbsBox` called only for slots no native class claimed | `dual_store.rs`: the synthetic scenario on `NativeStore` and `CEdictStore`, 300 ticks (20 under Miri) | **Confirmed** [ran]: equal per-tick hashes and stats. It first failed at tick 0: the engine hash used string handles (fixed, 20.7) | — |
| **M6** foreign strings, non-UTF-8 text | strings are bytes end to end (`StringStore`, `Query::string_bytes`); lossy only in the `string` convenience, counted; foreign `string_t`: known memory, then on i686 a fault-free copy (`process_vm_readv`, 64 KiB bound), else empty and counted | `foreign.rs`, `store.rs` `text_that_is_not_utf8_is_kept`, `probes.rs` P6 | **Confirmed** [ran]; 0 foreign and 0 non-UTF-8 strings on `de_dust2` | — |
| **M7** store calls game code | `EntityStore` holds data only; `slot_init`/`slot_free` are data notifications; legacy hooks in `csrs_game::legacy` | `boundary.rs`, `dual_store.rs` | **Confirmed** [read and ran] | — |
| L1 | capacity capped at `MAX_EDICTS` (8,192, the protocol's 13 bits) | `store.rs` | ran | — |
| L2 | everything that can fail runs before the region is installed | — | read | — |
| L3 | rule wording (rules 1 and 2) | — | read | — |
| L4 | `StrId` opaque; emptiness by text | — | read | — |
| L5 | `prepare` asks the engine outside the adapter's borrow | — | read | still syncs every cvar link per call |
| L6 | `touch` passes the hit slot's edict even when stale, as C | — | read | `on_edict`/`pair` still skip stale handles without a note |
| L7 | calls after `shutdown()` refused (assertion) | — | read | — |
| L8 | documented (20.7) | — | — | no unwind information in the assembly entry |
| L9 | — | — | — | open: no C level-change recording |

### 6b-R-2. Real library: M1, two maps, Valgrind [verified (ran)]

`scripts/gamedll-m1.sh` (i686 image, offline, inputs mounted read-only, fails if one is missing):
- **M1, `MALLOC_PERTURB_=255`**: 6,271 of 6,271 calls; edicts 893/893, arguments 5,955/5,955, answers 817/817;
  **facts 3,160/3,160**; `ForceCam` filter took out 0; teardown 89 private blocks freed through
  `OnFreeEntPrivateData`. The first M3 run found 2 differences (`t` = 1 instead of 0 at the pre-map
  `ResetGlobalState` and `GetGameDescription`); the engine's order was wrong and is fixed (20.7).
- **M1, `MALLOC_PERTURB_=1`**: the same, with the `ForceCam` message taken out once (review 8.2).
- **Two maps** (both fills): `de_dust2` ×3 in one hosting; calls per load 6,111, 1,956, 1,956; loads 2 and 3 equal
  call for call; the first load's extra calls are ReGameDLL's one-time initialization (`RegUserMsg` 84/2,
  `AddServerCommand` 2/0, bot-profile files, `RandomLong` 4,064/0), not compared with C (no level-change recording);
  arena 4,074 bytes in 4 blocks of 1 KiB, the same after every load; 89 private blocks freed after each map; after
  the engine and then the game are dropped, a new store is refused and a second `dlopen` hosting is refused.

**Valgrind memcheck** (`experiments/valgrind/`, disposable image on the pinned base, valgrind 1:3.19.0-1):
- M1: test passes under memcheck (163 s). **5 error contexts, 40 errors, all upstream**: conditional jumps in
  `CHalfLifeMultiplay::Think` on values allocated uninitialized by `InstallGameRules` (`operator new`). This is the
  `ForceCam` explanation of review 8.2, now observed directly. **0 contexts with a frame in the adapter or the
  engine.**
- Two maps (`de_dust2` ×3): test passes under memcheck (448 s). **The same 5 contexts (44 errors), all upstream**
  (`Think` reading members `InstallGameRules` left uninitialized); 0 contexts with a frame in the adapter or the
  engine. This run printed leak totals only (47,280 bytes definitely lost in 21 blocks; its arena is 1 KiB blocks,
  so the totals are not comparable with M1's).
- **Leaks** (M1 rerun with `--leak-check=full`, same 5 error contexts): 43,768 bytes definitely lost in 17 blocks,
  61,654 indirectly. **Every one of the 17 records is an allocation our Rust code made and owns, in the
  structures rule 7 retains on purpose under a real library:** the `CHeap` (`Rc`, holding edicts, side table,
  arena and `CMemory`: most of the indirect bytes), the adapter's `Rc<SharedObject>`, `Config`, info buffers,
  C texts, the engine table, the class map, cvar links, and the lent-file and server-command maps. `CGame`
  forgets them when it is dropped, so memcheck sees them as lost when the process exits. No record has its
  allocation in `cs_server.so` (where the library's frames appear, they are only callers into our trampolines).
  The library's own allocations are still reachable at exit (1.8 MB "still reachable", not itemized).
- `filesystem_stdio.so: cannot open shared object file` is printed by the library after each real-library test has
  reported, apparently as the process exits: the library's own output, not a failure of the test or the
  adapter [inferred from where it appears].

### 6b-R-3. Miri [verified (ran)]

`experiments/miri/run.sh` now runs `csrs-gamedll` under Stacked Borrows and under Tree Borrows every time, both with
strict provenance. x86-64 (`csrs-miri`): unit 16 passed (1 ignored: spawns a process), stand-in 3, dual store 1,
probes 5 (1 ignored: leaks on purpose), doc examples 3; both models clean. Miri found undefined behaviour once during
this task, in a new test (it read a `TraceResult`'s padding through a transmute); the test was rewritten, the adapter
was not involved.
i686 (`csrs-miri-i686`, `i686.Dockerfile`, sysroot built once at image build, runs offline): the same counts under
both models with strict provenance: unit 16 (1 ignored), stand-in 3, dual store 1 (20 ticks), probes 5 (1 ignored),
doc examples 3; `map_load` and `two_maps` compile and skip (they need the C library, which Miri cannot run). Checked
that the flags reach Miri (an unknown `-Zmiri-…` flag is rejected). Both models report the same virtual run times:
Miri's clock under isolation advances per executed step, so equal times mean equal work, not a skipped run.

### 6b-R-4. Other checks [verified (ran)]

- Workspace tests (x86-64, `scripts/cargo.sh test --workspace`): 425 passed, 0 failed, 1 ignored.
- Clippy (`scripts/clippy.sh`, warnings are errors): host workspace and the i686 crates including `csrs-gamedll`.
- `scripts/wasm-check.sh`: passes.
- Three targets (`experiments/synth-run`, `de_nuke`, 3,000 ticks): i686 and wasm32 equal to x86-64 (3,001 hashes).
- Hygiene: clean (run before the commit).
- **Not run: the browser join.** Its guard needs 8,000 MB of free commit on the Windows host; 2,620 MB were free
  when checked (the VM itself had 10.6 GB available). Nothing in 6b-R changes the synthetic game's path
  (`csrs-host`, `csrs-game-synth`) beyond the string API and the two engine fixes, which the workspace tests,
  the three-target run and M5 cover **[inferred]**.

### 6b-R-5. Decisions, kept explanations, open items

- Kept as confirmed: the `ResetGlobalState` ×2 explanation (review 8.1, now in `game.rs` and `map_load.rs`) and the
  `ForceCam` explanation (8.2, now also seen by Valgrind).
- UA, D25: recorded in `BUILD-PLAN.md`; no archival work done in this task, as you asked. Fast-forward of
  `stage/s4`: see 6b-R-6.
- Open for 6c (not started): the engine slots that block other maps (`TraceLine`, `ModelFrames`,
  `FindEntityByString`, `GetModelPtr`, 20.7); `run_player_move`; `Think`/`Touch`/`Blocked` and a full arena under
  Miri; a C level-change recording (L9, two-map first-load calls); seed alignment for random results.

### 6b-R-6. Commits and integration

On branch `s4/task-6b-r` (local, not pushed), on top of `stage/s4` (`1acfb30`): `3f0c5ec` (UA), `7226ff2` (the
review, unchanged), `0229f18` (D24-D26, task 6b-R), `879edb4` (design, section 20), then the remediation commit
(code, tests, scripts, these documents). **`stage/s4` is not yet moved**: it is checked out in the main checkout,
which this session could not touch. Every commit above descends from it, so the integration is a fast-forward.
Before running it, move aside the untracked copy of the review in the main checkout; it is identical to the
committed file, but git refuses to overwrite an untracked file:
```sh
git -C ~/code/csjs-rs merge --ff-only s4/task-6b-r     # on stage/s4
```

*Done 2026-12-13 (D27):* the untracked copy was checked byte-identical to the committed file (same git blob
`4e69b51`, same SHA-256), moved to a gitignored backup under `private/`, and `stage/s4` was fast-forwarded from
`1acfb30` to `c361b25`.

## Task 6c: M2 and snapshots against the reference

Approved 2026-12-13 (D27), with the acceptance criteria listed under S4 task 6 in `BUILD-PLAN.md`. Work is on
branch `s4/task-6c`, started from `stage/s4` at `c361b25`.

### 6c-0. Before 6c: host memory, and the browser join after 6b and 6b-R [verified, ran]

**Memory, rechecked after the Windows host rebooted with the 16 GB WSL2 allocation** (VM uptime 2 min):

| Where | Measured |
|---|---|
| VM (`/proc/meminfo`) | `MemTotal` 16,380 MB, `MemAvailable` 15,312 MB, swap 8,192 MB free; Docker sees 16.7 GB |
| Windows host (`Win32_OperatingSystem`) | free commit 23,034 MB of 32,934 MB; free physical 23,326 MB of 32,678 MB |

The browser test's guard was kept as it is: it refuses to start below 8,000 MB of host free commit
(`HOST_START_MB`), and its watchdogs stop the browser below 2,000 MB `MemAvailable` or 3,000 MB host free commit.

**Run `s6c-pre-join`** (`e2e/s4/browser.sh`, synthetic game on `de_dust2`, `csrs-server` rebuilt at `c361b25`),
compared with `s6b-join` (6b-0b, at `7c727b0`, the last run before 6b):

| | `s6b-join` (before 6b) | `s6c-pre-join` (after 6b-R) |
|---|---|---|
| Playable | 9.5 s | 9.5 s |
| Assets | 591 files, 0 failed | 591 files, 0 failed |
| Walk (server's once-a-second origins) | 2,130 units, ends at (-649.1, 2064, -92) | 2,146 units, ends at (-649.0, 2064, -92) |
| Server log | 47 lines, no warning or error | 47 lines, no warning or error |
| Client console errors | 0 | 0 |
| `csrs-netchan` `verify_capture` | 593 server datagrams, mismatches none | 595, mismatches none |
| `csrs-msg` `verify_capture` (strict) | 534 `svc_time`, 7,682 user commands, mismatches none | 535, 7,737, mismatches none |
| Minimum VM `MemAvailable` / host free commit | 11.9 GB / n.a. | 14,188 MB / 20,387 MB |

The screenshots show the lit map and the moved view. **No regression from 6b or 6b-R** was found in the synthetic
game's path. The small differences in counts follow from timing (the run is wall-clock driven).

**Found: the S3 sign-on verifier fails on S4 browser captures, and has since before 6b** [verified, ran]. 5c-11 and
6b-0b ran only the netchan and message verifiers. `csrs-signon`'s `verify_capture` (with `--maps`) gives the **same
eight mismatch lines on both captures**, so 6b and 6b-R did not cause them. The map CRC check, the shapes of the
`sendres` and `spawn` replies, and the re-encoding of every connectionless datagram pass. What fails is the server
machine's prediction of the Rust server's connectionless replies: the client's `info` query gets no answer
(conn 1); the `challenge` reply's bandwidth-test flag is not the one C would send; and the rest (the
`client_connect`, the sign-on replies, four commands "with no slot") cascades from that **[inferred from the
mismatch lines; cause not yet traced in code]**. M2 requires the capture to pass the S3 verifiers, so this is now a
6c item.


### 6c-1. The engine slots distinct maps need [verified, ran]

Loading other maps than `de_dust2` in one hosting called nine slots the adapter did not have. Each is implemented
from the C source (the citations are in the code), through the native interface where it needs engine state, so the
legacy adapter stays a translator:

| Slot | C behaviour (Xash3D) | Native interface |
|---|---|---|
| 31 `pfnTraceLine` | `SV_Move` with a point; the low byte of `fNoMonsters` is the move type, the next byte "ignore glass"; the result is copied to `globals->trace_*` with `trace_flags` cleared, the world for no hit (`sv_game.c:2097-2105`, `:193-209`) | `TraceOptions::ignore_glass`; the adapter's `copy_trace_to_globals` (also used by `Touch`, which now clears `trace_flags` as C does) |
| 4 `pfnModelFrames` | `model_t::numframes`: studio models the product of every body part's model count, brush models 2, sprites their header's count; 1 for no model (`sv_game.c:1325`, `mod_studio.c:965-982`, `mod_bmodel.c:2117`) | `Query::model` → `ModelView { path, kind, frames }` |
| 14 `pfnFindEntityByString` | 13 string fields; an empty value or unknown field gives the world; from `start + 1`, skipping free slots and client slots not spawned (`sv_game.c:1467-1515`) | `Query::find_by_string(after, StrField, value)` (the classname and targetname searches are now defaults over it); `globalname` and the `noise` fields stop the process (unused by ReGameDLL) |
| 74 `pfnGetModelPtr` | `Mod_StudioExtradata`: on a dedicated server a copy of the file's first `length` bytes, after the IDST version-10 and size checks (`mod_studio.c:1126-1226`) | the adapter's `studio_extradata` and a per-path block in `CMemory`, kept for the process (rule 7) |
| 111 `pfnStaticDecal` | `svc_bspdecal` into the sign-on while the map loads; dropped and counted when fewer than 20 bytes are left (`sv_game.c:492-513`, `:3685`) | `Context::static_decal` |
| 9 `pfnVecToYaw` | 0 for no x and y; else the double `atan2` in degrees, truncated to `int`, made positive (`sv_move.c:210-226`) | adapter arithmetic only |
| 30 `pfnEmitAmbientSound` | `CHAN_STATIC` at a position; `SND_SPAWNING` while loading, to the sign-on, else to everyone; `SND_STOP` to everyone (`sv_game.c:2072-2089`) | `Context::emit_ambient_sound`; the engine's sound message builder is now shared with `start_sound` (`SV_BuildSoundMsg`) |
| 26 `pfnDropToFloor` | the box moved 256 units down (`MOVE_NORMAL`, `FL_MONSTERCLIP` honoured); placed, relinked, `FL_ONGROUND`, `groundentity`; -1 all solid, 0 nothing below (`sv_game.c:1847-1873`) | `Context::drop_to_floor` (the trace goes to the globals, as `SV_Move` does) |
| 17 `pfnFindClientInPVS` | every 0.1 s of game time the next targetable player becomes the check client and its eye PVS the check set; the client is the answer when spawned and the entity's eyes are in that set (`sv_game.c:1599-1715`) | `Context::find_client_in_pvs`; per-level state as C's `sv.lastcheck` |

Two engine behaviours the comparison then showed missing, both fixed: a **sprite's box** (`SV_SetModel` gives an
entity the bounds of any model that is not a studio model; a sprite's are half its header's width and height,
`mod_sprite.c:240-295`), seen on `de_aztec`'s `env_sprite`; and **`GetGameDescription` only while `hostname` is
empty** (`sv_init.c:963-965`), so on the first map and not at a level change.

Slot coverage: **71 of 159** implemented (62 at 6b-R). Known gaps, recorded: the portal-camera merge of
`FindClientInPVS` (needs a client's list of view entities, which the engine does not keep); C writes the
`globals->trace_*` fields during the engine's own `SV_Move` calls as well, the adapter only for `TraceLine`,
`DropToFloor` and `Touch`.

### 6c-2. Level changes between distinct maps, against the C engine's own [verified, ran]

**Recording.** The spy's director gained a `changelevel <map>` step (scenarios without players only), which runs the
engine's own console command. `e2e/s05/scenarios/calllog-levels.scn` changes level every 6 s:
`de_dust2` → `de_inferno` → `de_aztec` → `de_cbble` → `cs_office` → `de_inferno` → `de_dust2`: five distinct
maps, two returns to a map loaded before. Recording `calllog-levels-v1` (gitignored): 56,357 lines, all six
changes made.

**The C behaviour, read and then confirmed by the recording.** Multiplayer `changelevel` is `SV_ChangeLevel` without
a saved game (`sv_save.c:2036-2104`): `SV_InactivateClients`, `SV_FinalMessage`, `SV_DeactivateServer`, then
`SV_SpawnServer` (which sets `sv.time = globals->time = 1.0`, `sv_init.c:977-978`), then the game's
`ResetGlobalState`, `SV_SpawnEntities`, `SV_ActivateServer`. So at a level change `ResetGlobalState` sees time 1,
where the `map` command runs it during the shutdown, on the old time. The Rust engine now has
`Engine::change_level` for this order (and refuses, as C does, when no map is active).

**Test.** `crates/csrs-gamedll/tests/level_changes.rs` hosts ReGameDLL once and runs the recorded session: the first
map with `load_map`, the others with `change_level`. Between loads it replays the frames the reference ran, with the
reference's own frame lengths (the spy writes a `frame` record with `globals->time` and `frametime` at each
`StartFrame`; C's frame lengths follow the wall clock), so each level change happens on the same frame at the same
game time. Every load and every run of frames is compared like M1 (the comparison code moved to
`tests/calllog/mod.rs`, shared with `map_load.rs`). Result, under `MALLOC_PERTURB_=255` and `=1`:

| | |
|---|---|
| Loads compared | 7 (5 distinct maps, 2 returns) and the 6 runs of frames between them (837, 597, 597, 598, 597, 598 frames) |
| Calls equal in order and depth | **42,248 of 42,248** |
| Facts equal | **113,622 of 113,622**, the game's time at every top-level call included (equal to the last bit after 837 replayed frames) |
| Edicts, arguments, answers | all equal in every segment |

Named differences, as in M1: `ForceCam` from ReGameDLL's rules object, whose camera members are never initialised
(6b-R 8.2), is taken out where our run has it and the reference does not: at 4 of the 13 segments. ReGameDLL makes a
new rules object at every map's `worldspawn` (`dlls/world.cpp:292`), so this happens after a level change too; here
even the first load can get reused heap, because this test parses the whole reference before loading the library
(glibc's thread cache hands freed blocks back without the `MALLOC_PERTURB_` fill **[inferred]**). M1 keeps its
strict form. The engine's own baselines (`CreateBaseline`, `CreateInstancedBaselines`) are left out of both
sequences until M2 routes them through the game; the spy's `spy.step` records are not game calls.

### 6c-3. The game's random draws, now compared [verified, ran]

M1 compared the arguments of `RandomLong` and `RandomFloat` but not their results: the adapter did not record them,
so they sat among the 66 reference-only pairs. Recorded, they **differed from the first draw**, in M1 as well. The
cause is the seed: C seeds its generator from the clock on the first draw (`COM_SetRandomSeed(0)`:
`idum = -time(NULL)`, `common/common.c:109-118`), the tests used seed 7. `rng_oracle` (5b) recovered each reference
session's seed from its own draws: `calllog-dust2-v3` Unix time 1796983430 (all 11,161 draws reproduced),
`calllog-levels-v1` 1797155273 (17 engine draws before the first logged one: the qport and 16 challenge salts). The
seed is kept in `seed.txt` beside each log (gitignored, like the log); the tests seed the engine with it
(`Engine::new`'s seed is `COM_SetRandomSeed`'s, and `-time` is what C's clock seed amounts to) and fail without it
when inputs are required. With the seeds, **every random draw matches C** across the seven loads and the frames
between them, the 16 salts drawn at each `SV_SpawnServer` included.

### 6c-4. The 66 reference-only pairs [verified, ran]

Of the 66 (function, key) pairs only the reference recorded at 6b-R, after 6c:
- **compared now** (the adapter records them): the random results and bounds; `GetGameDescription`'s answer;
  `GetHullBounds`' hull, answer and both vectors (the arrays now start at the engine's defaults, as C passes them:
  `csrs_game::DEFAULT_PLAYER_HULLS`, shared with the engine); `ServerActivate`'s map; `Spawn`'s `target` and
  `targetname`; `AlertMessage`'s type; `CVarSetString`'s value; `CVarGetPointer`'s string and flags; `ForceUnmodified`'s
  type and box; `GetGameDir`'s answer; `GetInfoKeyBuffer`'s text; `IsDedicatedServer`'s answer; `PrecacheEvent`'s
  type; `RegUserMsg`'s size; `SetKeyValue`'s buffer before and after; `PvAllocEntPrivateData`'s success;
  `MessageBegin`'s origin and target; the game's time on top-level `SetAbsBox`, `OnFreeEntPrivateData` and
  `PvAllocEntPrivateData` records;
- **compared through the main argument or answer** (`calllog::MAIN_FIELDS`: the keys `c_arg` and `c_result` read):
  the precache, `RegUserMsg`, `DecalIndex`, `CheckParm`, `CVarGetFloat` and `CreateNamedEntity` answers,
  `CVarGetPointer`'s value, `LoadFileForMe`'s length, `LightStyle`'s style, `MessageBegin`'s destination and type,
  `PvAllocEntPrivateData`'s size, and the new slots' keys;
- **one normalisation:** `CVarGetPointer`'s flags are compared without Xash's bookkeeping bits `FCVAR_CHANGED`,
  `FCVAR_EXTENDED` and `FCVAR_ALLOCATED` (`common/cvardef.h:65`, `:72`, `:73`), which the engine sets on its own
  cvars and ReGameDLL never reads; every other bit is compared;
- **excluded with a written reason** (`calllog::JUSTIFIED`; the comparison fails on any reference-only key not on the
  list): `PM_Init`'s `v2_seq` (the spy's movement-stream counter); `StaticDecal` (logged untyped by the v1 spy);
  `CVarGetPointer`'s and `LoadFileForMe`'s pointers (their null cases are compared as answers); `LoadFileForMe`'s
  file hash (same game data on both sides; the length is compared); and `Spawn`'s state for entities the game
  removes inside its own `Spawn` (C's spy reads the freed edict; our store keeps no record for a freed slot;
  M1: exactly the 12 of 55 `Spawn` calls that remove their entity).

M1 now: **16,075 of 16,075 facts equal over 78 pairs** (6b-R: 3,160 over 45).

### 6c-5. Retention over the level changes [verified, ran]

Measured by the test after each load (string arena block 1 KiB, so growth is visible):

| Load | Map | Arena used / allocated (bytes, blocks) | Studio blocks (bytes) |
|---|---|---|---|
| 0 | `de_dust2` | 4,074 / 4,096 (4) | 0 |
| 1 | `de_inferno` | 7,231 / 8,192 (8) | 0 |
| 2 | `de_aztec` | 12,199 / 12,288 (12) | 0 |
| 3 | `de_cbble` | 9,730 / 12,288 (12) | 0 |
| 4 | `cs_office` | 7,965 / 12,288 (12) | 1 (434,908: `models/hostage.mdl`) |
| 5 | `de_inferno` | 7,231 / 12,288 (12) | 1 (434,908) |
| 6 | `de_dust2` | 4,074 / 12,288 (12) | 1 (434,908) |

The test asserts it: every private block comes back at each level change (the `OnFreeEntPrivateData` count equals
the live blocks before it) and every lent file is returned; the arena grows only past the largest map before it,
and a map loaded again uses exactly the strings of its first load and allocates nothing; studio data grows only for
a model not seen before (738 `GetModelPtr` calls on `cs_office`'s hostages, one block). So what the hosting keeps for
the process is bounded by the largest map's strings plus one copy of each studio model ever asked for.

### 6c-6. The handshake's two missing answers (first M2 item) [verified, ran; browser rerun pending]

Traced in code, the cause of the sign-on verifier's root mismatches (6c-0):

- **`info`.** `NetServer` dropped the query (`OobAnswer::Info` fell through). C answers it with `SV_Info`
  (`sv_client.c:926-974`): nothing in single player, `<host>: wrong version` for another protocol, else `p`, `map`,
  `dm`, `team`, `coop`, `numcl`, `maxcl`, `gamedir`, `password` and `host` last, cut to what 512 bytes leave. The
  engine now answers the same way (`net.rs`, `info_reply`), building the string with `Info_SetValueForKey`'s rules
  (`infostring.c:410-484`). That includes the one a test first got wrong: an empty `hostname` adds no `host` key.
  (Part 1 added a second helper for this in `csrs-netchan`; part 2 removed it and moved its two extra C details into
  the engine's own `info::set_value_for_key`, 6c-8.)
  **Gap, recorded:** `team` is `globals->teamplay`, which only the game sets, so the engine answers 0.
- **The bandwidth test.** The engine always answered `getchallenge` with "no test" (a comment said the browser
  accepts either). C offers the test whenever it has test data (`sv_client.c:3277`). That data is built at every
  multiplayer spawn while `sv_allow_testpacket` (default 1, `sv_main.c:155`) is on, from the first 64,000 bytes of
  `gfx.wad` less the 19-byte header, if the file is that long (`sv_init.c:855-915`). The engine now registers the cvar,
  keeps the same data, offers the test, and answers `bandwidth <protocol> <size> <challenge>` as `SV_TestBandWidth`
  does (`sv_client.c:861-905`): a datagram of exactly the size asked, with the running CRC over its payload. A size
  of at most 508 or over 1400, or an offset outside the data, gets a challenge without a test.

Check: `csrs-game-synth/tests/net.rs`, `the_handshake_answers_info_and_runs_the_bandwidth_test_as_c_does`. It
covers the `info` reply and the version error. Without `gfx.wad`, or with a file 1 byte short, the challenge asks
for no test. With the file, it asks for one, the 1,400- and 1,200-byte datagrams pass the client's own check
(`TestPacket::passes`, `CL_HandleTestPacket`), and sizes 508 and 1,401 get a challenge without a test. Workspace
tests: 431 passed. Whether this clears the rest of the cascade is checked by the next browser capture.

### 6c-7. Checks for this part [verified, ran]

- `scripts/gamedll-m1.sh`, on i686 with the real library, under `MALLOC_PERTURB_` 255 and 1. Covers the unit,
  probe and dual-store tests, M1 (6271 calls, 16,075/16,075 facts over 78 pairs, all 18 reference-only pairs
  justified), `two_maps` and `level_changes` (6c-2). Workspace tests: 431 passed, 1 ignored. Clippy clean,
  `scripts/wasm-check.sh` ok, hygiene clean. `experiments/synth-run`: the three targets equal, and identical to
  `9264dc8` (checked in a scratch worktree, since removed).
- **Miri** (`experiments/miri/run.sh`, plus `csrs-gamedll` on i686), on the tree before the handshake edits of 6c-6,
  which touch only the engine's network layer: no undefined behaviour reported, under strict provenance with Stacked
  Borrows and with Tree Borrows, on x86-64 and i686. The kept 5a aliasing case is still reported, as it must be.
  The first run caught a stale unit test (`the_table_follows_the_census_order` still treated `TraceLine` as a
  stub); the test was fixed and the run repeated. **One phase is missing:** the i686 Tree Borrows doctests, which
  compiled while the next part's draft was half written and failed to build. They rerun with the next part.
- **Valgrind** (`experiments/valgrind/run.sh`, memcheck, `--leak-check=full`) on `map_load`, `two_maps` and
  `level_changes`. All three pass (223 s, 433 s and 1,469 s under memcheck).

  | Test | Uninitialised-value contexts | Definitely lost |
  |---|---|---|
  | `map_load` | 5 | 43,784 bytes in 17 blocks |
  | `two_maps` | 5 | 47,296 bytes in 21 blocks |
  | `level_changes` | 3 | 46,812 bytes in 31 blocks |

  - **The uninitialised values:** every context faults in `cs_server.so` (`CHalfLifeMultiplay::Think`) on memory
    the library allocated itself (`InstallGameRules` → `operator new`, from `CWorld::Precache`): the never-set
    members of 6c-2's ForceCam note. **None ours.**
  - **The leaks, by allocator:**
    - Rust allocations of the adapter and the test: the adapter, its tables and the C heap, kept for the process
      lifetime under a real library by design (rule 7).
    - `cs_server.so`'s own:
      - the bot manager `InstallBotControl` makes inside each game-rules object, one more at every `worldspawn`;
      - on `cs_office`, allocations of `CHostage::Spawn`.

    The library's own leaks come from its code paths. Whether the C engine leaks the same blocks is inferred, not
    measured.

### 6c-8. A client in the hosted library, moving through its own `PM_Move` (second M2 item) [verified, ran]

The M2 path needs the library's client callbacks and its movement code. ReGameDLL's `PM_Move` dereferences the
player's private data (`pm_shared.cpp:3510-3540`, through `UTIL_PlayerByIndex`, `util.cpp:420-431`), which exists only
after `ClientPutInServer`, so the client callbacks came first.

- **Library callbacks now driven by the engine** (`csrs-gamedll/src/game.rs`): `ClientConnect` (name cut to 31 bytes,
  the client's `a.b.c.d:port` address as `NET_AdrToString` gives it, C's 128-byte reject reason),
  `ClientPutInServer`, `InconsistentFile`, `ClientDisconnect`, `ClientUserInfoChanged` (the adapter's copy of the
  client's info buffer is updated first, since the game reads that buffer directly), `ClientCommand`, and per command
  `CmdStart`, `PlayerPreThink`, `PM_Move`, `PlayerPostThink`, `CmdEnd`.
- **`PM_Move` with `playermove_t` trampolines** (`csrs-gamedll/src/pmove.rs`, new). Each callback ReGameDLL's
  movement code makes is answered by the engine's own movement world, the same `csrs_pmove::World` the native games
  use. The world is lent for exactly the call into C, like the context (rule 4), and each trampoline takes it while
  it runs a query. Only three answers are memory C dereferences (read in `pm_shared.cpp`): the hull of
  `PM_HullForBsp` (`:2359`), the name of `PM_TraceTexture` (`:355`) and the first byte of `PM_Info_ValueForKey`
  (`:2755`). These live in an adapter block kept for the process lifetime. A failed hull query gets a valid dummy
  hull, never null. The callbacks the movement code never makes stop the process, as unsupported engine slots do.
- **`ClientCommand` and its tokens:** the engine's `Cmd_TokenizeString` port (`csrs_signon::cmd`) now also returns
  where `cmd_args` points (`tokenize_with_args`: the text from the second token on, `cmd.c:607-608`), and the
  adapter serves `Cmd_Args`, `Cmd_Argv` and `Cmd_Argc` from the command being run. One deviation: C's `NULL`
  `cmd_args` after an empty command is given as `""`.
- **Eighteen more engine slots, from the C source** (`sv_game.c` unless noted), as the test reached them: the
  physics info trio (`GetPhysicsKeyValue`, `SetPhysicsKeyValue`, `GetPhysicsInfoString`), `SetView`,
  `SetClientMaxspeed`, `VecToAngles` (`VectorAngles`, `xash3d_mathlib.c:174-203`), `GetPlayerUserId`,
  `GetPlayerAuthId` (`SV_GetClientIDString`, `sv_client.c:796-814`), `GetPlayerWONId`, the two voice-listening
  slots, the three `Cmd_*` slots (`common.h:423-444`), `SetClientKeyValue` (`:3897-3918`), `FindEntityInSphere`
  (`:1551-1590`), `EmitSound` (`SV_StartSound`, `:2035-2064`) and `CanSkipPlayer` (`:4367-4375`).
  `GetInfoKeyBuffer` and `InfoKeyValue` now serve client buffers too. **89 of 159** slots are implemented (71 at
  6c-1). Where engine state is touched, the work is a native service on `csrs_game::Query`/`Context`:
  - the client address;
  - `physinfo` and `set_physics_key_value`;
  - `user_id` and `auth_id` (with the `sv_lan` cvar, default 0);
  - voice listening (a per-client `listeners` mask);
  - `local_weapons`;
  - `find_in_sphere`.
- **Two engine changes found on the way:**
  - **`sv.current_client`.** C sets it while it reads a client's packet and during a bot's `RunPlayerMove`
    (`sv_main.c:402-473`, `sv_game.c:3806-3827`). A game sound marked `SND_FILTER_CLIENT` skips that client when it
    predicts movement (`sv_game.c:435`). The engine had no current client, so such sounds reached everyone; it now
    keeps one, scoped as C does, and `emit_sound` passes it only for sounds with that flag.
  - **`Info_SetValueForStarKey`'s copy rules** (`infostring.c:469-479`): bytes up to 13 are dropped, and a `team`
    pair is lowercased. The engine's `info::set_value_for_key` lacked both (they also apply to userinfo). Part 1's
    separate helper in `csrs-netchan` had them; it is removed, and the engine's function now has them.
- **Lessons of the test harness, from ReGameDLL's code:** a new player is an observer until it sends `jointeam`
  and `joinclass` (`client.cpp:3403-3443`). A player's `PreThink`, and so CS's joining state machine, runs only for
  commands the client sends (`SV_RunCmd`), so a client that sends nothing never advances. With one player, the spawn
  waits for the "Game commencing" restart. A client connected at realtime 0 also reads as an unset command clock, and
  its first commands were refused by the speed-hack gate. So the test runs a few frames before connecting, and
  asserts that no command was refused.

**The check** (`csrs-gamedll/tests/client_move.rs`, `Config::compare_movement`):
- One client joins `de_dust2` with `mp_freezetime 0`. It sends idle commands, `jointeam 2` and `joinclass 1`,
  then waits through the restart (it spawns walking at a CT spawn), then 400 commands: standing, forward, strafing
  while turning, jumping, backing while ducking.
- Before each library `PM_Move`, the Rust port (`csrs_pmove`) runs on a copy of the state, with a copy of the
  random generator, against the same world. Afterwards every field, the random draws and the sounds must be equal.
- Results, on all 1,050 commands (idle ones included):

  | Library build | Comparison | Commands differing |
  |---|---|---|
  | SSE2, the strict reference (D14) | strict | **0 of 1,050**: bit for bit |
  | x87 | diagnostic (`CSRS_MOVE_REFERENCE=diagnostic`) | 162 of 1,050 |

  In the x87 run the first difference is a velocity of 12.499999 (port) against 12.5 (library). Those are the
  documented x87 rounding effects (`docs/float-determinism.md`), not an adapter fault: the same trampolines and
  world give 0 differences with the SSE2 build.
- `scripts/gamedll-m1.sh` now runs both (`CSRS_GAMEDLL_SSE2` names the SSE2 build).
- **Trampolines without the library** (`pmove.rs` tests): each callback is called as the movement code calls it,
  through the installed function pointers with raw pointers into the shared struct, while a scripted world answers.
  This covers: hull tokens coming back; the failure hull for a physent pointer outside the struct; `PM_StuckTouch`
  appending to the struct while C holds the trace pointer; the texture and info answers; and the defaults and fault
  when no world is lent. They run under Miri (6c-9). The console callbacks are left to the real-library test: they
  go through a transmuted variadic pointer, which is outside Rust's abstract machine.

**Not compared yet, recorded:**
- The eighteen slots and the client callbacks were implemented from the C source and exercised by this test, but
  have not been compared with a C call log of a client session. None exists yet. The M2 snapshot comparison against
  a C session is where that happens.
- Small deviations:
  - `GetPhysicsInfoString` returns a per-client copy (C: the live buffer; the game only reads it);
  - `GetPlayerAuthId` returns rotating result buffers (C: one static buffer);
  - `SetClientKeyValue` on a buffer other than the client's own changes only the engine's copy (reported as
    partial; ReGameDLL passes the client's own);
  - console formats are logged unformatted.
- Still open from part 1: the `FindClientInPVS` portal merge, the globals `trace_*` during internal `SV_Move`, and
  the info reply's `team` (always 0).

### 6c-9. Checks for the second part [verified, ran]

- `scripts/gamedll-m1.sh` on i686 with the real library: unit, stand-in, probe and dual-store tests; M1 (6271 calls,
  16,075/16,075 facts, now **89 of 159** slots implemented), `two_maps`, and `level_changes` (42,248/42,248 calls,
  113,622/113,622 facts), all unchanged under `MALLOC_PERTURB_` 255 and 1. Then `client_move` strict on the SSE2
  build (1,050/1,050) and diagnostic on x87 (162 of 1,050 differ).
- Workspace tests: 97 binaries, 431 passed, 1 ignored. The new tokenizer test replaces the removed `csrs-netchan`
  helper's. Two stub tests that used `GetPlayerWONId`, now implemented, use `GetEntityIllum`. Clippy is clean,
  including the fuzz targets, whose `Peer` literals gained the port. `scripts/wasm-check.sh` ok.
- `experiments/synth-run`: the three targets equal, and all 3,001 tick hashes identical to `ac34c7b` (run in a
  scratch worktree, since removed). The `current_client` and info-string changes do not touch the synthetic game.
- **Valgrind** (`experiments/valgrind/run.sh client_move`, with the SSE2 build): passes in 329 s under memcheck.
  - Uninitialised values: 5 contexts, all in `cs_server.so`'s `CHalfLifeMultiplay::Think` (the game-rules members of
    6c-7). None ours.
  - Definitely lost: 10,509 bytes in 18 blocks. Every one is a Rust or `CHeap` allocation of the adapter and the test
    (registrations, tables, the C heap), kept for the process lifetime (rule 7). None grows with the 1,050 commands.
  - The other 11 counted contexts are "possibly lost" records, not printed with `--show-leak-kinds=definite`
    (4.8 MB in 259 blocks; inferred to be interior pointers into the adapter's arena, not traced).
- **Miri** (`experiments/miri/run.sh` on x86-64; `csrs-miri-i686` for i686, as in `experiments/miri/README.md`):
  no undefined behaviour reported under strict provenance with Stacked Borrows and with Tree Borrows, on x86-64 and
  i686. This covers the 18 unit tests, the two new trampoline tests among them, plus the stand-in, probe and
  dual-store tests and the doctests. **The i686 Tree Borrows doctests, missing at 6c-7, now ran and passed.** The
  kept 5a aliasing case is still reported, as it must be. The real-library tests (`client_move` among them) compile
  under Miri but skip, since no library or game data is given there. One first attempt ran i686 in the x86-64 Miri
  image, which has no i686 sysroot, and failed to build. Rerun in the right image.

### 6c-10. The network frame from the library: the snapshot callbacks (third M2 item) [verified, ran]

Every frame a client gets is now made by the hosted library through the existing network events
(`game-interface.md` 18.8), with the engine's **read-only query** lent, not the context:

| Event | Library function | Engine slots it reaches |
|---|---|---|
| `baseline` | `CreateBaseline` | none (number and entity type preset, the hull vectors passed as pointers, as Xash passes them) |
| `setup_visibility` | `SetupVisibility` | `SetFatPVS` (124), `SetFatPAS` (125): the engine's fat set into the adapter's 16 KB buffers |
| `add_to_full_pack` | `AddToFullPack` | `CheckVisibility` (126): our buffers recognised by address, else read as a set of the same length (partial) |
| `client_data` | `UpdateClientData` | none |
| `weapon_data` | `GetWeaponData` | none (an answer of 0 is "no weapons") |

- **Query-only lending.** `active::with_query_lent` publishes a `dyn Query` with nothing mutable lent. The
  `with_query!` macro serves a read-only slot from the context when one is lent, else from the query, else refuses
  it. Fourteen existing read-only slots moved to it: the cvar reads (57, 58, 116), `Time` (93), `DecalIndex` (44),
  the physics-info reads (119, 121), the user and auth ids (113, 143), `CanSkipPlayer` (131), the voice-listening
  read (141), `ModelFrames` (4) and the two finds (14, 16); the three new slots below use it too. A slot that would
  change the simulation is refused during a network event, and the test requires that none was.
- **`GetCurrentPlayer` (130)** through the query: the engine sets `current_client` while it writes a client's datagram
  (`sv_frame.c:822-895`), and the encoders get the same index (`Encoder::set_current_player`).
- **`ModelIndex` (3)**, which the frame reached first: C's name preparation (one leading slash dropped, cut to 63 bytes,
  backslashes fixed), then the precache lookup (`sv_game.c:1298-1317`).
- The C structs become the native types in a new module, `netstate.rs`, with a field-by-field test.
- Native interface additions in this part: `Query::current_client`, `Query::view_entity` (the client's view entity
  for `SetupVisibility`), `Query::cvar_generation` (6c-11), `Query::server_info` and `Context::set_server_info`
  (6c-13); `Encoder::set_current_player` in `csrs-delta`.

Check: `crates/csrs-gamedll/tests/client_net.rs` (i686, real library). S3's headless client (`csrs-probe`) joins over
the engine's in-memory transport, with the game data's `delta.lst`. It signs on, sends `jointeam 2` and `joinclass 1`,
and walks for 1,500 frames. In one run: `CreateBaseline` 47 calls, `SetupVisibility`, `UpdateClientData` and
`GetWeaponData` 737 each, `AddToFullPack` 67,065, `CheckVisibility` 24,672. Every frame is applied (1 full, 735
delta); every message decodes; nothing is refused, unsupported or a bad argument. Every entity, the player included,
decodes to the server's own origin within 0.031 units, and the client data within 0.0076. With the SSE2 build under
both `MALLOC_PERTURB_` fills.

### 6c-11. A walking frame took 16 ms; now 0.13 ms [verified, measured]

The first WebSocket session (6c-12) showed the server at half speed once the player walked: `sv.time` 12.5 s at
24.8 s of wall time, and 56 frames in 20 s. The in-process test reproduced it in a release build: a host frame took
**16.5 ms** with a client in the game (the budget is 10 ms at `sys_ticrate 100`), against 1.5 ms before. Two causes,
found with callgrind (`csrs-valgrind` image):

1. **`GetModelPtr` read the model file at every call**, though its comment said once per model. The cache was lazy,
   but the caller loaded the file before asking it. `CBasePlayer::SetAnimation` asks on every `PostThink`. Now the
   file is read only on a cache miss. `client_net` asserts at most one read per model (`Report::studio_reads`). This
   was a defect of 6c part 1.
2. **The cvar mirrors were copied before every call into the library** (40% of the instructions in the profile):
   every registered name looked up and its string cloned, about 90 times per frame. `sync_cvar` compares with the
   adapter's own copy, so the copy wrote nothing unless the engine had changed. The engine's cvars now count changes
   (`Query::cvar_generation`), and `prepare` skips the copy while the count and the number of mirrors are unchanged.
   Behaviour is the same; a unit test covers the counter.

Result: **0.133 ms** per walking frame in release (0.9 ms in debug), and the whole test went from 22 s to 0.4 s. The
WebSocket session now keeps time: 978 frames in 20 s, and the walk covers 1,986 units, against 245.

### 6c-12. `csrs-server --game library`, over WebSocket, through S3's verifiers [verified, ran]

- **`csrs-server --game library --library <cs_server.so>`** (i686 Linux builds only) hosts the library on the
  adapter's store with the native delta encoders. `Server<G, S>` is now generic over the store (`Server::start`
  takes an engine the caller built). There are new options `--cvar name=value` and, already there, `--max-edicts`.
- **`e2e/s4/library-probe.sh <run>`** runs it in a container. The WebSocket probe joins through `csrs-capture`'s
  byte-transparent proxy, and the script then runs S3's three verifiers on the capture. With `SERVER=c` the same
  session runs against the C reference instead: `target/refs/engine-sse2` with the same SSE2 library and the same
  settings (4 players, 2,048 edicts, hostname, `sys_ticrate 100`, `mp_freezetime 0`). The probe binary gained a
  repeatable `--cmd`, sent once in the game.
- **Three fixes to the probe**, all on the client side. Each was found by the sign-on verifier, and each makes the
  probe behave as the real client does:
  - **The bandwidth test was off** (`test_bandwidth: false`). Since 6c-6 the server offers it, and the verifier models
    the real client, which has `cl_test_bandwidth 1` (`cl_main.c:53`). It is now on.
  - **The probe binary resent on a fixed 6 s timer**, ignoring the client machine's "now" after a passed test. Its
    `connect` therefore came 6 s late, and the server refused it ("no challenge for your address"). **That refusal is
    C's behaviour:** a challenge is valid only in the current and the previous 5-second window (`sv_client.c:24`,
    `:133-147`). Now `Probe::receive` sends a due resend at once, as `CL_CheckForResend` runs every frame. The binary
    follows `resend_delay()` for the 2 s and 6 s cases.
  - **The consistency answer and `spawn` went in the ordinary reliable message.** The real client sends them as
    netchan fragments (`cl_main.c:3332-3346`), and the verifier checks that. They now go as fragments.

**Result (`s6c-lib8`, Rust; `s6c-c1`, C):** both captures pass all three verifiers with **no mismatches**:
- netchan: about 1,000 server datagrams each;
- messages, strictly: every changed-field set equal to the server's, about 1,100 user commands re-encoded bit for bit;
- sign-on: the handshake with the bandwidth test, the map CRC, and every sign-on reply in the predicted shape.

The browser half of M2 is still blocked by host memory (6c-14).

### 6c-13. Against C: the sign-on equal, and C sends with no custom encoders [verified, ran]

**Found: in this Xash tree, ReGameDLL's delta encoders are never active during play.** At library load
`SV_LoadProgs` runs `Delta_Init`, then the library's `RegisterEncoders` (`sv_game.c:5335-5338`). But every
`SV_SpawnServer`, the first map's included, calls `Delta_Init` again (`sv_init.c:941`). Its `Delta_Shutdown` clears
every table's `userCallback` (`net_encode.c:965-974`), and nothing registers the encoders again. Measured on the C
capture: re-encoding its frames with ReGameDLL's encoders differs in 506 of 950 frames, with **no** encoder in
**16**. The difference is the local player's own origin, which C sends and `Player_Encode` would switch off. (The
16 left over are angle-rounding cases; the Rust session has 23 of 976 of the same kind.) `signon_compare` and
S3's earlier figures did not catch it: the field-set check covers continuing entities only, and measured with the
same port.

- **The engine now does what C does** (`Engine::set_delta`): the encoders are linked at load, and the first map spawn
  unlinks them for good (`encoders_unlinked()` reports their names). Test:
  `a_map_spawn_unlinks_the_games_delta_encoders_as_c_does`. For review: this is parity with the C reference. The
  native port of the encoders (`csrs_delta::encoders::ReGame`) stays, and the verifier can still measure against it
  (`CSRS_FRAME_ENCODERS=regame`); its default is now no encoder.
- **`svs.serverinfo` is now one info string**, as in C: `FCVAR_USERINFO` cvars enter it on registration and change
  (`Cvar_UpdateInfo`, `cvar.c:138`), and the game writes into it with `SetKeyValue` (`sv_game.c:3882-3889`, new
  `Context::set_server_info` and `Query::server_info`). ReGameDLL's `pmove` key (`client.cpp:3829`) now reaches the
  sign-on's `fullserverinfo`; before, the adapter kept it in its own buffer and reported it partial. **Gap,
  recorded:** C broadcasts `fullserverinfo` when such a cvar changes; neither the engine nor the deployed game has one.

**The sign-on comparison** (`signon_compare --rust-capture`): the C capture against the hosted library's, decoded with
S3's client-side reader. Both sides carry the library's own entities, so **the baselines are compared too**:

| | C | Rust | equal |
|---|---|---|---|
| Delta tables, movevars | 242 | 242 | 242 |
| User-message registrations, light styles | 98 | 98 | 98 |
| Resource list, resource request, server data, sign-on number, `SetView`, voice, print | 8 | 8 | 8 |
| **`svc_spawnbaseline` (every entity, every field)** | 1 | 1 | **1** |
| Server info (`fullserverinfo`) | 1 | 1 | 1 |
| The library's join-time user messages | 94 | 94 | 93 |

The engine message order is equal. **The one difference is `RoundTime`**, the round clock at the moment of joining
(292 against 296 seconds left). It depends on when the probe joined. Other players' userinfo is not compared (as
before). The first comparison also showed `max_edicts` (the C image's own `gameinfo.txt` says 2,048) and the host
name. Both were settings, now passed to the Rust server too.

**Not compared, and why:** the frames during play, frame by frame. Each session is driven by the wall clock (when
the probe joins, how many commands each frame carries), so two sessions do not produce the same frames. What is
compared instead: the strict decoding of every frame on both sides; the changed fields of every entity against the
server's; whole-frame re-encoding (16 and 23 residual frames, the same kind); and the deterministic sign-on above.

### 6c-14. Checks for the third part [verified, ran]

- `scripts/gamedll-m1.sh` on i686 with the real library: all passed. It now ends with `client_net` on the SSE2 build
  under both fills. M1 6,271 calls and 16,075/16,075 facts, now **94 of 159** slots implemented; `two_maps`;
  `level_changes` 42,248/42,248 calls and 113,622/113,622 facts under both fills; `client_move` strict 1,050/1,050
  on SSE2, 162 of 1,050 differing on x87 (diagnostic).
- Workspace tests: 98 binaries, 436 passed, 0 failed. In a first run under load (Valgrind and Miri running beside
  it), `csrs-capture`'s `proxy` test failed once at `tests/proxy.rs:66`. It then passed 3 times of 3 alone and in the
  full rerun. This part does not touch that crate. **Inferred:** a race in the test, which parses the capture file
  while the proxy's writer may be mid-batch. Not traced; recorded.
- Clippy clean (fuzz targets included); `scripts/wasm-check.sh` ok.
- `experiments/synth-run`: the three targets equal, and all 3,001 tick hashes identical to `df27fa7`. The encoder
  unlink, the cvar counter and the server-info string do not change the synthetic game.
- **Valgrind** (`experiments/valgrind/run.sh client_net`, SSE2 build): passes.
  - Uninitialised values: the same 5 contexts as at 6c-9, all in `cs_server.so`'s `CHalfLifeMultiplay::Think` from
    `StartFrame`. They recur every frame, which gives 7,845 errors over the 1,500 frames. None ours.
  - Definitely lost: 43,607 bytes in 28 blocks. All are allocations of the adapter, the store and `CHeap`, kept for
    the process lifetime (rule 7). The growth from 6c-9's 10.5 KB is mostly the two 16 KB fat-set buffers. With 28
    blocks over 1,500 frames, nothing grows per frame.
  - Possibly lost: 4.8 MB in 525 blocks, not printed (inferred to be interior pointers into the arena, as at 6c-9).
- **Miri**: `experiments/miri/run.sh` on x86-64, and `csrs-miri-i686` for i686. No undefined behaviour under strict
  provenance, with Stacked Borrows and with Tree Borrows, on both targets: 19 unit tests (the new `netstate` one among
  them), the stand-in, probe and dual-store tests, and the doctests. The kept 5a case is still reported. The
  real-library tests (`client_net` among them) compile under Miri and skip.
- **Host memory, for the browser half of M2:** VM `MemAvailable` 15,106 MB; Windows free commit **2,409 MB**, below
  the 8,000 MB guard. The browser join with ReGameDLL was not run, and the guard was not forced.

### 6c-15. After the part-3 review (D28): proxy test, regression checks, open frames, the browser join [verified, ran]

Part 3 accepted (D28), with the engine clearing the game's delta encoders at map load as Xash does. The Rust encoders
(`csrs_delta::encoders::ReGame`) and `verify_capture`'s `CSRS_FRAME_ENCODERS=regame` stay. Enabling them is a possible
optimisation after parity, to be decided only on measured bandwidth, prediction and compatibility.

**The intermittent proxy test failure: found and fixed in the test (assertions unchanged).**
- The failure was `tests/proxy.rs:66:57`, the second `unwrap`: `read_all` rejected the file while the test polled it.
- The proxy's writer thread creates the file, but the header sits in its `BufWriter` until the first batch is
  flushed. Each flush here is one `write(2)` of whole records (the test's records come to well under 8 KiB), so the
  file is either empty or ends on a whole batch.
- An empty file fails `read_all` with "not a capture file (magic)". So if the test reaches the file before the writer
  thread first runs, it panics, although its own wait loop exists to wait for the writer.
- Reproduced deterministically by delaying the writer's first flush by 300 ms (temporary, removed): the same line and
  column, "not a capture file (magic)". It did not reproduce in 300 runs on one pinned CPU with busy loops, where a
  woken thread runs promptly; the original failure was with Valgrind and Miri using every core.
- **Fix:** while waiting, the test takes a file that does not parse yet as not written yet (`read_prefix`); after the
  wait it reads the whole file with `read_all` as before. Every assertion is unchanged.
- With the 300 ms delay the test now passes (it waits 0.30 s). The proxy itself is unchanged.

**The performance regression checks, each shown to fail without its fix.**
- **Model caching:** `client_net.rs` asserts that model files are read at most once per model. With the cache lookup
  temporarily disabled: 8,867 reads for 2 models, and the test fails.
- **Cvar synchronisation:** before this, only the engine's change counter had a test (`cvar.rs`), and nothing failed
  if the adapter's early return was removed. The report now counts the syncs (`Report::cvar_syncs`,
  `cvars_linked`). `client_net` asserts that each sync has a cause: at most the engine's cvar generation, plus the
  linked count, plus one.
  - Normal run: 8 syncs for 147,170 game calls (generation 212, 138 linked).
  - With the early return temporarily removed: 84,640 syncs against the bound of 351, and the test fails.

**The frames that re-encode differently.** First documented here with an inferred explanation; investigated in
full in 6c-16, which supersedes that text: every case is now classified, from the server's own values where they were
recorded.

**The browser script's library mode and the ReGameDLL browser join (M2).**
- `e2e/s4/browser.sh` gains `GAME=library`:
  - the i686 `csrs-server --game library` in the `csrs-rust-i686` image, with `library-probe.sh`'s settings
    (2048 edicts, `mp_freezetime 0`);
  - the browser picks a team and a class;
  - S3's three verifiers run on the capture.
  The synth mode is unchanged (rerun `s6c-synth-browser`: playable in 6.5 s, all 6 console commands applied, the
  player moved on the server).
- **Memory:** Windows free commit was 19,650 MB when rechecked, 19,093 MB just before the first run, and 18,566 MB at
  the start of the passing run. The 8,000 MB guard was active and checked by the script; its watchdogs did not fire.
  The lowest values over the runs were 17,285 MB host free commit and 14,005 MB VM `MemAvailable`.
- **First run, `s6c-lib-browser1`: the join itself failed.** The sign-on and every frame verified, but the player
  never left the team menu.
  - The server's per-client log showed the origin cycling through fixed intro-camera points with zero velocity.
  - The harness had sent `jointeam`/`joinclass` as console commands, but the console does not open while ReGameDLL's
    team menu is up: `drive.mjs` reported `visible: false`, and the capture holds only the 9 sign-on string commands.
  - A harness error, not the server: a player picks with the menu's number keys.
- **Second run, `s6c-lib-browser2` (at `4d6c8f3` plus this part's working tree): passes.**
  - The browser presses `2` (counter-terrorists) on the team menu and `1` on the class menu.
  - The player spawns at a counter-terrorist start (448, 2368, -92), then walks: velocity, `fwd 250` (the knife's
    speed), the origin moving across the map.
  - The screenshot shows the HUD as in C: 100 health, $800, the round timer, the radar, the USP.
  - **Verifiers, all with "mismatches: none":** netchan; messages strictly (9,894 entity updates whose changed fields
    equal the server's, 67 frames that re-encode differently, all explained in 6c-16); sign-on (the map CRC
    equals the map file's, and every sign-on reply is present).
  - Playable in 13 s; 589 asset files fetched individually (on-demand loading), none failed.
- **M2's measured check is therefore met:** one browser signs on with the map CRC accepted, spawns and walks, and the
  Rust server's traffic, recorded with `csrs-capture`, passes the S3 verifiers. Provisionally accepted (D28); marking
  it complete is the owner's call.
- **Not done:** the browser's sign-on is not compared message by message with C's. The C reference session
  (`s6c-c1`) is the probe's, so the client's user info and name differ; `signon_compare` needs a C browser capture
  for that.

### 6c-16. The re-encode discrepancies, investigated before closing M2 [verified, ran unless marked]

You asked for every frame and client command that re-encodes differently (67 frames and 4 commands in run
`s6c-lib-browser2`) to be investigated, without normalising anything away.

**The tools.**
- **`verify_capture --inventory <file>`** (`crates/csrs-msg/examples/support/inventory.rs`) writes one JSON line for
  every differing entity update, client command and frame. Per case:
  - the sender's field mask and ours, and the reference state the delta reads against (old frame or baseline);
  - for each field the masks disagree on: the wire value sent, the reference's wire value, the decoded values, and
    the field's width.

  A frame counts as **explained** only when all of these hold:
  - its bit difference equals the summed width of the fields only the sender sent;
  - every sent value equals the value we reconstruct;
  - every extra field repeats its reference's wire value;
  - we find no change the sender left out.

  This replaces the ad hoc parsing of the diagnostic text. That parsing raised the `ValueError`, because field names
  such as `origin[0]` contain brackets.
- **`csrs-server --frame-dump <file>`** (`Engine::record_frames`, off by default) writes each client frame's entity
  states as the engine stored them for later deltas, before quantisation. Each frame is keyed by its netchan
  sequence, which the packet carries.
  - With **`verify_capture --server-frames`**, each extra field is classified from these authoritative values.
  - The client's reference is checked against the server's, at the reference frame's own timebase. A wrong reference
    or baseline would show here.
  - Every field of every entity in every frame is checked to decode to the quantised authoritative value: the
    semantic check.
  - Tested in `csrs-game-synth/tests/net.rs`: off by default, and when on, each applied frame recorded under its
    packet's sequence with the same entities. The synthetic run's tick hashes are identical to part 2.
- Each client command is sent several times, new and then as backups. Every copy of a command number is compared.
- Two corrections were made to the tool while building it, recorded so they are not mistaken for findings:
  - **The engine keeps `delta_sequence` as the 8-bit `clc_delta` byte.** The tool first looked the reference frame
    up by that byte as a full sequence, found nothing, and fell back to "authoritative values not recorded".
  - **It first encoded both reference states at the current frame's timebase.** That showed 2 false `animtime`
    (time-window) mismatches of one wire unit. Time-window fields are sent relative to the frame they belong to; at
    the reference frame's own timebase both agree. The semantic check always used each frame's own timebase.

**The inventory.** Every frame is explained; one client command per session is examined below (two left open).

| Capture | Server | Frames differing | Explained | Extra fields, by authoritative values | Commands differing |
|---|---|---|---|---|---|
| `s6c-c1` (probe) | C | 16 of 950 | 16 | not recorded; all repeat the reference's wire value | 0 |
| `s6c-lib8` (probe) | Rust | 16 of 975 | 16 | not recorded; all repeat the reference's wire value | 0 |
| `s6c-lib-browser2` | Rust | 67 of 659 | 67 | not recorded; all repeat the reference's wire value | 4 (one command) |
| `s6c-lib-browser3` | Rust, dump | 64 of 674 | 64 | 92 of 92 moved by less than one wire step | 5 (one command) |
| `s6c-lib-browser4` | Rust, dump | 84 of 672 | 84 | 86 of 86 moved by less than one wire step | 4 (one command) |
| `s6c-lib-browser5` | Rust, dump | 65 of 879 | 65 | 67 of 67 moved by less than one wire step | 5 (one command) |
| `s6c-lib-browser6` | Rust, dump | 30 of 2,458 | 30 | 32 of 32 moved by less than one wire step | 6 (one command) |
| `s6c-lib-browser7` | Rust, dump | 55 of 3,043 | 55 | 64 of 64 moved by less than one wire step | 4 (one command) |
| `s6c-lib-browser8` | Rust, dump | 91 of 4,905 | 91 | 94 of 94 moved by less than one wire step | 6 (one command) |

**The entity frames: redundant field transmission, following C's own rule.**
- **Every case:**
  - is an update of the local player's entity (1) against the old frame;
  - every value sent reconstructs exactly;
  - the server sent a strict superset of our fields, and each extra one is a float or angle (`frame`, `origin[*]`,
    `angles[*]`);
  - no case is a change we find that the server left out, so no information is lost.
- **Every extra field, where the server's values were recorded (6 sessions, 435 fields):** its authoritative value
  changed bits, but quantises to the same wire value. None stayed unchanged (that would be a sender defect), and none
  quantises differently (a reference mismatch). The largest moves over the six sessions:
  - `frame` 0.00009;
  - `origin` 0.026 units (the wire step is 0.125);
  - `angles`: less than one step, or a full-turn wrap (up to 360.005°), the same wire value.
- **The send rule (verified in source):**
  - `Delta_WriteField` sends a field exactly when `Delta_CompareField` reports a difference
    (`net_encode.c:1281-1294`).
  - For `DT_FLOAT` and `DT_ANGLE` that comparison uses the raw 32-bit patterns (`:1104-1109`); the Rust comparison is
    the same (`csrs-delta/src/field.rs:139-140`).
  - The server compares against the frame it stored, unquantised (`net.frames[slot].entities`), as C does.
- **Reference and baseline selection:** the client's reference equals the server's, quantised, in all 11,516 updates
  checked in the dump sessions. New entities' baseline offsets agree in every session.
- **Semantic check (dump sessions, 12,631 frames):** every captured frame is in the dump, every entity set equals the
  server's, and **all 8,850,108 field checks decode to the quantised authoritative value; none differs.**
- **The receiver:** every caller of `Delta_ReadField`, `MSG_ReadDeltaEntity` among them (`:2027-2031`), ignores
  whether a field was sent. A sent field that repeats the reference's wire value decodes to exactly what a copy gives.
  So redundant transmission costs bits only: in run 3, 92 fields of 8 to 18 bits over 674 frames.

**The client commands: investigated on their own.** Each session has exactly one differing command, always the second
command after the server set the view angle at spawn. The yaw field (`viewangles[1]`) is re-sent with the previous
command's wire value.
- **Established for all seven:**
  - the delta chain is as the verifier assumes: the first command from a null command, each next from the previous
    (`cl_main.c:848-867`, `:979-985`);
  - the client's `MSG_WriteDeltaUsercmd` uses the same `Delta_WriteField` rule (`net_encode.c:1532-1548`), so the
    client's stored raw yaw differed in bits from the previous command's, with the same wire value;
  - **all copies of every command decode identically** (0 of 28,736 command numbers in the browser sessions, 0 of
    2,211 in the probe sessions), and the differing
    command is sent identically in every copy. The server runs the same command whichever packet arrives; no
    information is lost or changed.
- **Five sessions (verified mechanism, inferred instance):** the spawn yaw was negative (-8.92° in four, -99.59° in
  one). The chain:
  - the engine stores `svc_setangle`'s yaw wrapped into (-180°, 180°] (`MSG_ReadBitAngle`, `net_buffer.c:659-669`;
    `CL_ParseSetAngle`, `cl_parse.c:1310-1313`);
  - from the first active frame, the client DLL's `CL_AdjustAngles` sets `yaw = anglemod(yaw)`
    (`cs16-client/cl_dll/input.cpp:607-612`, run only when `active`, `:655-661`, before the command takes the angles,
    `:748-757`);
  - `anglemod` snaps to the 16-bit grid in [0°, 360°) (the client's ReGameDLL `pm_math.cpp:6-8`);
  - computed: -8.9208984° becomes 351.0791016°, and -99.5910645° becomes 260.4089355°. Different floats, the same
    16-bit step.

  That the command before was built while the client was not yet active is inferred; the raw values were not
  observed.
- **Two sessions (`s6c-lib-browser7`, `-8`): open.** The spawn yaw was +85.6274414°, where `anglemod` returns exactly
  the same float, so the mechanism above does not apply. Yet yaw was still re-sent: something moved the client's raw
  yaw by less than one step (0.0055°) on the first active frame.
  - Candidates (inferred, not tested): a fractional mouse delta when these runs' Escape-and-console route re-locks
    the pointer, or another per-frame view adjustment.
  - Next step: watch the client's raw view angles in its wasm memory, as the prediction recorder reads notify slots.

**Byte-level parity against semantic parity.**
- **Byte level:**
  - the Rust encoder's field comparison equals C's;
  - C's and Rust's probe sessions show the same discrepancy class at the same rate (16 of 950 and 16 of 975, all
    explained);
  - the sign-on equals C's message for message (6c-13).

  Frames during play are not compared byte for byte between a C and a Rust session: two sessions on the wall clock
  never send the same values.
- **Semantic:** the client's state equals the quantised authoritative state in every field, every entity and every
  frame checked. References agree, and every command decodes identically in every copy.

**Prediction, movement and rubber-banding.**
- **Entity frames: no effect.**
  - The client's correction check compares its predicted origin with its local player's entity state
    (`cl.frames[cmd].playerstate[cl.playernum].origin`, `cl_pmove.c:206-224`), the very entity with the redundant
    fields.
  - Those fields decode to exactly the values a copy gives, and the semantic check shows that state equals the server's
    quantised origin in every frame.
- **Commands: no effect from the redundant send.**
  - The server decodes the same angle with or without it.
  - The client predicts with its raw angle while the server runs the decoded one. That holds for every command with
    mouse movement, in C as well, and is bounded. Computed in single precision as `AngleVectors` does:
    - the 360° wrap: a direction difference of 3·10⁻⁸, about 10⁻⁵ units per second of running;
    - a near-full-step difference: at most about 0.02 units per second.
  - Predicted origins are reset to the server's every frame, so neither accumulates; both are far below the 0.5-unit
    correction threshold (`cl_pmove.c:25-26`).
- **Measured: `s6c-lib-browser8` passes.** The recorder ran from before the spawn (`developer 1`, `cl_showerror 1`),
  and `csrs-server --nudge` gave a positive control, lifting the player 10, 100 and 10 units at set times, as S1's
  `ent_fire 1 moveup` did on C.
  - **Controls:** all three detected (errors of 9.27 and 7.81 units, and a teleport of 99.15 units).
  - **Spawn:** the jump from the intro camera registered as teleports (1,364 and 3,847 units). That is expected,
    since the predicted origin jumps; not compared with C.
  - **Everything else:** 0 prediction errors and 0 teleports across about 7,700 client frames of walking and turning,
    including the spawn command above.
- **Earlier attempts that do not count:**
  - `s6c-lib-browser4`: the cvars were never set;
  - `-5`: the server stopped at the round end (below);
  - `-6`: the cvars were not all set, and the page closed;
  - `-7`: the page closed before its reports.

**Found along the way (not fixed in this part):**
- **The round end stops the server.**
  - When a round ends (`Target_Saved`, `Round_End`), ReGameDLL calls engine function 123, `pfnPlaybackEvent`, which
    the adapter does not implement. By design (M1), an unsupported function stops the process instead of doing
    nothing silently.
  - Reproduced with the probe (`SECONDS_RUN=90 SERVER_ARGS="--cvar mp_roundtime=1" e2e/s4/library-probe.sh`).
  - It caused `s6c-lib-browser5`'s disconnect at 64 s. Earlier sessions were shorter than a round.
  - M3 needs this function anyway (weapon events).
- **`svc_roomtype` is dropped.**
  - ReGameDLL sends engine message 37 at spawn (`player.cpp:5909`, `:6721`) and in `env_sound` areas
    (`sound.cpp:977`, in the client tree's copy).
  - C accepts any engine message number up to `svc_lastmsg` (`sv_game.c:2523-2541`). The engine refuses it ("tried to
    send unregistered message 37", in every library session), and its comment wrongly said no game here sends one.
  - Effect: the browser gets no room acoustics. No effect on movement.
- **The headless browser in long sessions.**
  - With long key holds the page starves: a 2 s hold took 60 s, and the recorder polled far less than every 10 ms.
  - Twice the page closed (`keyboard.up: Target page, context or browser has been closed`). Inferred: the renderer at
    the container's 4 GB cap. The host guard and watchdog did not fire (VM minimum about 11 GB, host free commit
    minimum about 12 GB).
  - Short sessions with frequent reports were reliable.

**Harness changes:**
- `browser.sh`:
  - the join by the menus' keys;
  - `FRAME_DUMP=1` (dump and inventory), and `PREDICTION` passed to the browser;
  - the server container kept until cleanup, so a server that exits keeps its log, with the exit state in
    `run.txt`.
- `library-probe.sh`: `SERVER_ARGS`.
- `csrs-server`: `--frame-dump` and `--nudge`, both diagnostics and off by default.
- `verify_capture --usercmds` now prints command numbers.

**Checks for 6c-15 and 6c-16 [verified, ran].**
- `scripts/gamedll-m1.sh`: all passed. `client_net`'s new cvar check gives 8 syncs for 147,170 calls under both fills.
- Workspace tests: 98 binaries, 436 passed, 0 failed. Clippy clean (fuzz targets included); `scripts/wasm-check.sh`
  ok.
- `experiments/synth-run`: the three targets equal, and every tick hash identical to `df27fa7`. The frame records and
  `nudge_entity` change nothing while off.
- Miri on x86-64 and i686, under Stacked and Tree Borrows: no undefined behaviour; the kept 5a case still reported.
- **Valgrind on `client_net`:** with the SSE2 library, as at 6c-14, exactly 6c-14's result.
  - The library's 5 uninitialised-value contexts; no invalid reads or writes.
  - Definitely lost: 43,607 bytes in the same 28 blocks, of the same sizes. Possibly lost: 4,814,937 bytes in 525
    blocks, as before.
- **A first Valgrind rerun used the script's default x87 library and is not comparable.** It showed 29 blocks: the
  extra one (9,705 bytes) is the adapter's cvar link table, filled once during `GameDLLInit` (`engfuncs.rs:645`) and
  kept for the process lifetime (rule 7).
  - Under the SSE2 build the same table is not counted as definitely lost; the classification depends on which stray
    pointers remain at exit.
  - Either way the allocation happens once, and nothing grows per frame.
- `scripts/hygiene.sh` over the staged files: clean.

### 6c-17. Events, room types and rounds; the long-session browser memory growth [verified, ran unless marked]

You accepted the re-encode explanation and the semantic parity (D29), approved `pfnPlaybackEvent` and `svc_roomtype`
as C does them, asked for the round, event and prediction reruns, and for the browser degradation to be measured
against C before any attribution. You then approved an 8000 MB browser limit for controlled tests, with the
4000 MB configuration kept as the baseline, and asked for the harness fixes below before further long runs.

**Events (`pfnPlaybackEvent`) [verified, code and tests].** `crates/csrs-engine/src/event.rs`, from
`SV_PlaybackEventFull` (`sv_game.c:3999-4198`) and `SV_EmitEvents` (`sv_frame.c:365-477`); sources in
`docs/sources.md`.
- `FEV_CLIENT` returns at once; an index outside 1..1024 or not precached is refused with C's messages; a
  non-`FEV_GLOBAL` event with no origin is ignored with C's message.
- With an invoker: the PVS point is its origin plus view offset, its entity index and ducking go in the arguments,
  and origin and angles come from it when not given. `FEV_NOTHOST`/`FEV_HOSTONLY` are cleared unless the invoker
  is a spawned client. A negative delay becomes 0.
- Recipients: spawned clients, not fake ones; the fat PAS unless `FEV_GLOBAL`; the group trace; the visibility test
  when there is an invoker. `FEV_NOTHOST` skips the invoker when it predicts its weapons (`cl_lw`), `FEV_HOSTONLY`
  sends to it alone.
- `FEV_RELIABLE` goes out at once as `svc_event_reliable`; otherwise each client's 64-slot queue, with `FEV_UPDATE`
  replacing the same event from the same invoker. The queue is written after the packet entities: at most 31 when
  32 or more are queued, each with its packet index (the invoker's place in the frame, which clears the fields C
  clears), and the whole queue is cleared, dropped events included.
- Tests (`crates/csrs-game-synth/tests/net.rs`, against the decoded client stream): the refusals, a reliable global
  event, a PAS event outside and inside the map's one empty leaf (delivered exactly when a `MSG_PAS` message is), a
  host-only event, the 31-of-40 limit in order, the `FEV_UPDATE` replacement, and `FEV_NOTHOST` skipping a `cl_lw`
  invoker.

**Engine messages (`svc_roomtype` and the others) [verified, code and tests].** `pfnMessageBegin` now accepts any
engine message number up to `svc_lastmsg` (59) with no size check, as `sv_game.c:2523-2541` does, and adds the null
string to an empty `svc_finale`/`svc_cutscene` (`:2600-2706`). The `-bugcomp` rewrite is not applied: the C server is
not started with it. Tested: `svc_roomtype` reaches the client once, by itself and through the PAS.

**`kill` (beyond what you approved; flagged for review) [verified, code and tests].** The round sessions need a
counter-terrorist to die. The engine ignored the `kill` client command. It now does what `SV_Kill_f` does
(`sv_client.c:1994-2014`): "Can't suicide - not connected!" / "already dead!" as reliable prints, else the game's
`pfnClientKill`. Tested: a dead client and a free slot do not reach the game; a live one does, once.

**Rounds, Rust against C (probes) [verified, ran].** `e2e/s4/rounds.sh`: three probes on `de_dust2` with
`mp_roundtime 1` (t1 and t2 terrorists walking, a counter-terrorist who joins later and kills himself at 80 s), for
190 s; `e2e/s4/rounds-compare.py` compares each probe's timeline per round.
- `s6c-rounds-rust3` against `s6c-rounds-c1`: all three verifiers "mismatches: none" on both.
- Per round, rounds 1-4 carry the same messages to every probe (round end by time, by elimination with the death
  message, by time, ...), the decal reset event (index 29, `events/decal_reset.sc`, played by ReGameDLL's
  `CleanUpMap` with `FEV_GLOBAL | FEV_RELIABLE`, `multiplay_gamerules.cpp:685`) and `svc_roomtype` at every restart.
  One difference: the bomb drop position in t2's round 4 (inferred: the walk's timing).
- Round 0 differs only in the join messages, because the probes start 8 s after C's server and 4 s after Rust's.
- The Rust server: 100.97 frames per second on average, minimum 100, longest gap 14.2 ms.
- Snapshots: every differing frame is explained by redundant fields (708 Rust, 540 C), and every copy of every
  client command decodes identically (32,558 and 32,450 command numbers).
- **Found: firing stops the Rust server.** A shot calls `pfnTraceTexture` (engine slot 36), which the adapter does
  not implement, and by design (M1) an unsupported function stops the server. Firing is off in `rounds.sh` by
  default (`ATTACK=1`). Weapon events need it: M3.

**Two corrections to the inventory tool** (`crates/csrs-msg/examples/support/inventory.rs`), recorded so they are not
mistaken for findings:
- Command copies were keyed by command number alone. Command numbers are per connection, so in a capture of
  several clients, different clients' commands were compared as copies: 5,141 "decode differently" in the
  three-probe capture. Keyed by connection, 0. The single-browser sessions of 6c-16 are unchanged (checked:
  `s6c-lib-browser8`'s inventory identical).
- An entity sent against a positive baseline offset (a slot earlier in the same frame, `snapshot.rs:12-14`) was
  counted as "not explained". It is now reconstructed: the 3 Rust and 2 C cases are explained like the rest.

**The open spawn-command case: seen with C too (nonblocking, as you classified it).** The one command per session
that re-sends yaw with an unchanged wire value (6c-16) appears in 5 of 6 C sessions of this part and 10 of 13 Rust
sessions, each time once at the spawn, and every copy decodes identically. It is the client's behaviour, not the
server's. The client's raw wasm angles were not inspected: that needs more client instrumentation, and you asked
not to delay for it.

**Harness defects behind the stalled run, fixed [verified, ran].** Run `s6c-p5-rust1` (Rust, 4000 MB) froze about
3 minutes in and was left waiting for almost two hours:
- **`hostmem.log` stopped after 15 minutes:** the Windows sampler took a fixed 900 samples (1200 in `capture.sh`), and
  the watchdog kept checking the host floor against the last line. The same in `capture.sh`, `browser.sh` and
  `rounds.sh`.
- **The cleanup aborted:** it ran under `set -e`, and `[ -n "$HOSTPS" ] && kill "$HOSTPS"` fails when the sampler has
  already exited; POSIX `set -e` exits on a failing last command of an `&&` list (reproduced in a five-line `dash`
  test). The server, proxy and asset containers were left running, and the run exited 1.
- **The only deadline was inside the browser container** (a `drive.mjs` timer), which a container out of memory
  never fires, and the metrics sampler's `docker exec` had no timeout.

The fixes:
- `e2e/lib/guard.sh`, used by all three harnesses: the host sampler runs as long as the session needs; a sample
  older than 15 s stops the guarded containers (fails closed); cleanup runs with `set +e`; every container stop is
  bounded and escalates to `docker kill`. The 8000 MB host start check and the floors are unchanged.
- `e2e/lib/session-watch.sh`: an independent watchdog outside the container. It reads the container's cgroup and
  processes from the host (no `docker exec`), writes `metrics.log` every 5 s (memory, limit, events, pressure,
  per-process memory and CPU, the browser's threads), and stops the session at DEADLINE + 60 s, on a memory stall
  (anonymous memory at 90 % of the limit for 20 s, or full memory pressure), or when `client.jsonl` stops growing,
  after writing `watchdog-evidence.txt`.
- Tested on unresponsive containers: the whole browser container frozen (`docker pause`): no progress detected 30 s
  later, evidence kept, stopped, nothing left; the driver alone frozen (`SIGSTOP`, page metrics off): its own
  deadline never fired, the external one stopped it at 65 s; the host sampler ending early: the guarded container
  stopped 16 s after the last sample. In the matrix below the stall rule stopped one session; the kernel's
  out-of-memory killer acted first in others.

**The browser memory growth, measured [verified, ran].** `e2e/s4/browser-memory.sh` runs the same session (join the
counter-terrorists, then walk 2 s, turn 1 s, wait 8 s, 14 times; `mp_roundtime 1`) per configuration;
`e2e/s4/browser-memory.py` gives least-squares growth *rates* per kind of process, after the spawn and before
saturation. Verbose: `developer 1`, `cl_showerror 1` and the prediction recorder. Runs: `private/s4/net/{bm4,bm8,ab4-ab7}-*`.

| Server | Verbose | Limit | Browser main process | Renderer | Ended |
|---|---|---|---:|---:|---|
| C | on | 4000 MB | 14.1 MB/s | 3.2 | browser closed at 165 s |
| Rust | on | 4000 MB | 16.3 MB/s | 0.2 | out-of-memory kill at 221 s |
| C | off | 4000 MB | 28.4 MB/s | 18.6 | out-of-memory kill at 92 s (page at 0.4 fps) |
| Rust | off | 4000 MB | 13.6 MB/s | 0.0 | watchdog (memory stall) at 257 s |
| C | on | 8000 MB | 17.9 MB/s | 1.8 | deadline at 328 s, 7.5 GB in use |
| Rust | on | 8000 MB | 20.8 MB/s | 8.3 | out-of-memory kill at 233 s |
| C | off | 8000 MB | 27.8 MB/s | 16.2 | out-of-memory kill at 200 s |
| Rust | off | 8000 MB | 24.4 MB/s | 9.8 | out-of-memory kill at 227 s |

- **Not the Rust server:** C grows the same way (14-28 MB/s against 14-24 MB/s). Not the verbose diagnostics either.
- **More memory delays, it does not resolve:** at 8000 MB the rates are the same and do not level off (60 s windows
  rise, e.g. 10 → 21 → 35 MB/s), and exhaustion came at 200-328 s instead of 92-257 s. At 8000 MB the renderer also
  starts to grow.
- **Where:** the browser's main process only, from the spawn; flat in the lobby (0.3 MB/s, verbose already on). The
  page's wasm memory stays at 256 MB and its JavaScript heap at 12 MB; node, the GPU process and the utility
  processes stay flat. Earlier stages blamed the page's heap (S0.5, inferred from the killed process's size); per
  process, it is the browser process.
- **What it is not (each removed, growth stayed; Rust, verbose off, 4000 MB):**

  | Removed | Browser main process |
  |---|---:|
  | input (idle after the spawn) | 29.2 MB/s (C: 27.2) |
  | console output (page console methods silenced) | 16.3 MB/s |
  | the page metrics polling (DevTools and `evaluate` every 5 s) | 16.8 MB/s |
  | the capture proxy (direct connection) | 23.3 MB/s |
  | Playwright's `--disable-ipc-flooding-protection` | 17.0 MB/s |
  | three quarters of the pixels (400x300) | 28.8 MB/s |
  | game sound (`volume 0`; Playwright already passes `--mute-audio`) | 15.4 MB/s |
  | engine frames (`fps_max 20`) | 21.2 MB/s, then fell (-44 MB/s) |

  The DevTools traffic, all of it (Playwright's protocol log), is about 9 MB per session, about 0.05 MB/s: even kept
  whole, 500 times too little. Console output in game is about 2 characters per second.
- **What it looks like:** in game the browser process's main thread uses 0.65 cores and its IO thread 0.33 (0.04 in
  the lobby): it is processing traffic from the other processes. The machine has 4 cores; the GPU process
  (SwiftShader) uses 0.1-2.0, the renderer about 1. Memory falling again in one run suggests a backlog that drains
  rather than a leak [inferred]. The key holds stretching (2 s becoming 14-26 s) is the same process falling behind:
  input goes through it.
- **Not found:** which messages the browser process queues. That needs Chromium's own tracing or heap profiling of
  the browser process, not done here. The C page sometimes starves (0.2-1 fps, renderer growing); a Rust session
  with the small viewport did the same, so that is not server-specific either.
- **Server timing:** Rust 99-101 frames per second in every session, longest gap 15.9-19.3 ms; the C engine does
  not log its frames. Server CPU: C 6.8 %, Rust 2 %. Server-to-client messages at the proxy: median 59.4 ms (C) and
  59.8 ms (Rust); the long gaps come with a starving page, on both servers.
- **Consequence:** the headless harness cannot hold a session beyond about 3-5 minutes on this machine with either
  server. It is a property of headless Chromium under this load, not of the server. Short sessions are reliable.

**Prediction, snapshots and events across round transitions, in the browser [verified, ran].**
`verify_capture --messages` (new) lists each server message with its capture time.
- Both servers: each round ends by time (`#Target_Saved`), and 5 s later the restart sends the decal reset event,
  `svc_roomtype` and `ResetHUD` (the respawn), every 65 s. C's 8000 MB session crossed four restarts, Rust's two.
- The client's prediction teleports line up with the respawns exactly: spacing 31.1, 64.8 and 66.1 s against
  respawns 31.0, 65.1 and 66.2 s (C); 37.3 s against 37.3 s (Rust), and 37.4, 65.1, 65.1 in the 4000 MB Rust session.
  Prediction errors: none in any Rust session; one of 2.07 units, at a respawn, in one C session.
- Snapshots: in all 11 captures with the inventory, every differing frame is explained by redundant fields, and no
  command's copies decode differently. All three verifiers "mismatches: none" in every session with a capture (19 sessions, 57 verifier runs; the
  session without the proxy has no capture).
- Browser side: no page or engine errors in any session; the client read every event and room type message
  (verifiers). Whether the room type changes what the client plays cannot be heard headless (audio is muted).

**Checks for 6c-17 [verified, ran].**
- Clippy clean (host, i686 and fuzz targets). Workspace tests: 98 binaries, 439 passed, 0 failed (3 new).
- `scripts/gamedll-m1.sh`: all passed. `scripts/wasm-check.sh`: ok.
- `experiments/synth-run`: the three targets' tick hashes identical to `df27fa7`.
- Miri on x86-64 (Stacked, Tree Borrows) and i686 (Stacked, Tree Borrows): no undefined behaviour; the kept 5a case
  still reported under Stacked Borrows and accepted under Tree Borrows, as designed.
- **Valgrind on `client_net`** (SSE2 library): passes; no invalid reads or writes; the same 5 uninitialised-value
  contexts, all in the library's `CHalfLifeMultiplay::Think` under `StartFrame`. Definitely lost: 43,543 bytes in 27
  blocks (6c-16: 43,607 in 28); possibly lost: 4,817,614 bytes in 544 blocks (6c-16: 4,814,937 in 525). The small
  change was not traced; the session now takes event and engine-message paths that were refused before [inferred].
- `scripts/hygiene.sh` over the staged files: clean.

## Task 6d: M3, combat

You accepted M2 at `b16c299` and asked for M3 (D30): `pfnTraceTexture`, weapon firing, combat, damage, hit
registration, weapon prediction and multiplayer play, with strict C-reference parity, the FFI safety invariants and
fail-stop on unsupported engine functions, then preparation for interactive playtesting with live diagnostics. M3 in
`BUILD-PLAN.md`: "two browsers buy, shoot, damage and kill each other, and the round ends". Work on branch
`s4/task-6d` from `stage/s4` (`b16c299`, with D30 as `74364a7`). C sources read at csjs `f648675`; ReGameDLL in that
tree (`game/cs16-client/3rdparty/ReGameDLL_CS`). Citations in `docs/sources.md`.

### 6d-1. `pfnTraceTexture` [verified, code and tests]

A shot calls it: `FireBullets3` (`dlls/cbase.cpp:1378`) asks `UTIL_TextureHit` (`dlls/util.cpp:1565`) for the hit
surface's texture, unless the hit entity is a player. C (`sv_game.c:2219-2225`, `SV_TraceTexture` and
`SV_TraceSurface`, `sv_world.c:1387-1437`) traces the line against the entity's brush model and returns the name of
the texture of the face it crosses, or null.
- Native interface: `Context::trace_texture(entity, from, to) -> Option<Vec<u8>>` (`csrs-game`), answered by the
  world's existing surface trace (`csrs-world`); a world error is a world error (6d-3).
- Adapter: slot 36 copies at most 16 bytes into a zero-filled 20-byte buffer the adapter owns for the process (the
  game keeps the pointer only until its next call, as with C's `texture_t` name), null for an invalid entity or no hit.
- Test (`crates/csrs-game-synth/tests/combat.rs`, de_dust2): from the terrorist spawn read from the entity lump,
  down hits `-0sand`; straight up and a non-brush entity return none.

### 6d-2. The game's bone setup for hitbox traces [verified, code and tests]

Hit registration needs each player's hitboxes where the game's animation puts them. C asks the game for its bone
setup once, after the entity API (`Mod_InitStudioAPI`, `mod_studio.c:1250-1265`, called at `sv_game.c:5301`), giving
it a `server_studio_api_t` (`Mod_Calloc`, `Mod_CacheCheck`, `Mod_LoadCacheFile`, `Mod_StudioExtradata`;
`model.c:544-598`, `mod_studio.c:239-244`) and its two matrix arrays (`mod_studio.c:47-50`); hitbox traces then call
the game's `SV_StudioSetupBones` (ReGameDLL `dlls/animation.cpp:527-544`, `:983`) with the entity's own fields
(`mod_studio.c:400`).
- `crates/csrs-gamedll/src/blend.rs`: the same handshake (`Server_GetBlendingInterface` by `dlsym`), the four
  callbacks, and `GameBones`, the engine's `Bones` source when the game gave an interface. A `model_t` block of
  ReGameDLL's i386 size (396 bytes: name, type 3 at offset 72) per studio model, its extradata from the C heap's studio
  blocks (the bytes `GetModelPtr` also answers from). The game reads `model_t::submodels` only for sequence groups
  other than 0; in cstrike only `hostage.mdl` has them, and `Mod_LoadCacheFile` (loading such a group) fails stop with
  a message, as unsupported functions do.
- FFI invariants: the game is called with no adapter borrow held (it may call engine slots, and the studio
  callbacks, during the call); every pointer it keeps is process-lifetime adapter memory (rule 7); the edict passed is
  a record in use, else the request is refused; `Mem_Calloc` blocks are 16-byte aligned, zeroed, with `data` pointing
  at the block, and `Cache_Check` accepts only their starts.
- Engine: studio registration now keeps the file bytes and tells the bone source (`Bones::model_registered`);
  `Engine::set_bones` replays the models already registered; `csrs-server --game library` installs `GameBones`.
- Tests: three unit tests in `blend.rs` drive the path without a library (so Miri runs it): a fake interface keeps
  the table and arrays as ReGameDLL does, and a fake bone setup calls back into the table during its call, then writes
  the bones; the callbacks' refusals (non-positive and overflowing sizes, unknown blocks, unknown models); no bones
  without an interface or without the model's file.
- **Head geometry, measured.** A standing player's head bone is 19.8 units above its origin, its feet 36.7 below
  (temporary prints, removed). Aimed from the eye (+17) at the target's eye height the bullet hits the chest; at +24,
  the head (hitgroup 1).

### 6d-3. World errors stop the server [verified, code]

`Settings::stop_on_world_error` (on in `csrs-server --game library`): a failed world query (a trace, a texture
trace, linking an entity) stops the server with the query and the error, as an unsupported engine function does,
instead of answering "nothing hit". A wrong "no hit" in combat would be silent.

### 6d-4. A kill in process, through the game's bones [verified, ran]

`crates/csrs-gamedll/tests/combat.rs` (in `scripts/gamedll-m1.sh` step 7, under `MALLOC_PERTURB_` 255 and 1): two
probes over the memory transport (shooter counter-terrorist, target terrorist), `mp_freezetime 0`, 16000 start
money, 400 frames after `#Game_Commencing`. The shooter buys an m4a1, fires at the floor (texture traces), then in
two rounds at the target placed at the nearest spawn 96-400 units away: round 0 at its origin, round 1 at +24.
- Round 0: health 100, 62, 24, -14 (three body hits, 38 each), DeathMsg headshot 0; round 1: 100 to -24 in one shot
  (head, 124), DeathMsg headshot 1. 54 bone setups, 11 texture traces; two `#CTs_Win`, CT score 2. Nothing refused,
  unsupported, malformed or panicked, no world error.
- The DeathMsg carries ReGameDLL's extended fields (`dlls/gamerules.h:233-257`): flags 4 (kill rarity) and rarity 1
  (headshot) for the head kill. C's S3 capture had flags 5, rarity 8 (a penetrating kill with the position field): a
  different kill, not a difference.

### 6d-5. Combat over the network, the Rust server against C [verified, ran]

`e2e/s4/combat.sh` (three probes: a terrorist, a counter-terrorist victim, a counter-terrorist shooter with
`mp_friendlyfire 1`; the shooter buys at 8 s and fires ten 0.2 s presses from 12 s at the victim's body and from 80
s at its head, aiming from its eye with `csrs-probe --aim`); `e2e/s4/combat-summary.py` decodes what each probe got.
`s6d-rust1` against `s6d-c1`:

| | Rust | C |
|---|---|---|
| shooter money | 16000, 12900, 9600, 12850, 9550 | the same |
| victim hits (health taken) | 8 × 13 (body), then 3 × 43 (head) | the same |
| DeathMsg round 1 | killer 3, victim 2, headshot 0, m4a1 | the same |
| DeathMsg round 2 | headshot 1, flags 4, rarity 1 | the same |
| friendly fire | `#Game_teammate_attack`, `#Game_teammate_kills`, `#Killed_Teammate` | the same |
| round end | `#Target_Saved` at 62.9 s | at 62.9 s |
| `svc_event` | victim 30, shooter 0 (`FEV_NOTHOST` with `cl_lw 1`), t 0 | the same |
| verifiers | mismatches: none (frames same bits 16422) | none (16461) |

The 13-point body hits are friendly fire (×0.35 of 38).

### 6d-6. `csrs-server --duel`, and a head the bullets missed [verified, ran]

Headless browsers cannot aim, so the server arranges each duel as an operator would: `--duel a,b[,head]` places one
player at the spawn point nearest the other (96-400 units) whenever both are alive again (a round or a restart's
respawn), and turns the other to face it (`Engine::place_entity`, `Engine::face_entity`: angles, `v_angle` and
`fixangle` as the game sets them at a spawn, `dlls/player.cpp:4187-4188`, so the client gets `svc_setangle`). `a`
shoots first; the roles swap after a death. The game is not told. A standing probe keeps the view of the last
`svc_setangle` (`combat.sh DUEL=1`).
- First version aimed at +24: the probe duel's round 1 (`s6d-duel2`) fired ten shots without a hit. Measured with
  temporary prints (removed), runs `s6d-duel3` to `s6d-duel5` [verified]: the shooter faced the target exactly, every
  bullet's line crossed the target's bounding box, and the trace returned the world behind it; the victim stood in its
  pistol pose (it had not bought yet), the head bones slightly forward and down (bone 8 at 345.5, 2462.6, -73.2 against
  the origin 352, 2464, -92).
- Why the line missed the head [inferred]: transformed into bone 8's frame, the line passed 4.7 units off along the
  axis where the head hitbox (on bone 7, its neighbour 1.4 units away, whose matrix was not printed) is ±2.5 units
  (box -0.33..8 × ±4.5 × ±2.5). Head hits do register elsewhere: the in-process test (6d-4), the probe combat's round
  2 (6d-5, three headshots, the victim holding its rifle), and the hitbox trace matches C bit for bit (task 4). The
  duel now aims at the body by default; `head` is opt-in.
- `s6d-duel6`: player 3 kills player 2, then player 2 kills player 3; verifiers clean.

### 6d-7. M3: two unmodified browsers [verified, ran]

`e2e/s4/browser-duel.sh`: two headless browsers through the capture proxy to `csrs-server --game library --duel 1,2`
(`mp_freezetime 0`, 16000 start money, `mp_roundtime 2`). Browser a joins the counter-terrorists, b the terrorists,
by the menu keys; each buys a rifle by console command and fires bursts (`+attack`, 0.3 s, `-attack`) for the rest of
the session. Each browser has 4000 MB, its own watchdog, and the host guards (8000 MB start check).
`e2e/s4/duel-summary.py` reads the purchases, hits, deaths and round ends from `verify_capture --messages`, whose
user-message lines now carry their bodies in hex.
- **`s6d-duel-browser1`:** game commencing at 31.7 s, then ten kills, alternately each browser's, and ten round ends
  (`#CTs_Win` and `#Terrorists_Win` in turn). Browser a bought its m4a1 (16000 to 12900) and killed with it; later
  duels place each player at the other team's spawn, outside its own buy zone, so b never bought and the fights went
  on with the usp and the glock18. Hits taken: a 17s and 28s, b mostly 40s. Screenshots: a sees "Enemy: duelb" in its
  sights; b's death camera shows the kill feed and the score.
- All three verifiers "mismatches: none" over both connections (12 client commands re-encode differently: the client
  re-sent `viewangles[1]` unchanged, classified by the inventory as redundant on the wire; the known client
  behaviour, D29). No page or engine errors in either browser. Least free host commit 13,441 MB.
- **`s6d-duel-browser3`** (with prediction recording, 6d-9): the same ten kills and round ends; verifiers clean.

### 6d-8. Weapon prediction's input against C [verified, ran]

A client with `cl_lw 1` predicts its own shots from the per-weapon `weapon_data` deltas in `svc_clientdata`.
`e2e/s4/weapons-compare.py` reduces each probe's to the sequence of values per weapon and field, and compares two
runs: the discrete fields exactly (clip, reload state, zoom, weapon state, id, iuser1; ReGameDLL stores the
shots-fired count in `m_fInZoom`, `dlls/client.cpp:5168`), the timers only counted (they count down by the frame
interval, so the samples depend on where the frames fall).
- `s6d-rust1` against `s6d-c1`: the shooter's and the victim's discrete weapon data the same (104 changes, the m4a1
  clip 30 to 0 in both). The terrorist's bomb arrived 3 s apart: the probes joined in a different order (the first
  terrorist alone on the server spawns with the bomb). `combat.sh` now spaces the probe launches (`JOIN_GAP`, 1 s).
- With the order fixed: two C runs (`s6d-c-w1`, `s6d-c-w2`) agree on every probe; `s6d-rust-w1` differs in the
  m4a1's shot count in three presses (three shots, not two).
- **Traced to the client's commands.** The game fires when the next-shot timer has run out, re-arms it for 0.0875 s
  (`dlls/wpn_shared/wpn_m4a1.cpp:104-127`, `:203`), and decays it by each command's frametime, msec / 1000
  (`dlls/player.cpp:5459-5480`), which `SV_RunCmd` sets (`sv_pmove.c:928`, `:993`). The fire-rate creep in
  `GetNextAttackDelay` (`dlls/weapons.cpp:1755-1795`) is compiled only under `REGAMEDLL_BUILD_6153`, which the hosted
  library's build does not define (its `compile_commands.json`: `BUILD_LATEST` in all 156 entries, never 6153). So the
  shots per press follow from the commands' msec values. `e2e/s4/shots-check.py` predicts them from the captured
  commands and compares with the shooter's clip: **all five runs match press by press** (two Rust, three C). The Rust
  run's probe held attack for 209-212 msec in the three-shot presses; the C runs' probes held at most 206. The probe's
  command timing follows the host's timers.
- The victim's hits differ between the two C runs too: spread is seeded by the command's sequence number
  (`sv_client.c:3425-3439`; the Rust engine the same, tested), which differs from run to run.

### 6d-9. Prediction corrections in the browser [verified, ran]

`browser-duel.sh PREDICTION=1` sets `developer 1` and `cl_showerror 1` (after Escape, as `browser-memory.sh v1`) and
runs the recorder of `e2e/a0/drive.mjs` in each browser. `s6d-duel-browser2` lacked the cvars and its zeros measured
nothing (the recorder never found a line: `slotsFound` false); `s6d-duel-browser3` has them.
- Browser a: no prediction error in 3,951 frames. Browser b: two (5.5 and 4.9 units), at the moment it was killed
  (its page clock aligned to the capture by its respawn teleports, whose spacing matches the round starts), nothing
  else. Teleports at spawns and duel placements (36 and 38).
- Reference: one browser that dies three times by `kill`, on each server (`browser.sh`, `s6d-death-c`,
  `s6d-death-library`): C gives a correction at two of three deaths (12.7 and 6.3 units), Rust at two of three (16.7
  and 11.3). A death corrects the prediction on both servers.

### 6d-10. Manual playtesting with live diagnostics [verified, ran]

- `scripts/play-local.sh` with `SERVER=rust` starts `csrs-server --game library` (i686, fail-stop) in place of the C
  server; `PLAY_CVARS` adds cvars; the container is kept after a stop for diagnosis. `STAGE` now defaults to the
  repository's gitignored `csrs-a0-stage`.
- `scripts/play-monitor.sh` (a second terminal) follows the server log: ALERT for every fail-stop message (each ends
  in "stopping"), panics and the server's errors; GAP when a status interval's longest frame gap reaches `GAP_MS`
  (100); KILL (kills and suicides), ROUND, TEAM; a STATUS line every `STATUS_S` seconds with each client's state and
  origin; on a stop, the exit code and the last lines. Read-only.
- Smoke test: `play-local.sh local` with the Rust server, the website answering 200, a probe joining, dying and
  leaving; the monitor showed each event, frame gaps about 10 ms. Playing in a real browser is yours to do.

### 6d-11. Checks [verified, ran]

- Clippy clean (host, i686 and fuzz targets). Workspace tests: 100 binaries, 443 passed, 0 failed (three new: the
  bone setup's FFI path, 6d-2). Game-data tests run in `scripts/gamedll-m1.sh`: all passed, the combat test included.
- `experiments/synth-run`: the three targets' tick hashes identical to `df27fa7`. `scripts/wasm-check.sh`: ok.
- Miri on x86-64 (Stacked, Tree Borrows) and i686 (Stacked, Tree Borrows): no undefined behaviour; the three new
  `blend` tests pass under all four; the kept 5a case still reported under Stacked Borrows, as designed.
- **Valgrind on `client_net`** (SSE2 library): passes; no invalid reads or writes; the same 5 uninitialised-value
  contexts, all in the library's `CHalfLifeMultiplay::Think` under `StartFrame`. The leak categories moved: definitely
  lost 83,579 bytes in 32 blocks (6c-17: 43,543 in 27), indirectly lost 4,771,816 in 373 (2,374 in 82), possibly lost
  8,356 in 251 (4,817,614 in 544). Their sum is 4,863,751 bytes in 656 blocks against 4,863,531 in 653: 220 bytes
  and 3 blocks more. Two of the new blocks are 6d's adapter buffers (the 16-byte `server_studio_api_t` table and the
  20-byte texture name); every definitely-lost record is adapter memory kept for the process by design (rule 7).
  The rest is the same retained memory classified differently at exit: the C heap, reachable before through interior
  pointers only, is now reachable through none (the C heap's 148-byte `Rc` block, which carries the 4.77 MB as
  indirectly lost) [classification change verified; its cause inferred].
- `scripts/hygiene.sh` over every commit's staged files: clean.

### 6d-12. Decisions for you, open items, commits

- **For your decision:** whether M3 is complete. `csrs-server --duel` arranges positions and views (operator
  actions, not game logic) so that headless browsers can fight; the buying, shooting, damage, deaths and round ends
  are the game's. A manual playtest (6d-10) would show the same with aiming by hand.
- **Open, nonblocking:** the head hitbox miss explanation is inferred (bone 7's matrix was not printed); Valgrind's
  reclassification cause is inferred; the earlier nonblocking items stay (the spawn command encoding case, D29/D30).
- **Commits on `s4/task-6d`:** `accab34` (part 1: `pfnTraceTexture`, bone setup, in-process kill), `04f04f6` (part 2:
  two rounds, headshot), `10943ca` (part 3: network combat against C), `f9f4180` (part 4: `--duel`), `12a98b5`
  (part 5: two browsers, M3), `76cbbe2` (part 6: playtesting and monitor), `24cc1e2` (part 7: weapon data and shot
  counts), `4cb916d` (part 8: prediction in the duel), and this documentation with the `blend` tests. Nothing pushed;
  `stage/s4` unchanged at `b16c299` until you decide.

### 6d-13. The first manual playtest: the server stopped at `pfnClientCommand` [verified, ran unless marked]

Your playtest (two sessions, `SERVER=rust scripts/play-local.sh`): team and class selection, buying, firing, weapon
switching and about 100 frames a second worked. Both sessions ended about a minute in: the browser saw WebSocket
close 1006 and the server exited 139 after "the game library called pfnClientCommand (engine slot 41), which the
adapter does not implement; stopping".

- **Exit 139 is the designed fail-stop, not a bad memory access.** The adapter stops with `abort()`. In its
  container the server is PID 1, and the kernel ignores a signal that PID 1 sends itself when it has no handler.
  glibc's `abort()` then falls back to an instruction that faults, so the process dies of SIGSEGV (139). Reproduced
  both ways: without an init process, exit 139 after the same message; with `docker run --init`, exit 134 (SIGABRT).
  `play-local.sh` (Rust) and the new `e2e/s4/stufftext.sh` now run the server under `--init`, so a fail-stop reads as
  134 [verified, ran].
- **Call site, command, condition.** `BuyZoneIcon_Clear` (`dlls/player.cpp:2046-2067`) hides the buy zone icon and,
  if the server still has the player's buy menu open (`m_iMenu` from `Menu_Buy` to `Menu_BuyItem`), sends
  `BuyClose` and `CLIENT_COMMAND(player, "slot10\n")`. The string is a literal, with no format arguments. The `buy`
  command opens that menu (`client.cpp:3616-3621`). An item command (`m4a1`) does not close it; `menuselect 10` does
  (`client.cpp:2924-2934`), and whether the browser's menu sends one when it closes was not checked. While it is
  open, the call comes when the buy signal drops: when the player leaves the buy zone
  (`HandleSignals`, `player.cpp:7139-7210`), dies (`Killed`, `:2592`) or disappears (`:3960`). In your sessions
  this most likely meant opening the buy menu (B), buying, then walking out of the spawn [inferred: the container,
  and with it the log, was removed when the script ended]. The other `CLIENT_COMMAND` sites in the build (`slot10`
  in the team menu's refusals, `client.cpp:1826-2012`; `cl_pmove_version`, `:3384`; mp3 commands, `triggers.cpp:635-647`;
  `disconnect` for a hostage killer, `hostage/hostage.cpp:875`; `point_command`) take the same path.
- **Reproduced over the network before the fix:** a probe joins the counter-terrorists, sends `buy`, and the server
  lifts it out of the zone (`csrs-server --nudge`): the stop, the message, exit 139 (134 with `--init`).

### 6d-14. `pfnClientCommand` as the pinned C engine [verified, code and tests]

- **C reference** (`engine/server/sv_game.c:2345-2375`): nothing unless the server is active; the client is looked
  up from the edict (`SV_ClientFromEdict`, `:1229-1248`: a valid edict in a client slot, any connection state),
  otherwise `Error: stuffcmd: client is not spawned!`; nothing for a fake client; the format is expanded with
  `Q_vsnprintf` into a 256-byte buffer (truncating); the line must end in a newline or ';' (`SV_IsValidCmd`,
  `:1212-1220`), otherwise `Error: Tried to stuff bad command %s`; a valid line goes into the client's reliable
  stream as `svc_stufftext`.
- **Rust:** `Context::client_command` (`csrs-game`) with the engine's implementation (`csrs-engine/src/cx.rs`)
  follows each of those steps; the two refusals are the engine's console messages, as C's `S_ERROR` lines. The
  adapter's slot 41 is a C-variadic entry point like `pfnAlertMessage`'s: an i386 `global_asm!` stub passes the edict,
  the format and the `va_list` to a Rust hook, which formats with the C library's `vsnprintf` into 256 bytes and
  calls the engine. FFI invariants kept: a null format is a reported bad argument; the edict is checked against
  the edict block before it names an entity (a null or foreign pointer is C's "not spawned"); the hook runs under the
  adapter's panic guard; on the Miri targets a non-variadic stand-in reads the format unformatted.
- **Command security:** the server sends only what C sends (a line that ends a command). The client keeps its own
  restrictions: a stuffed line goes into the client's filtered command buffer (`engine/client/parse/cl_parse.c:2489-2503`),
  where privileged commands are always refused and, with `cl_filterstuffcmd 1` (the default), so are filterable
  commands and names starting `cl_`, `gl_`, `r_`, `m_`, `hud_`, `joy_`, `con_`, `scr_`
  (`engine/common/cmd.c:828-856`, `cvar.c:51`). `slot10` is a client library command and passes. Nothing on the
  client was changed.
- **Tests:** `a_client_command_reaches_only_a_real_client_as_a_valid_line` (`csrs-game-synth/tests/net.rs`: nothing
  while loading, the two valid lines delivered reliably and in order, an unterminated and an empty line refused with
  C's message, nothing for a fake client, the world and no entity answered "not spawned"); the census test checks that
  slot 41 is implemented. `drive` in that file now finds the scripted client in any slot (a fake client takes slot 0
  in the new test).

### 6d-15. The playtest's conditions, the Rust server against C [verified, ran]

`e2e/s4/stufftext.sh <c|rust> <scenario> <run>` (output in gitignored `private/s6d/stufftext/`): one probe joins the
counter-terrorists and sends `buy`, then one scenario; each server under `--init`, 1-minute rounds. The game's commands
the probe read (probe seconds; besides the engine's own `fullserverinfo` at sign-on):

| Scenario | Rust | C |
|---|---|---|
| `kill` at 6 s | `slot10` at 6.051 and 6.791 | `slot10` at 6.041 and 6.734 |
| walking from 1 s (stays in the buy zone) | none | none |
| survives the round's expiry alone (`#Target_Saved`), 80 s | none | none |
| lifted out of the zone (`--nudge`, Rust only) | `slot10` at 8.339 | (no operator lift on C) |

Every server was still running at the end. Two `slot10` at a death on both servers: `BuyZoneIcon_Clear` leaves
`m_iMenu` as it was, so `Killed` sends one and the signal change after the death sends the second. The probe
does not run what it is sent; a real client's `slot10` can answer `menuselect 10`, which closes the server's menu,
so a browser may get one [inferred].
**A single player surviving the round's expiry calls nothing**: the round time default is 5 minutes, and the buy menu
left open only matters when the buy signal drops.

**Regression test** (`csrs-gamedll/tests/playtest.rs`, game data, in `scripts/gamedll-m1.sh`): one human
counter-terrorist with 1-minute rounds opens the buy menu, survives the round's expiry and respawn (no command), opens it
again and is moved out of its buy zone (one `slot10`), is moved back, opens it and dies by `kill` (two more), all
read by the client as `svc_stufftext`. The adapter reports 3 `ClientCommand` calls, nothing unsupported or refused,
no world error.

**Why the automated tests missed it:** every scripted purchase used an item command (`m4a1`, `ak47`: `combat.sh`,
`combat.rs`, `browser-duel.sh`), which never opens the buy menu, so `m_iMenu` stayed closed and `BuyZoneIcon_Clear`
had nothing to close. Players in the browser duels died, but never with the menu open. The rounds in 6c-17 had no
purchases. A human uses the menu first. The tests now include it.

### 6d-16. Bomb and grenades: one more missing slot found before play [verified, ran]

`csrs-gamedll/tests/objectives.rs` (game data, in `scripts/gamedll-m1.sh`), two headless clients on de_dust2 with a
10-second bomb timer:
1. the terrorist, placed in bomb site A with the C4 the game gave it, selects the C4 and holds attack: planted, then
   exploded (`Planted_The_Bomb`, `Target_Bombed`);
2. it plants again; the counter-terrorist, with the kit it bought, is placed by the bomb and holds `+use` at it:
   `Begin_Bomb_Defuse_With_Kit`, `Defused_The_Bomb`, `Bomb_Defused`;
3. the counter-terrorist buys an HE grenade, a flashbang and a smoke grenade and throws each at the terrorist, 200
   units away: the HE grenade hit it for 83 (and its thrower for 31: friendly fire is on in this test); the
   flashbang's `ScreenFade` reached the terrorist the frame after it went off; the smoke grenade burst.

**Its first run stopped at `pfnPointContents` (slot 45)**, which ReGameDLL calls for the C4 and the grenades, so the
first bomb plant of a manual session would have stopped the server too. Implemented as C: the table entry is
`SV_PointContents` (`sv_world.c:797-804`): the world's hull 0 plus the water brushes (`SV_WaterLinks`), currents
folded into water, a null vector `CONTENTS_NONE` (`:775-789`). The engine already had this (`csrs-world`
`Sv::point_contents`); `Query::point_contents` now takes `&mut self` so a failed world query is recorded (or stops the
server, 6d-3) like every other world query, instead of answering "empty" silently. The rest passed unchanged: no
unsupported or refused slot, no world error. The test's own fixes on the way were timing only: waiting for the next
round's start before each step, buying after the respawned player's buy zone signal (about half a second after the
round starts), and keeping the aim through the release (the game throws on the first command without attack, in that
command's direction).

**Slots still unimplemented that ReGameDLL can reach** (a static search of this build's call sites, so inferred
for reachability): `pfnCvar_DirectSet` (`timeleft` every second when `mp_timelimit` is set;
`multiplay_gamerules.cpp:2693`), `pfnChangeLevel` and `pfnIsMapValid` (the end of a map by time, rounds or win limit, or
a `trigger_changelevel`), `pfnClientPrintf` (the `fov` console command, `client.cpp:3553`), `pfnCreateFakeClient`
(bots), `pfnGetApproxWavePlayLen` (hostage voices, `hostage/hostage.cpp:1590`, so hostage maps stop), and
`pfnNumberOfEntities` (map-placed weapons respawning; none on de_dust2). None of them is reached on de_dust2 with
the default cvars; the playtest notes below say what to avoid.

### 6d-17. The browser's library errors and the menu hover sounds [verified unless marked]

- **"error loading dynamic library dlls/cs_emscripten_wasm32.so" and "... libvgui_support.so"**: the same two errors,
  at the same moment (4 to 6 s after the page loads, before any connection), with the C server and with the Rust
  server (runs `s6d-console-c` and `s6d-console-rust`, full console recorded, `CONSOLE_ALL=1`). Both come from the
  browser client's own engine at startup: `SV_Init` tries the game's server library for a listen server
  (`engine/server/sv_main.c:1091` -> `SV_InitGame`, `sv_init.c:728-750`, silent for multiplayer), and the VGUI
  loader tries `vgui_support` when the client library does not provide one (`engine/client/vgui/vgui_draw.c:318-347`).
  The web build ships neither. Not server related, and harmless to play.
- **Menu hover sounds**: the team and class menus are the client's menu library (`cl_dll/menu.cpp:270-310`, through
  `mainui_cpp`), which plays `media/launch_*.wav` on a focus change, falling back to `sound/common/launch_*.wav`
  (`3rdparty/mainui_cpp/BaseMenu.cpp:45-58`, `:1006-1030`; `controls/ItemsHolder.cpp:185`, `:261`). That is a local
  file, so the server has no part in it. The files exist in the game data (`valve/sound/common/launch_*.wav`) and in
  the staged manifest's file list, but **in none of its download sets** (`base`, `global` or any map's): the A0.7
  base set came from a session that joined by console commands and never hovered over a menu. With `local` or `r2`
  delivery, the mode the playtest instructions used, the files are therefore not in the browser's file system when
  the menu plays them [the missing sets verified; that this silences the menus is inferred]. With `zip` delivery
  they are present. A 30-second check that decides it: open the team menu once with `scripts/play-local.sh zip`. If
  the sounds play there, the fix is adding the seven `sound/common/launch_*.wav` (and `sound/ui/` files the menus
  use) to the base list, a staging change; the client stays unmodified.

### 6d-18. Playtest tooling [verified, ran]

- `scripts/play-monitor.sh` adds: ERROR (engine console errors that do not stop the server, such as a refused
  `ClientCommand`), HIT (each hit with weapon, damage and health left, from the game's log; `play-local.sh` sets
  `mp_logdetail 3`, which only affects logging), OBJ (bomb picked up, dropped, planted, defusing, defused; hostage
  events), round starts, RES every `RES_S` seconds (the server's CPU and memory from `docker stats`, the host's
  available memory) and MARK lines. Everything it prints is also appended to `private/play-monitor.log`.
- `scripts/play-mark.sh "note"` marks an anomaly: the wall-clock time to the millisecond, the note, the server's
  latest status line (server time, frames, longest frame gap) and its state, appended to `private/play-marks.log`
  (shown live by the monitor), with the last 400 log lines kept as they were in `private/play-marks/<time>.log`.
- Smoke test: monitor and mark against a Rust server container with a probe that bought, died and left; every line
  kind appeared, frame gaps 10.0 to 10.5 ms, server CPU 1 to 13 %, 45 to 47 MiB. HIT lines checked on a duel run
  with `mp_logdetail 3` (8 hits logged).
- Prediction corrections are the client's: in the game console, `developer 1; cl_showerror 1` shows red
  "prediction error: N units" and yellow "player teleported" lines at the top left
  (`engine/client/dll_int/cl_pmove.c:205-222`).
- The server binary `play-local.sh SERVER=rust` mounts is the working tree's
  `target/i686-unknown-linux-gnu/release/csrs-server`, rebuilt from `s4/task-6d` with these changes (not
  `stage/s4`'s build). It never passes `--duel`.

### 6d-19. Playtest notes (for the next manual session)

- **Start** (terminal 1): `SERVER=rust scripts/play-local.sh local de_dust2`. It starts the i686 `csrs-server --game
  library` (the unmodified ReGameDLL, fail-stop) under `--init` on `ws://localhost:27016/ws`, `csrs-assets serve` on
  127.0.0.1:8081 and the website on 127.0.0.1:8080. Open **http://localhost:8080/play** (as `localhost`, not
  127.0.0.1). Use `zip` in place of `local` to rule out on-demand delivery (the menu sounds, 6d-17). Extra cvars:
  `PLAY_CVARS="--cvar mp_freezetime=0 --cvar mp_startmoney=16000"`, for example.
- **Monitor** (terminal 2): `scripts/play-monitor.sh`. **Mark** (terminal 3): `scripts/play-mark.sh "what you saw"`.
- **Players:** up to 4 (`--maxplayers 4`). A second player is a second browser on this machine (a private window or
  another browser profile, so the two do not share stored settings [inferred]); the website and server listen on
  127.0.0.1 only. No bots: `bot_add` reaches `pfnCreateFakeClient`, which is not implemented, so it would stop the
  server.
- **Tested (automated):** joining, team and class menus, buying with item commands and opening the buy menu
  (`buy`), firing (M4A1, AK-47, USP), damage, kills, headshots, round ends by elimination and by time, the bomb
  (plant, explosion, defusal with a kit), HE, flashbang and smoke grenades, the buy menu closed on leaving the zone
  or dying. Your playtest adds what scripts cannot: buying through the menu's items, other weapons, defusing without
  a kit, movement over the whole map.
- **Avoid (would fail-stop; the monitor shows ALERT):** setting `mp_timelimit`, `mp_maxrounds` or `mp_winlimit`, or
  `changelevel` (map changes); the console command `fov`; `bot_add`; hostage maps (`cs_*`). Unknown paths may also
  stop the server: that is the design, and a mark plus the monitor's last lines is the report.
- **Known differences and limits:** the browser's two library-loading errors are normal (6d-17); prediction
  corrections show only on screen with `developer 1; cl_showerror 1`; the pistol-pose head aim (6d-6) is open.
- **Stop:** Ctrl-C in terminal 1 stops the website, the asset server and the game server (the server's container is
  removed when the script ends; the monitor ends by itself and prints the exit code). The monitor and marks stay in
  `private/play-monitor.log`, `private/play-marks.log` and `private/play-marks/`.

### 6d-20. Checks for this round [verified, ran]

- Clippy clean (host, i686 and fuzz targets; first run flagged the new test's doc list and two casts, fixed).
  Workspace tests: 102 binaries, 444 passed, 0 failed (new: the `client_command` engine test). `scripts/gamedll-m1.sh`:
  all passed, with `playtest` and `objectives` under both fills (`MALLOC_PERTURB_` 255 and 1).
- `experiments/synth-run`: the three targets' tick hashes identical to `df27fa7`. `scripts/wasm-check.sh`: ok.
- Miri on x86-64 (Stacked, Tree Borrows) and i686 (Stacked, Tree Borrows): no undefined behaviour; the kept 5a case
  still reported under Stacked Borrows, as designed.
- Valgrind on `client_net` (SSE2 library): passes; no invalid reads or writes; the same 5 uninitialised-value
  contexts. Definitely lost unchanged (83,579 bytes in 32 blocks); indirectly lost 7,695 in 368 and possibly lost
  4,772,477 in 256, against 4,771,816 in 373 and 8,356 in 251 in 6d-11: the same total (4,863,751 bytes in 656
  blocks), the large retained block classified the other way this run, as 6d-11 described.
- The i686 release `csrs-server` that `play-local.sh` mounts was rebuilt from this tree; `stufftext.sh rust kill`
  re-run on it: the same two `slot10`, the server running.
- **Commit on `s4/task-6d`:** part 10 (this round). Nothing pushed; `stage/s4` unchanged at `b16c299`.

### 6d-21. The second manual playtest: the server stopped at `pfnTraceHull` [verified, from the saved logs]

- **What the files show.** Three sessions, each ending with the same fail-stop line, `csrs-gamedll: the game library
  called pfnTraceHull (engine slot 34), which the adapter does not implement; stopping`, and the container's exit 134
  (the abort under `--init`, 6d-13). `private/play-monitor.log` covers sessions 1 and 2 (the monitor was not
  restarted for the third): the player spawned as the bomb carrier, and the stop came 10 to 20 s later (18:10:45
  spawn, 18:11:01 stop in session 2). Session 3: the marks "weapon art is missing in buy menu" (server time 36.3 s)
  and "game crashed" (67.6 s, container `exited exit 134`); the mark's log snapshot
  (`private/play-marks/20261213-181321-242.log`) has `Planted_The_Bomb`, then the stop as the player moved near
  (-1574, 2326, 36), bomb site B.
- **Cause.** A knife swing traces a line 48 units ahead and, when it hits nothing, a hull
  (`dlls/wpn_shared/wpn_knife.cpp:280-296` for the swing, `:492` for the stab; `UTIL_TraceHull` with `head_hull`).
  Swinging at the air is enough. The playtest list says "knife attacks" worked: a knife hit on a wall or a player
  needs only the line; the first miss stops the server.
- **Classification.** Another engine function the adapter lacked, not a regression: `pfnTraceHull` was one of the
  table's out-parameter stubs since M1, and no automated test swung a knife into the air (6d-16's audit listed
  generic stubs, not the out-parameter ones). Nothing in part 10 touched the knife's path.

### 6d-22. `pfnTraceHull` as C, and the playtest's sequence as a test [verified, code and runs]

- **Implementation** (`crates/csrs-gamedll/src/engfuncs.rs`, slot 34): the same shape as `pfnTraceLine`, with the
  hull number passed to the world's `trace_hull` (`csrs-world`, the query verified against recorded C queries since
  S3). As the pinned engine (`engine/server/sv_game.c:2130-2139` -> `SV_Move`, `sv_world.c:1335-1338`), `pHit` stays
  null on a miss (unlike `TraceLine`, which reports the world), and the globals' trace fields follow
  (`:940-941`). A null vector is a bad argument and a zeroed result, as `TraceLine`. Out-parameter stubs left: 32, 33,
  35, 37, 38, 77, 85, 86, 139 (6d-23: none reachable on de_dust2).
- **Regression test** (`crates/csrs-gamedll/tests/melee.rs`, step 10 of `scripts/gamedll-m1.sh`): a terrorist and a
  counter-terrorist on de_dust2 in one session. (1) The terrorist takes the knife and swings at the sky, primary
  then secondary: 4 hull traces. (2) It knifes the counter-terrorist placed in front of it: five `attacked ... with
  "knife"` lines (15 damage each). (3) Placed in bomb site B, it plants (`Planted_The_Bomb`), takes the knife and
  swings at the sky while strafing: 4 more hull traces. (4) The bomb explodes (`Target_Bombed`) and fires the site's
  target: site B's five crates (`func_breakable`, `tgt_b`) break, site A's five stay, and the next round restores all
  ten. Asserted: no unsupported or refused call, no bad argument, no failed world query, the hull traces in steps 1
  and 3, the log lines, the crate counts. Without the slot it would stop at step 1's first swing, as the playtest
  did [inferred from the network run below; the test was written after the fix].
  A broken crate stays an entity, no longer drawn and not solid, so the next round can restore it
  (`dlls/func_break.cpp`, `CBreakable::Die`); the test counts standing crates by those two fields.
- **Over the network, against C** (`e2e/s4/stufftext.sh <c|rust> knife`, new scenario: the probe takes the knife at
  3 s and holds attack from 5 to 7 s with the spawn's view): the Rust server before the fix stopped (exit 134, the
  same line); after it, running (exit 0), as C.

### 6d-23. Which missing slots normal play can still reach [verified, static, ReGameDLL call sites]

Every slot the adapter does not implement (fail-stop) or stubs (out-parameter stubs, also fail-stop), against the
library's call sites (`dlls/`, `game_shared/`, `pm_shared/`; macros from `dlls/enginecallback.h`), each site read for
its condition:

| Reached by | Slots |
|---|---|
| Nothing (no call site) | 32 TraceToss, 37 TraceSphere, 86 CRC32_Init, 139 GetPlayerStats, and the other slots with no sites |
| Code that cannot run here | 80 ClientPrintf (the `fov` command's body is `#if 0`, `client.cpp:3547-3554`), 94 CrosshairAngle (auto-aim deflection always zero, `player.cpp:8135-8213`), 114 BuildSoundMsg (no callers of `EMIT_SOUND_MSG`/`STOP_SOUND_MSG`), 15 GetEntityIllum (no caller of `Illumination`), 78/79 (save and restore), 149-151 (the tutor: `tutor_enable` is not a server cvar), 132-135 (delta encoders and group traces: the engine uses its own encoders; CS sets no `groupinfo`) |
| A time, frag or round limit, or a map vote | 137 Cvar_DirectSet (only with `mp_timelimit` or `mp_fraglimit` set, `multiplay_gamerules.cpp:2684-2694`, `:2763-2770`), 6 ChangeLevel, 110 IsMapValid, 118 Info_RemoveKey (the map cycle) |
| Hostage maps | 11 MoveToOrigin, 33 TraceMonsterHull, 147 GetApproxWavePlayLen |
| Bots | 103 CreateFakeClient, 104 RunPlayerMove, 146 GetFileSize (navigation files) |
| Map entities de_dust2 lacks | 35 TraceModel (players inside a brush volume: `trigger_changelevel`'s touch, `triggers.cpp:1388`, and `game_zone_player`, `maprules.cpp:443`), 105 NumberOfEntities (map-placed weapons that respawn, `multiplay_gamerules.cpp:4225-4230`), 18 EntitiesInPVS (`trigger_changelevel`'s list, `triggers.cpp:1523`), 97 EndSection (`triggers.cpp:2113`, `:2146`) |
| Models' bones and attachments | 77 GetBonePosition, 85 GetAttachment (`animating.cpp:143-148`: no caller in the library) |

With the defaults the Rust play server uses (all limits 0; it reads no `server.cfg`), no row but the first two is
reachable on de_dust2. The next playtest's notes (6d-26) keep the limits, bots and hostage maps out.

### 6d-24. Buy-menu art and menu sounds: the staged sets, against zip and the C server [verified, ran]

- **The servers are not involved.** The resource list the Rust server sends at sign-on is identical to C's: 547
  entries in the same order (the probe's `ResourceList` from the `knife` runs on both), and every manifest file in it
  is in a set. Both are client-side files no server names.
- **Cause.** The browser loader fetches `sets.base`, `sets.global` and the map's set before the engine starts, then
  the server's list; a file the engine opens later that is in none of them is absent (no per-file fallback in the
  loader, `game/client/src/manifest-assets.ts` in the fork). `sets.base` came from one A0.7 session that pressed `b`
  but never focused a buy-menu item nor a menu entry: of `cstrike/gfx/vgui/*.tga` it caught 7 of 56; of the menu
  sounds none. The buy menu shows `gfx/vgui/<weapon>.tga` (`3rdparty/mainui_cpp/menus/client/BuyMenu.cpp:429`); the
  menus play `media/launch_*.wav`, else `sound/common/launch_*.wav` after a `FileExists` check
  (`BaseMenu.cpp:45-58`, `:1017-1028`).
- **Audit, broad not per file.** A scan of the client-side sources (`game/cs16-client` with `mainui_cpp`,
  `game/engine`, `game/client/src`) for every path literal and path template (`"gfx/vgui/%s.tga"`,
  `"sprites/%s.txt"`, `"sprites/%d_train.spr"`), resolved against the manifest (also under `sound/`), each hit outside
  the sets read for when it runs. Besides the two above it found: `sprites/weapon_shieldgun.txt` (sent in WeaponList
  when a shield is bought, `dlls/player.cpp:3409`), `observer.txt`, `autobuy.txt`/`rebuy.txt` (`cl_dll/ammo.cpp:987`,
  `:1012`), the controls menu's key lists, another player's shotgun reload sound (`cl_dll/hud/radio.cpp:79-86`),
  muzzle flash type 3 (`cl_dll/entity.cpp:255-273`), the kill sound's default, weather and vehicle files, the train
  HUD sprite and the main menu's animated banner. Not needed: the 320-pixel HUD rows (the client's resolution is
  always 640, `cl_dll/hud.cpp:475`, and every 640 row's sprite is in a set), Half-Life's own events (`ev_hldm.cpp`,
  removed from the build, `cl_dll/CMakeLists.txt:18`), per-map files the map sets already hold (overviews, briefings).
- **Fix: a rule list from the source.** `crates/csrs-assets/rules/client-base.txt` lists those files, mostly as
  patterns (`cstrike/gfx/vgui/*.tga`), each with its source line; `csrs-assets base` now takes several lists and
  patterns (`*` within one directory; a pattern matching nothing fails, so a stale rule is caught). Applied with the
  A0.7 list: `sets.base` 130 -> 223 files, 6.6 -> 17.5 MB (1.7 MB more over the wire, gzip). Staged locally as
  `m/20261214T015458Z.json` (`csrs-a0-stage`; every object was already staged). **R2 is unchanged**: `r2` delivery
  still serves the old sets until that manifest is uploaded, which needs your go-ahead.
- **Checked in the browser** (`e2e/a0/run.sh menus`, new: the C server, headless Chromium at 4000 MB, team, class,
  then the buy menu's categories with focus moved by arrow keys and the mouse; the page records files read and failed
  opens). With the new sets the buy menu shows the weapon images (screenshot `e2e/a0/out/menus-2/m3.png`: the AK-47
  in the rifles menu), all seven `launch_*.wav` are read, and every `gfx/vgui` image the menu loads is present; no
  failed open of a file the game data has (only `decals.wad`, opened a moment later). The same short walk on `zip`
  and on the staged sets reads the same 620 files; zip reads 23 more, the texture WADs the engine mounts at start for
  their directories, which A0.7 left out on purpose (`private/base/excluded-wads.txt`). The long walk does not fit a
  4000 MB browser on the zip path (it stalled at the cap); on the staged path it opened 745 files, none missing.
- **Inferred, not checked:** that the menu sounds were silent and the art missing for the same reason with the C
  server under `local` delivery (the sets were the same; the playtests ran Rust only).

### 6d-25. Diagnostics that survive a crash [verified, ran unless marked]

- **Server log and exit state.** `scripts/play-local.sh` now writes `private/play-logs/<time>-<server>-<mode>/`:
  `run.txt` (mode, server, map, start, the staged manifest), `server.log` (the container's log streamed from its
  first line, so a crash keeps every line), `exit.txt` (status, exit code, OOM flag, error and times, read before the
  container is removed) and, for `local`, `assets.log` (that run's asset requests). The C server's container is no
  longer `--rm`, so its exit state is kept too. Ran with `SERVER=rust ... local` for 70 s, stopped by Ctrl-C: the
  folder held all four files, `server.log` from the server's first line, `exit.txt` `exited exit 143` (the cleanup's
  `docker stop`; a fail-stop is 134), and no container was left [the C variant not run].
- **Monitor across restarts.** `scripts/play-monitor.sh` no longer ends with the first container: it waits for the
  next running container of that name and follows it under a `SESSION` line. Tested with two throwaway containers
  run one after the other (an ALERT and exit 3, then exit 0): both sessions followed, both exits reported.
  `MONITOR_LOG` redirects its file (used for that test).
- **Browser console.** `scripts/play-browser.sh` starts a Chromium browser on its own profile with
  `--enable-logging --v=0`, which writes every console message (log, error, uncaught exceptions) to
  `chrome_debug.log` in the profile as it happens [verified with the Playwright image's Chromium]. The browser
  rewrites that file at its next launch [verified], so the script copies it to `private/play-logs/browser-<time>.log`
  when the browser exits, saves a leftover from an earlier launch first, and `play-browser.sh save` copies it
  mid-session. On this machine it picks Edge on the Windows side; that Edge honours the same flag is inferred (it is
  Chromium-based; not launched here). The client is unchanged. Without the script: DevTools' console with "Preserve
  log", then "Save as..." before closing the tab.

### 6d-26. Playtest notes for the third manual session

- **Start.** Terminal 1: `SERVER=rust scripts/play-local.sh local de_dust2` (it prints its diagnostics folder,
  `private/play-logs/<time>-rust-local/`). Terminal 2: `scripts/play-monitor.sh` (start it once; it now follows
  each new server by itself). Browser: `scripts/play-browser.sh` (terminal 3; opens http://localhost:8080/play in a
  separate Edge profile whose console log is kept), or your own browser on **http://localhost:8080/play**. Mark
  anomalies with `scripts/play-mark.sh "note"`. Use `local`, not `r2`: R2 still has the old sets (6d-24).
- **First minute, the two fixes.** Open the buy menu and move over the items: each weapon's picture should show, and
  menu entries should click and chime as the focus moves. Swing the knife at the air, primary and secondary: the
  server should keep running.
- **Still untested by hand:** HE, flashbang and smoke grenades (thrown at walls and at a second player if you have
  one); the bomb's explosion (stay away; the crates at the site should break, and come back next round); defusing,
  with and without a kit (a second browser as the other team, or let a round run out); several round transitions
  (at least five rounds, both wins and a draw by time); extended play (20 minutes or more, watching the monitor's GAP
  and RES lines); the shield (CT pistols menu) and its HUD icon; other weapons than M4A1, AK-47 and USP.
- **Avoid** (still fail-stop, 6d-23): `mp_timelimit`, `mp_maxrounds`, `mp_winlimit`, `mp_fraglimit`, `changelevel`
  or a map vote; `bot_add`; hostage maps (`cs_*`); maps other than de_dust2 (their entities are not audited).
- **Afterwards, the report:** the `private/play-logs/` folders of the session (server log, exit state, asset
  requests, and `browser-<time>.log` if you used the launcher), plus the marks. If the browser misbehaves without a
  server stop, run `scripts/play-browser.sh save` before closing it.

### 6d-27. Checks for this round [verified, ran]

- Clippy clean (host, i686, fuzz targets). Workspace tests: 103 binaries, 445 passed, 0 failed (new: the base lists'
  pattern test in `csrs-assets`; `melee` is i686-only). `scripts/gamedll-m1.sh`: all passed, `melee` under both fills.
- `experiments/synth-run`: the three targets' tick hashes identical to `df27fa7`. `scripts/wasm-check.sh`: ok.
- Miri on x86-64 (Stacked, Tree Borrows) and i686 (Stacked, Tree Borrows): no undefined behaviour; the kept 5a case
  reported under x86-64 Stacked Borrows, as designed. The adapter's unit tests now drive slot 35 (TraceModel) as the
  stub example, and assert slot 34 implemented.
- Valgrind, SSE2 library. `client_net`: passes; no invalid reads or writes; the same 5 uninitialised-value contexts;
  definitely lost unchanged (83,579 bytes in 32 blocks), indirectly 7,511 in 367 (7,695 in 368 in 6d-20), possibly
  4,772,477 in 256 (unchanged). `melee` (new, 13.5 minutes under Valgrind): passes with the same step frames; no
  invalid reads or writes; 5 uninitialised-value contexts, all first in the library's `CHalfLifeMultiplay::Think`
  (upstream); definitely lost 18,044 bytes in 29 blocks, the adapter's process-lifetime allocations (the adapter, its
  config, C strings it keeps, the library handle) and the library's own; no frame in the TraceHull path.
- The i686 release `csrs-server` was rebuilt with `pfnTraceHull` (18:25); `stufftext.sh rust knife` ran on it
  (running, as C), and `play-local.sh` mounts it (its `run.txt` records the build time).
- `scripts/hygiene.sh` clean. **Commit on `s4/task-6d`:** part 11 (this round). Nothing pushed; `stage/s4` unchanged
  at `b16c299`; R2 unchanged.

## Task 6e: the remaining S4 requirements (after M3, D31)

Branch `s4/task-6e` from `stage/s4` at `e00b2bc`. The plan's remaining S4 work (BUILD-PLAN S4 task 7, the outstanding
requirements under M3, M4, task 8 and PT phase 2), in parts, each committed; the stop is the S4 completion review.

### 6e-1. M3 accepted; task 6d integrated [verified]

- The owner's third manual playtest at `e00b2bc`: over 20 minutes and five round transitions with no stop, no
  disconnection and no noticeable prediction corrections; the restored buy-menu art and menu sounds, knife swings at
  the air, HE, flashbang and smoke grenades, the bomb's plant and explosion, and positional audio confirmed. Not tested
  by hand: the crates' restoration and defusing (with and without a kit). One new observation: radio voices cut short
  (6e-3). M3 accepted as complete (D31).
- Integration: `stage/s4` (`b16c299`) is an ancestor of `s4/task-6d` (12 commits ahead, none behind), and
  `git fetch . s4/task-6d:stage/s4` fast-forwarded it to `e00b2bc` (a fast-forward only; the 12 commits unchanged,
  first-parent chain of 12). The saved session (`private/play-logs/20261214-214243-rust-local/`): one player
  (terrorists), five `Round_Start`, a plant and `Target_Bombed`, two `Target_Saved`, a round draw; the server stopped by
  the launcher's own Ctrl-C (exit 143), not by a fault.

### 6e-2. The staged manifest on R2 [verified, ran]

With the owner's approval (D31), with `cf` and its existing login, as in session 6:
- **Before.** The bucket held `m/20261207T111002Z.json`, `m/20261207T121832Z.json` and `m/latest.json` (naming
  `…121832Z`), and 4,887 objects under `a/`. The new manifest (`m/20261214T015458Z.json`, the client-side base set of
  6d-24) names 4,887 distinct objects: every one already in the bucket, with the same size, and none extra. All 4,887
  bucket ETags equal the MD5 of the staged object (single-part uploads), and every staged object's content
  (gunzipped where stored with gzip) has the SHA-256 and size the manifest gives. No object needed uploading.
- **Rollback kept.** The previous pointer was downloaded first (`private/backups/r2-latest.json.before-20261214T015458Z`,
  its MD5 equal to the bucket's ETag); the previous manifests stay in the bucket (build manifests are immutable and
  never deleted). Rolling back is one upload of that file as `m/latest.json`.
- **Upload.** A dry run, then the manifest (1,075,833 B; the returned ETag equals the local MD5), checked through the
  asset host (HTTP 200, `Cache-Control: public, max-age=31536000, immutable`, CORS for `http://localhost:8080`, bytes
  identical); then the pointer last (ETag equal; through the host `max-age=60`, not edge-cached, bytes identical).
- **After, through the asset host:** every object of the base set and the `de_dust2` set (239 distinct) answers 200
  with the manifest's SHA-256 and stored size, no `Content-Encoding`, and the CORS header. (Python's default client is
  refused with 403 by the zone's bot protection; curl is not.)
- Not done: a browser session in `r2` mode. The radio fix (6e-3) makes a newer manifest, staged locally only.

### 6e-3. Radio voices cut short [verified, ran unless marked]

**The path** [verified, source]: the game sends a radio call as the user message `SendAudio` (sender, an `MRAD_`
sentence name, pitch; `dlls/player.cpp:468`, the round end's broadcast at `dlls/multiplay_gamerules.cpp:188`, the
round start's at `:2787-2850`), and the client plays it itself (`cl_dll/hud/radio.cpp:47-53`) as a sentence on the
local player's entity, channel `CHAN_NETWORKVOICE_END + 1` (`engine/client/dll_int/cl_game.c:3093-3098`). Nothing
else in the client or the engine uses that channel; a sound on the local player's entity is never attenuated
(`engine/client/sound/s_main.c:567-575`); a new sound replaces one only on the same entity and channel, or by taking
the dynamic channel with the least time left when all 64 are busy (`s_main.c:348-421`).

**Server side, against C** (`e2e/s4/stufftext.sh <c|rust> radio`, new; `timeline.py`, new): one probe sends `roger`,
`go`, `coverme`, buys an HE grenade and throws it. Both servers send one `SendAudio` per call with the same sentence
and pitch 100 (`MRAD_ROGER`, `MRAD_GO`, `MRAD_COVERME`, `MRAD_FIREINHOLE`), no `svc_stopsound`, no duplicate, and the
same sounds on the same entities and channels (the random picks among pain and explosion sounds differ, as random
draws). `stufftext.sh … freeze` (mp_freezetime 3, a death, the next round's start): the round draw's and the round
start's `SendAudio` as C; the round end's messages come in one frame on Rust where C spreads them over two (20 ms),
which touches no radio channel.

**Client side, measured** (`e2e/a0/page.html` `audio=1`, new: the level of every block the page's audio graph
renders; `drive.mjs` verb `audio:`; `e2e/s4/audio-levels.py` and `audio-match.py`, new: the recording against a WAV's
own envelope). One headless browser, staged delivery, each server:

| Session | C | Rust |
|---|---|---|
| `roger`, `coverme` (manifest `…015458Z`) | silent (the 50 ms console click only) | silent (the same) |
| `go` (`radio/com_go.wav`, 1.33 s) | the whole clip (correlation 0.959) | the whole clip, the same envelope |
| round start while moving (`letsgo.wav`, 1.38 s; mp_freezetime 4, `+forward`) | whole but for 2 of 65 loud blocks (a 25 ms dropout) | the whole clip (0.986) |
| `roger`, `go`, `coverme` with the radio files in `sets.base` (manifest `…052114Z`) | | each the whole clip (0.96) |

**Cause found: an asset gap, the same on both servers.** Of the 42 radio word files the sentence table names, the
delivered sets held 6 (`com_go`, `letsgo`, `locknload`, `moveout`, `rescued`, `rounddraw`: the A0.7 traces' round
starts and draws); every other radio call (affirmative, cover me, fire in the hole, bomb planted, the team-win calls,
and so on) found no file and stayed silent. Sentence words are resolved by the client, so they are in no server
resource list. `e2e/a0/sentence-sets.py` (new) counts what a manifest delivers per sentence group: the radio group is
now 42 of 42; the other groups (Half-Life's scientists, grunts, Barney, the door-lock voices) are not reachable here
(`CBasePlayer::SetSuitUpdate` is empty, `dlls/player.cpp:5205-5208`; none of the 25 traced maps sets a `!` sentence
or a `locked_sentence`; the map analysis skips `!NAME` values, `crates/csrs-assets/src/deps.rs:262-266`, so a map that
does would need that resolved).
- **Fix:** one rule, `cstrike/sound/radio/*.wav`, in `crates/csrs-assets/rules/client-base.txt` with its sources.
  `sets.base` 223 → 262 files (18,744,424 B); staged locally as `m/20261215T052114Z.json` (no new objects), the
  previous local pointer kept (`private/backups/latest.json.before-radio`).
- **Not reproduced:** a delivered radio voice cut short. Every delivered clip played whole on both servers, also at a
  round start with the player moving [verified]. What the owner heard [inferred, not settled]: most likely the calls
  whose file was missing (silent) next to the few that played; possibly something only real play shows (many sounds
  at once filling the 64 dynamic channels, a stalled frame starving the audio callback). Kept open as an S4
  compatibility item for the next manual session, with the radio called from the radio menus and a mark at each cut.

### 6e-4. Defusing with and without a kit, in process [verified, ran]

The third playtest did not try defusing, so `crates/csrs-gamedll/tests/objectives.rs` gained a fourth round: after the
grenades the counter-terrorist dies (`kill`, which drops its kit; `mp_c4timer` raised to 25 for the next round, read
at its start), and in the next round defuses a third bomb without a kit. Steps reached (frames):
`Join 432, Plant(1) 924, Explode 2428, Plant(2) 2920, Defuse(kit) 3984, Grenades 5785, KitLoss 6307, Plant(3) 6799,
Defuse(no kit) 8364`. The game logged `Begin_Bomb_Defuse_With_Kit` and `Begin_Bomb_Defuse_Without_Kit`; the defusals
took 501 and 1,001 frames (5 and 10 s at 100 frames a second, `CGrenade::Use`); no unsupported or refused call, no
world error; under both memory fills (`MALLOC_PERTURB_` 255 and 1) in `scripts/gamedll-m1.sh`. Not covered: the
browser's own defuse (the progress bar, the sounds), which needs a manual session.

### 6e-5. Level changes the game asks for, with players [verified unless marked]

**What C does** [verified, source]. `pfnChangeLevel` (`sv_game.c:1354-1384`) ignores an empty name or an inactive
server and passes one request per map load (`static last_spawncount`) to `SV_QueueChangeLevel` (`:707-768`): the
extension stripped, `SV_MapIsValid` (`:893-944`: the BSP opens and passes `Mod_TestBmodelLumps`, else "changelevel:
%s is invalid or not supported" or "changelevel: map %s doesn't exist"), no smooth transition in multiplayer,
`SV_SkipUpdates` (`sv_frame.c:905-920`: the spawned clients get no message that frame), then `COM_ChangeLevel`, which
the host loop runs before its next frame (`common/host_state.c:109-133`, `:196-199`). `SV_ChangeLevel`
(`sv_save.c:2036-2104`) inactivates the clients (`sv_frame.c:929-960`: spawned to connected, buffers cleared), sends
each `svc_stufftext "reconnect\n"` twice as unreliable netchan data (`SV_FinalMessage`, `sv_main.c:1104-1142`), loads
the map, and clears every connected client's netchan at activation (`Netchan_Clear`, `net_chan.c:385-436`;
`sv_init.c:630-640`). The CSJS client answers `reconnect` by disconnecting and connecting again from `getchallenge`
(the CSJS change, `cl_main.c:1966-1971`). ReGameDLL asks for a level change at the end of a map by time, rounds or
wins, after `mp_chattime` (`CheckGameOver`, `multiplay_gamerules.cpp:2626-2660`; `ChangeLevel`, `:4912-5048`), by map
vote (`:4843`) and from a `trigger_changelevel` (`triggers.cpp:1375`); it reads the map cycle with `pfnIsMapValid`,
`GET_KEY_VALUE` and `REMOVE_KEY_VALUE` (`:4530-4600`), and sets `mp_timeleft` and `mp_fragsleft` once a second with
`pfnCvar_DirectSet` while a limit runs (`:2693`, `:2769`).

**Implemented:**
- Adapter slots 6 `ChangeLevel`, 110 `IsMapValid` (`MAP_IS_EXIST`), 118 `Info_RemoveKey` (in place on the game's
  buffer, byte for byte as `common/infostring.c:230-284`: the first key that *begins with* the name, C's prefix
  compare, is cut out) and 137 `Cvar_DirectSet` (`common/cvar.c:697-727`: a variable the engine does not hold is
  registered from the game's struct first; a null value prints C's message and changes nothing). `InfoKeyValue` now
  reads any string the game passes, as C's `Info_ValueForKey` does (it refused buffers the engine had not given out:
  the map cycle's rules are the game's own), and reads it as C does (`infostring.c:186-226`: the leading backslash
  optional, keys compared exactly; it ignored case before). The adapter's `info_set` stays simplified (documented).
- `csrs_game::Context::change_level` and `is_map_valid`; the engine's `game_change_level` (the once-per-load gate),
  `queue_change_level` (C's checks and messages, `SV_SkipUpdates`), `map_flags` (the BSP header check reduced to the
  version and the lump bounds [inferred to agree on the game's maps]), `inactivate_clients` and `run_level_change`;
  `NetServer` runs a queued change at the start of its next frame: inactivation, `reconnect` twice, the map from the
  game data, then `Netchan::clear` (new, `csrs-netchan`, with a test) on every connected channel; a client flagged by
  `SV_SkipUpdates` gets no message that frame.
- **Engine variables the game reads by name were missing** (found because the game never read its map cycle: it read
  `mapcyclefile` as "", then passed an uninitialised name to `IsMapValid`, `multiplay_gamerules.cpp:4912-5034`, and
  fell back to `de_dust`). A search of every `CVAR_GET_*` name in ReGameDLL against both registries found seven more
  that C's engine registers (`sv_main.c:71-72`, `:120-123`, `:944`, `:950`) and this one did not: `mapcyclefile`,
  `motdfile`, `lservercfgfile`, `suitvolume`, and `violence_hblood`, `violence_ablood`, `violence_hgibs`,
  `violence_agibs`. **The last four mattered in play:** read as 0, they made `UTIL_ShouldShowBlood` false
  (`util.cpp:1013-1029`), so hits drew no blood, and no gibs [inferred from the source; not yet seen in a browser].
  All eight are registered now with C's defaults. The four names left (`room_type`, `sv_language`, `tutor_enable`,
  `voice_serverdebug`) are not engine variables in C either.
- **The map's CD track.** C sends `cd loop %3d` to the first client that spawns after the game set
  `globals->cdAudioTrack` (worldspawn's `sounds` key, `world.cpp:463`; `sv_client.c:1366-1371`), and clears it; the
  engine never read it. Now `Game::take_cd_audio_track` (the adapter reads and clears the global) and `net_spawn`
  writes it first in the spawn message, as C. `de_inferno` names track 1.
- **Hosts and tools.** `csrs-server --game-dir <folder>`: a folder searched before the root, as the C server searches
  its own `cstrike/` before `-rodir` (the CSJS image keeps `server.cfg` and `mapcycle.txt` there,
  `server/defaults/cstrike/`); the engine runs no `server.cfg`, so its settings go in `--cvar`. The probe now sends
  `disconnect` as C's client does (`CL_SendDisconnectMessage`: at once, three times as unreliable netchan data, then no
  channel); it queued it for its next tick, so the binary's immediate `getchallenge` could go first. `csrs-probe` sends
  its `--cmd` commands again after each sign-on and reports its `activations`.

**Tests.**
- `crates/csrs-gamedll/tests/map_change.rs` (new; in `scripts/gamedll-m1.sh`, both fills): ReGameDLL on de_dust2 with
  two headless clients, `mp_timelimit` 0.1, `mp_chattime` 1, and a map cycle laid over the game data (`de_inferno` with
  `minplayers`/`maxplayers` rules and one command, then `de_dust2`). The game set `mp_timeleft` 15 times, checked three
  map names, removed both rule keys, asked once for `de_inferno` ("CHANGE LEVEL: de_inferno", "RULES:
  \mp_friendlyfire\1"); the level changed at the next frame, both clients read `reconnect`, signed on again 38 frames
  later with new user ids, joined their teams and played; no unsupported or refused call, no bad argument, no world
  error. The rule's command went to `pfnServerCommand`, kept and not run (no command buffer, a known limit).
- Over the network against C (`e2e/s4/stufftext.sh <c|rust> mapchange`, new scenario: the same map cycle, without the
  command, and `mp_timelimit` 0.25 on both, through the test's own `server.cfg` and `mapcycle.txt` mounted over the C
  image's and `--game-dir`/`--cvar` for Rust). Runs `private/s6d/stufftext/c-mapchange-1`, `rust-mapchange-2`. Both
  servers end each map after 15 s and go `de_dust2` → `de_inferno` → `de_dust2` (C, which started 4 s earlier, once
  more to `de_inferno`); at each change the probe read `reconnect`, signed on again and walked on the new map (C 4
  sign-ons, Rust 3 in the window). Per sign-on, the stufftexts are the same (`reconnect`, `fullserverinfo`, and on
  `de_inferno` `cd loop   1`, which Rust lacked before the fix above, run `rust-mapchange-1`), and the message types in
  the 3 s after each `svc_serverdata` are the same; only the counts of per-frame messages (and `ReqState`, a periodic
  user message, and one `Geiger`) differ, with the sign-on's timing [inferred].
- `scripts/gamedll-m1.sh`: all passed (M1, two maps and the level changes against C under both fills, after the new
  variables); `scripts/clippy.sh` clean; workspace tests pass; `scripts/wasm-check.sh` passes.

**Limits kept** [verified, source]: no command buffer (a map cycle line's commands and `exec` are not run); no smooth
transition (`trigger_changelevel` with a landmark in single player, refused with a message); bots are not dropped at a
level change (C drops them; none run here yet). The CSJS server's own map cycle is `de_dust2` alone with
`mp_timelimit 0`, so it changes level only on an operator's `changelevel` or a vote.

### 6e-6. Hostage maps: the game's file system, monster hull traces, a rescue and a kill [verified unless marked]

**What was missing.** On a hostage map the server would have stopped twice before a hostage could move:
- **`g_pFileSystem`.** ReGameDLL opens `<working directory>/filesystem_stdio.so` while it takes the engine's table
  (`FileSystem_Init` from `GiveFnptrsToDll`, `public/FileSystem.cpp:25-60`; `Sys_LoadModule` in
  `public/interface.cpp`), asks its `CreateInterface` for `VFileSystem009` and keeps the object. The C server ships
  Xash's (`engine/filesystem/VFileSystem009.cpp`). Under the Rust engine there was no such file, the pointer stayed
  null, and the first hostage's spawn reads through it when `hostage_ai_enable` is set (`dlls/hostage/hostage.cpp:299`;
  the bots' chatter calls it too, `dlls/bot/cs_bot_chatter.cpp:630`). Ran: with `hostage_ai_enable 1` and no library
  the test process dies with SIGSEGV; with the library it passes.
- **`pfnTraceMonsterHull`** (slot 33): every classic hostage checks its path with it (ran: the first hostage test
  stopped there).

**The game's file system: `crates/csrs-fs-stdio` (new).** A `cdylib` built for i686 (`libcsrs_fs_stdio.so`).
- Its `CreateInterface` answers as Xash's does (`VFileSystem009.cpp:506-532`): the object for `VFileSystem009` with
  `IFACE_OK`, otherwise null with `IFACE_FAILED`.
- The object follows the Itanium C++ ABI for `IFileSystem : IBaseInterface` (`public/FileSystem.h:86-202`,
  `public/interface.h:34-40`): a table of 55 entries, the two destructors of the virtual destructor, then the 53
  methods in declaration order, with `FileExists` at entry 9. On i386 `this` comes first, `cdecl`.
- `FileExists` is the only method ReGameDLL calls (`grep` of `g_pFileSystem->` in `dlls/` and `game_shared/`). It asks
  the host through a callback the adapter installs (`csrs_fs_install`). Every other entry stops the process with the
  method's name, as unsupported engine functions do.
- **`crates/csrs-gamedll/src/fs.rs` (new).** `Config.filesystem` names the library. The adapter copies it as
  `filesystem_stdio.so` into a private temporary folder, opens it first and installs the callback. It then gives the
  game its table with that folder as the working directory, so the game's own `dlopen` of the same path gets the same,
  already set-up copy. The working directory is restored at once and the folder removed. The callback answers from
  the engine's resources (`Context::file_size`, new), as Xash's `FileExists` searches every search path with the
  slashes fixed (`VFileSystem009.cpp:171-175`). Outside an engine call it answers false, with a note.
- **`unsafe` boundary.** This is a third crate with `unsafe` besides `csrs-gamedll` (the rule in
  `docs/game-interface.md` is updated). It is unavoidable because the game must `dlopen` a separate shared object.
  Its only working method calls back into the adapter.
- **`csrs-server --fs-stdio <path>`.** By default it uses `libcsrs_fs_stdio.so` beside the executable, and warns if
  there is none. `scripts/play-local.sh` and `e2e/s4/stufftext.sh` mount the library. The other e2e harnesses
  (de_dust2 regressions) run without it and print the warning.

**`TraceMonsterHull`** (slot 33, `sv_game.c` `pfnTraceMonsterHull`): the entity's own `mins`/`maxs` swept from `v1` to
`v2` (`SV_Move`) with the entity's `FL_MONSTERCLIP`, the ignore flags as `TraceLine`'s (`ignore_glass` in bit 8),
the result copied to the globals. The return value is C's: 1 when the trace is all solid or stopped short. An invalid
edict returns 0 and leaves the result unwritten, as C does. New `Context::trace_monster_hull`; the out-parameter
stubs are down to 8.

**`GetApproxWavePlayLen`** (slot 147): implemented as `Sound_GetApproxWavePlayLen`
(`common/soundlib/snd_utils.c:85-120`). It returns 0 for a missing file, for one shorter than the 36-byte
`wavehdr_t`, or for one without `RIFF`/`WAVE`/`fmt `. Otherwise it is the file length less 128 bytes over
`nAvgBytesPerSec`, using C's two float formulas. A unit test covers both formulas and the three zero cases. It is not
reached in these runs (below).

**What reaches the hostage paths on this data** [verified, source and ran]:
- `hostage_ai_enable` defaults to 0 (`hostage.cpp:31`). Set to 1, each hostage's precache asks `FileExists` for
  `models/hostageA.mdl` (B, C, D). These are Condition Zero models, absent from the game data, so the game sets the
  variable back to 0 and uses the classic hostages (`hostage.cpp:272-307`). Ran: one `FileExists` call, answered
  false, and `hostage_ai_enable` read 0 at the end. The hostage voice lengths (`hostage.cpp:1586-1590`, at
  `ServerActivate`, after the precache) and the new hostages' navigation (`player.cpp:4313`, which needs a `.nav` file;
  the game data has none) are therefore not reachable here. `GetApproxWavePlayLen` stays reachable through the bots'
  chatter.
- **`hostage.mdl`'s sequence groups** (the 6d-2 concern): the model has 129 sequences, 88 of them in the external
  groups 1-8 (`hostage01.mdl` to `hostage08.mdl`), all Half-Life scientist animations (`lying_on_back`, `pondering`,
  ...). Read from the model's header with a local script; nothing written to the repo. The classic hostage asks only
  for activities by number (`ACT_IDLE`, `ACT_WALK`, `ACT_RUN`, flinches and deaths; `hostage.cpp:226-826`). In this
  run no sequence-group load was reached: the run finished with no unsupported call, and `Mod_LoadCacheFile` is not an
  engine function the game can call. Whether any death or flinch activity maps into groups 1-8 was not checked
  per sequence [open; the run's deaths did not stop the server].
- **`MoveToOrigin`** (slot 11): its only call site is `UTIL_MoveToOrigin` (`dlls/util.cpp:176-181`), which is `NOXREF`
  and has no caller. Not reachable.

**Physics checked against C on the way.** `physics_step` (`crates/csrs-engine/src/phys.rs:1305`) links a moving
`MOVETYPE_STEP` entity with touches (`link_touch`) at the end of its move, as `SV_Physics_Step` does
(`SV_LinkEdict(ent, true)`, `sv_phys.c:1555-1680`). When it is not moving it only retouches under `force_retouch`, also
as C. So a hostage placed into a trigger without moving does not touch it in either engine [verified, source]. The
test therefore lets the hostage walk into the rescue zone.

**Test: `crates/csrs-gamedll/tests/hostages.rs`** (new; in `scripts/gamedll-m1.sh`, both fills, after building
`csrs-fs-stdio`). ReGameDLL on cs_office with two headless clients, a counter-terrorist and a terrorist. The four
`hostage_entity`s are found in the entity lump. The steps:
1. the counter-terrorist is placed beside a hostage and uses it (`+use`, toggled): `Touched_A_Hostage`;
2. it walks away and the hostage follows (83.9 units in the run);
3. both are placed inside the rescue zone (`func_hostage_rescue`'s box), 120 units apart. These are operator moves, as
   the objectives test places the bomber. The hostage walks to its leader, its move touches the trigger, and the next
   think rescues it: `Rescued_A_Hostage`;
4. the terrorist shoots another hostage: `Killed_A_Hostage`.

Results:
- Ran under both fills: steps at frames 441, 483, 883, 912, 993.
- The calls: no unsupported or refused call, no bad argument, no panic, no world error. The partial calls are the
  known ones (`ServerCommand`, `ServerExecute`, `MessageEnd`, `DeltaAddEncoder`, `AddServerCommand`).
- With `CSRS_HOSTAGE_AI=1`, the run above with `hostage_ai_enable 1` also passes. The first attempt at step 3 placed
  the hostage directly into the zone (`place_entity`, a link without touches) and was never rescued, which matches C's
  physics, as explained above.

**Over the network against C** (`e2e/s4/stufftext.sh <c|rust> office`, a new scenario: cs_office, the probe joins and
walks for 20 s). Runs `private/s6d/stufftext/c-office-1`, `rust-office-2` (`rust-office-1`, from a build before the
last fixes, gave the same result).
- The sign-on's message types are the same on both, and the per-sign-on stufftexts are the same (`fullserverinfo`,
  `cd loop   1`).
- Both probes were active with no read errors.
- Per-frame counts differ (`ClientData`, `PacketEntities`, `Time`: C 88 frames, Rust 121), as do `ReqState` (6 and 8)
  and one `Geiger`. So do the entities in the last frame (43 and 49) and the walked path (1,376 and 1,591 units).
  These differences come from timing and the walk's own randomness, as in 6e-5 [inferred].

**Other unimplemented slots, against the 25 stock maps** [verified: the entity lumps of every `.bsp` in the game data,
read by a local script]:
- No stock map has `trigger_changelevel`, `game_zone_player`, `trigger_endsection` or a map-placed `weapon_*`. Those
  are the only entities that reach 35 `TraceModel` (`UTIL_CountPlayersInBrushVolume`), 18 `EntitiesInPVS`, 97
  `EndSection` and 105 `NumberOfEntities` (`FlWeaponTryRespawn` for a respawning map weapon).
- `trigger_changelevel` and `trigger_endsection` also do nothing in deathmatch (`triggers.cpp:1319-1322`, `:2121-2125`),
  which Counter-Strike always is. The exception is the `REGAMEDLL_FIXES` percentage check in
  `TouchChangeLevel` (`:1378-1395`), which counts players with `TraceModel` first.
- The stock maps do have `armoury_entity` (de_storm, de_torn), which does not respawn through
  `FlWeaponTryRespawn`. They also have hostages (9 maps) and a VIP map (as_oilrig). The VIP map is not covered by a
  test [open].
- These four slots remain fail-stop and are reachable only on custom maps.

**Bots** [verified, source]. The engine already has fake clients and `RunPlayerMove` (task 6a,
`crates/csrs-engine/src/bot.rs`, checked against the C engine's random draws with the stand-in game). The adapter does
not wire slots 103 `CreateFakeClient` and 104 `RunPlayerMove`, and 146 `GetFileSize` is not implemented either. All
three stay fail-stop. ReGameDLL's own bots need more than these slots:
- On a dedicated server they are allowed only with `bot_enable` set (`dlls/util.cpp:1681-1689`). Only then does the
  game register `bot_add` and the other bot commands (`dlls/bot/cs_bot_manager.cpp:258-278`). A bot joins only through
  such a console command (this engine has no command buffer) or through `bot_quota`. Neither the CSJS server's
  configuration nor the Rust play server sets any of these.
- The game data has no bot profile file and no `.nav` file. A bot's first spawn starts the in-game map analysis when no
  navigation is loaded (`dlls/bot/cs_bot_init.cpp:337-352`; `game_shared/bot/nav_file.cpp:775-840` checks the `.bsp`'s
  size with `GET_FILE_SIZE`). Bots cannot join while the analysis runs (`cs_bot_manager.cpp:791-793`).
- Making ReGameDLL's bots work is its own piece of work: the two slots on the engine's fake clients, the nesting of
  `RunPlayerMove` inside `StartFrame` (noted open in `bot.rs`), the analysis's traces, and the console commands.
  `docs/movement-coverage.md` reached the same conclusion for the S0.5 recordings.

**Checks.**
- `scripts/gamedll-m1.sh`: all passed (hostages under both fills).
- Workspace tests: 107 binaries, 451 passed, 0 failed (new: the file-system interface test in `csrs-fs-stdio`, the
  callback's test in `fs.rs`, `approx_wave_play_len_is_cs`). `scripts/clippy.sh`: clean. It now lints `csrs-host`
  and `csrs-fs-stdio` for i686 as well: `csrs-server`'s library code is compiled only there, and a move error in it
  had passed the host-only lint. `scripts/wasm-check.sh`: ok.
- Miri, x86-64 and i686, under Stacked Borrows and Tree Borrows (strict provenance): no undefined behaviour in
  `csrs-fs-stdio` and `csrs-gamedll`'s unit tests. The library keeps its callback as a pointer, not an integer, so
  strict provenance holds.

### 6e-7. The pistol-pose head aim (6d-6), mapped by facing [verified, ran in process; the C comparison: 6e-10]

**Question.** In 6d-6 the duel's head-aimed bullets (24 units above the target's origin, from the shooter's eye)
missed a target in its pistol pose. The explanation was inferred, and the user listed it as an outstanding S4
discrepancy.

**What the two engines feed the bone setup** [verified, source]:
- For a client, Xash's `SV_HullForStudioModel` (`engine/server/sv_world.c:290-350`) passes the entity's frame,
  sequence and origin. Its angles have the pitch turned into a blend by `SV_StudioPlayerBlend` (`:76-98`). The
  controllers are forced to 0x7F and the second blend to 0.
- `Mod_HullForStudio` (`common/mod_studio.c:371-402`) negates the pitch ("stupid quake bug") and asks the game's
  `SV_StudioSetupBones`, with Xash's bone cache in front (`mod_studiocache`).
- `crates/csrs-world/src/sv.rs:205-215`, `:480-490` and `studio.rs:200-310` do the same, cache included, with a unit
  test for the blend. Task 4 showed the hitbox trace on given bones bit for bit against the SSE2 engine.

**Correction to 6d-6.** 6d-6 said 6d-5's head hits came with "the victim holding its rifle". In `e2e/s4/combat.sh`
without `DUEL`, the victim never buys (it joins with `jointeam 2` and nothing else). So its three head hits in 6d-5,
the same on C and Rust, were on a victim holding its USP: the pistol pose. The pose alone does not stop a +24 aim
from hitting the head.

**In process: `crates/csrs-gamedll/tests/head_aim.rs`** (new; in `scripts/gamedll-m1.sh`, both fills).
- Setup: two headless clients join the counter-terrorists on de_dust2 with `mp_friendlyfire 0`, so the target never
  takes damage and stays put, while the engine's trace still reports the hitgroup. The target is placed as the duel
  places it (the nearest counter-terrorist spawn point, 96 units away here).
- The target turns, by its own commands, to eight yaws relative to the direction of the shooter (0 faces it). For
  each yaw the shooter fires three single shots from its eye at the target's origin + 24. The bullet's first
  `TraceLine` is read from the adapter's call log (hit entity, hitgroup).
- Phase 0: the target holds its USP. Phase 1: it has bought an M4A1.
- The 48 shots gave the same result for each (phase, yaw) in all six shots over both fills:

| Target's yaw from facing the shooter | 0 | 45 | 90 | 135 | 180 | 225 | 270 | 315 |
|---|---|---|---|---|---|---|---|---|
| USP (pistol pose) | head | miss | miss | miss | head | head | miss | miss |
| M4A1 (rifle pose) | miss | head | miss | miss | miss | head | miss | miss |

  "Miss" means the line hit the world behind: it passed beside the head and above the shoulders, touching no
  hitbox.
- **Finding.** On the game's own bones, a line through the point 24 units above the origin reaches the head only
  for some facings, in both poses. The head is not on the origin's vertical axis, and the head box is narrow (6d-6
  measured it at 8 × 9 × 5 units). So the 6d-6 duel's misses come from where the duel aims, not from the pistol
  pose; the browser duel aims at the body for that reason (6d-6). The engine's part is the hitbox trace on bones the
  game computes, which follows C as above [verified]. That C computes the same bones for the same entity state is
  inherited from task 4 and the M1 state comparisons [inferred for this exact state].

**Against C over the network** (run later; results and analysis in 6e-10).
- `e2e/s4/head-aim.sh` (new) runs `combat.sh`'s session on either server with the facings above:
  - the victim turns relative to the shooter: `csrs-probe --face <degrees>[:<s0>]`, new;
  - `combat.sh` gained `VICTIM_ARGS` and `SHOOTER_ARGS`;
  - windows of 6 s; the facings the map found missing first, with two single shots each, then the ones it found
    hitting the head, with one each.
- `e2e/s4/head-aim-summary.py` classifies each window from what the victim received: a teammate's head hit through
  friendly fire takes about 43 health, a body hit 13 (6d-5); nothing means a miss.
- The first attempts were refused by the host guard (Windows free commit 6,283 MB, then 5,852 MB, against the 8,000 MB
  start limit; not forced). They ran once 9,078 MB were free: 6e-10.

### 6e-8. Task 8: the coverage table of the 159 engine functions [verified, generated]

- **`docs/s4-coverage.md`** (new, generated). One row per slot: its status (implemented, out-parameter stub,
  missing), its calls and partial calls summed over the real-library tests, how many tests call it, and for each slot
  without an implementation what reaches it.
- **How it is made.**
  - Each test that hosts ReGameDLL holds a `csrs_gamedll::report::CoverageOnDrop`, which writes its whole slot table to
    `$CSRS_COVERAGE_DIR/<test>.tsv` when the test ends, even if it fails.
  - `scripts/gamedll-m1.sh` sets the variable (the second fill's tables are kept).
  - `scripts/coverage.py target/coverage/m1 > docs/s4-coverage.md` merges them with `scripts/coverage-reach.tsv`, the
    reachability notes. The script refuses tables that disagree on a slot's status.
- **The notes.** They come from 6d-23 and 6e-6, checked again for this table by a scan of every macro in
  `dlls/enginecallback.h` and every `g_engfuncs` use in `dlls/`, `game_shared/` and `pm_shared/`, then one level up
  through the `UTIL_` wrappers.
- **Result (12 tests).**
  - Implemented: 105 of 159. 89 slots are called by the suite. 16 are implemented but called by no test, among them
    `Cmd_Argc`/`Cmd_Args` (`CMD_ARGC_` is read by `say`, the votes and other commands these tests do not send,
    `dlls/client.cpp:773-791`, `:2711`, `:2806`, `:3336-3374`, `:3635-3647`), `Time`, `GetApproxWavePlayLen`
    (6e-6) and `PEntityOfEntIndexAllEntities`.
  - 8 out-parameter stubs and 46 missing slots, all fail-stop. None is called by the suite, and each has a note:
    no call site (30 slots), code that cannot run on a Counter-Strike dedicated server (save and restore, the tutor,
    auto-aim, the game's own delta encoders, group traces, `#if 0`, `NOXREF` wrappers), entities no stock map has
    (`TraceModel`, `EntitiesInPVS`, `EndSection`, `NumberOfEntities`), and bots (`CreateFakeClient`,
    `RunPlayerMove`, `GetFileSize`).
  - No unsupported, refused or bad-argument call. 298 partial calls in 5 slots: the known simplifications, each logged
    (`ServerCommand`/`ServerExecute` without a command buffer, `MessageEnd`, `DeltaAddEncoder`, `AddServerCommand`).
- The table counts the suite's calls, not the browser sessions'. The playtests found three slots this way
  (`ClientCommand`, `PointContents`, `TraceHull`), now all covered by tests.

### 6e-9. PT phase 2: markers, run-time traces, metrics, session recordings and the session report [verified, ran]

BUILD-PLAN PT phase 2 asks, for play on ReGameDLL: run-time trace filters, timestamped markers carried into every log
and recording, CPU, memory, frame and bandwidth figures, recordings that replay deterministically, and an
end-of-session report. *Done when* a full round on de_dust2 with two players produces the report and one recorded
session replays to the same server output.

- **The recording** (`crates/csrs-host/src/record.rs`, new).
  - It records the server's inputs: each frame's host times (`HostFrame`), the datagrams the frame read, the peers
    that closed, and the console's marks.
  - It also records a digest of what each step sent: the count, and a 64-bit FNV-1a over each datagram's peer, length
    and bytes. The sent bytes are not kept; `csrs-capture` keeps traffic when that is wanted.
  - `Server::step` writes it through a `Recording` transport wrapper. The wrapper also meters packets and bytes in and
    out for the metrics, and times the server's own work in each frame.
  - A recording cut short by a crash reads up to its last whole event; the unit test checks this.
- **The replay** (`Server::replay`).
  - The server starts from the same arguments. The recording's header holds them, without the tooling options, and a
    mismatch is printed.
  - It feeds the recorded frames and datagrams through a `MemoryTransport` with no clock and no socket, and compares
    each step's output digest with the recorded one.
  - Determinism rests on three things:
    - the engine's frame takes its times only from `HostFrame`;
    - ReGameDLL's random draws come from the engine's seeded generator (it has no `srand`/`time` seeding of its own);
    - the engine's hash maps are used for lookups only, never iterated into output.
  - `--duel` and `--nudge` move players outside the inputs, so `--record` refuses them.
- **`csrs-server` options.**
  - `--record`, `--replay` (one JSON line; exit 0 only when every step matches), `--metrics` (one JSON line a second)
    and `--console` (a command file read four times a second).
  - Console commands: `mark <note>`, `status`, `trace on|off`, and `trace filter <part>[,...]|off`. The filter is the
    new `csrs_gamedll::report::set_trace_filter`, matched on the call name.
  - Metrics fields: frames; the frame cost p50/p95/p99/max; the longest gap between frames; packets and bytes in and
    out; entities in use; clients; engine messages and errors; the CPU share of one core and resident memory (from
    `/proc/self`); the marks of that second.
- **The play scripts.**
  - `scripts/play-local.sh` with `SERVER=rust` writes `session.rec`, `metrics.jsonl`, `console.txt` and
    `server-args.txt` into the run's `private/play-logs/` folder, which is linked as `latest`. At the end it writes
    `report.txt`.
  - `scripts/play-console.sh <command>` sends a console command.
  - `scripts/play-mark.sh` also sends its note as a `mark`, so a marker reaches the log, the metrics and the
    recording with the server's own time.
  - `scripts/play-replay.sh [run]` replays a session and refreshes its report.
- **The report** (`scripts/play-report.py`).
  - Marks, each with the server log between the status lines around it.
  - Anomalies: fail-stops, panics, engine errors and refusals, unknown console commands, the probes' read errors and
    refused commands, and seconds with a 100 ms gap or a 10 ms frame.
  - The prediction corrections that `e2e/a0/drive.mjs` records (`PREDICTION=1`), when present. In a manual session
    the server cannot see them: the browser shows them (`developer 1; cl_showerror 1`) and the player marks them.
  - The replay result, then performance: frame cost, gaps, traffic and its peaks, entities, CPU and memory.
- **Check** (`e2e/s4/replay.sh`, new; run `r3`). The setup:
  - the i686 `csrs-server --game library` on de_dust2 with `mp_roundtime 1` and `mp_freezetime 0`;
  - two headless clients, a CT who walks and fires twice and a T who walks, for 75 s;
  - console commands during the session: a mark, `trace filter PM_Move`, the trace on and off, `status`, and an unknown
    command.

  The results:
  - The game log shows `Round_Start` 4 times, `Round_End` 3 times, `Target_Saved`, `Round_Draw`, and the bomb given and
    dropped: full rounds ending by time, each followed by the next.
  - The trace held 240 lines while on, all `dll.PM_Move`.
  - The replay matched every step: 8,517 frames, 8,649 datagrams in, 7,521 out, 0 differing steps, 1.8 s.
  - The report: no fail-stop, panic, engine error or slow second. The median per-second frame cost was 0.15 ms and the
    worst 99th percentile 0.89 ms. The longest gap was 11.4 ms. Traffic was 3.3 KiB/s in and 5.6 KiB/s out (peak 16.9
    at the join). CPU averaged 4.6 % of one core; resident memory went from 50.7 to 53.9 MiB.
  - Runs `r1` and `r2` gave the same results.
  - **Negative control:** the same recording replayed with `--seed 99` reported 7,355 of the steps different, the first
    after 384 frames. The comparison does see a different game.
- **Check through the play script.** A `SERVER=rust scripts/play-local.sh local` session with one headless client used
  `play-console.sh` (status, a trace filter, trace on and off) and `play-mark.sh`. The mark reached the server log, the
  metrics and the recording; the filtered trace held only `eng.TraceLine`. `report.txt` was written when the script
  stopped, and `play-replay.sh` replayed the session's 7,199 frames with no difference.
- **What is left for PT phase 2's *Done when*.** The two players were headless probes. The plan names "you, plus a
  probe or a second browser". Your next manual session on `SERVER=rust` produces its own recording and report through
  the same scripts.
  - Recordings stay in the gitignored `private/` folder: their inbound datagrams carry the session's client traffic.
    Turning one into a committed regression test would need it re-made from probe traffic only. A recording that
    shows a bug is replayed with `play-replay.sh`, which is the regression check for now.
- **Limits.**
  - The replay holds only while the server binary, the game library and the game data are unchanged.
  - The recording saves the server's input datagrams, not the clients' view of the session, so the prediction
    corrections are not in it.
  - `trace` is the adapter's call trace, available only in the i686 build. The x86-64 build answers that it has no
    adapter.

### 6e-10. The head aim against C: the victim's gait, not the hitboxes [verified, ran; the trigger open]

`e2e/s4/head-aim.sh` (6e-7), on both servers once memory allowed. Each run: three probes on de_dust2; the victim turns
to each facing in 6 s windows; the shooter fires single shots 24 units above the victim's origin. Runs in
`private/s6d/` (`usp-*`, `m4a1-*`).

| Facing (relative to the shooter) | USP pose, C (2 runs) | USP pose, Rust (2) | M4A1 pose, C (4) | M4A1 pose, Rust (4) | M4A1 pose, C under the spy (1) |
|---|---|---|---|---|---|
| 0 | none | **head** | none | none | none |
| 45 | | | head | head | head |
| 90 | none | none | **head (4 of 4)** | none | none |
| 135 | none | none | head in 2 of 4 | none | none |
| 180 | head | head | none | none | none |
| 225 | | | head in 3 of 3 alive | head | head |
| 270, 315 | none | none | | | |

- **The difference is the victim's animation state, not the hitbox code.**
  - Both engines take a player's bones from ReGameDLL's blending interface, `SV_StudioSetupBones` in
    `dlls/animation.cpp:983-1209`. The adapter installs it as Xash does (`csrs-gamedll/src/blend.rs`;
    `common/mod_studio.c:1250-1264`).
  - That function rotates the skeleton by the player's gait yaw (`UTIL_GetPlayerGaitYaw`, :1183) and blends the upper
    body by the player's yaw blend, not by `angles` alone.
  - The game derives the gait yaw in `StudioEstimateGait` (`dlls/player.cpp:8975-9058`). It follows the facing a step
    per command, each step scaled by `frametime` and a modifier: 3.5 beyond 90°, 0.05 within 5°. A step under 0.1° is
    dropped. At 60 commands a second the gait yaw therefore freezes: within about 2° with the 3.5 modifier, anywhere
    below about 120° with the 0.05 one. So each window's pose depends on all the turns before it.
  - Both servers send the result in the player's entity state, as `blending[0]` (`CalculateYawBlend`, :9095-9150).
    Decoded from the shooter's capture just before each first shot, `blending[0]` agrees between the servers in the
    windows where the results agree, and differs where they differ. Example: at 90° in the M4A1 pose, C has 6 (a gait
    85° behind the facing) and Rust 120 (5° behind). Frame, sequence, gait sequence, angles and controllers are equal
    or only time-shifted.
- **Where the gait states part: the respawn at the round restart**, about 1.9 s after the second team joins.
  - `Spawn` sets the gait yaw to 0 and the previous gait origin to (0,0,0) (`player.cpp:5772-5775`).
  - At the first command after the respawn, C's victim gets `blending[0]` 255 (M4A1 runs) or 244 (USP runs). Rust's
    gets 116 (M4A1 runs) or 0 (USP runs).
  - The arithmetic in `CalculateYawBlend` fits these: 116 is a gait yaw set to the direction of the origin's jump from
    (0,0,0) (about 82°); 255 and 0 are a gait yaw left at 0, which is what a gait step with `frametime` 0 does
    (:8988-8992).
  - From there each engine's state is frozen by the dead zone above, so the whole session follows that one command.
- **It is timing-sensitive in both engines.**
  - The same C engine and library under the spy (`SPY=1`, new in `combat.sh`; slower) gave Rust's results in all six
    M4A1 windows, with Rust's 116 after the respawn.
  - Rust's own USP runs show the "gait left at 0" pattern that C's M4A1 runs show.
  - Ruled out:
    - the probe's view angles (`--face` fell back to yaw 0 when it had no target for a tick; now it keeps its last
      view, and run 4 showed the same split);
    - `FL_FROZEN`: Xash zeroes a frozen player's command `msec` (`sv_client.c:3396-3410`), but ReGameDLL sets the flag
      only from `trigger_camera` (`triggers.cpp:2348`, `player.cpp:8074-8080`);
    - choking: both servers send the respawn burst with `svc_setangle`, then a choke, at the same 50-a-second cadence.
  - Not found: what gives C's first post-respawn gait step its `frametime` of 0 (or skips its motion estimate), and
    why the timing usually lands the other way on Rust. In Xash, `PlayerPostThink` is called only from `SV_RunCmd`,
    with `frametime` set from the command's `msec` (`sv_pmove.c:928`, `:992-996`).
- **What this means.**
  - No evidence of an engine difference in hitbox traces. The 6d-6 question is answered: the pistol pose is not the
    cause, and the head box is narrow and off the origin's axis.
  - A gameplay-visible divergence does exist: the upper-body twist of a player standing still after a respawn can
    differ from C. Grazing head shots can then land on one server and miss on the other. In normal play any movement
    resets the gait yaw to the direction of travel (:9048-9057), so it lasts only while a player stands still, as here.
  - `tests/head_aim.rs` keeps its in-process map and does not assert C's pattern: the pattern depends on a
    timing-sensitive history, and the C reference does not reproduce it under observation.
  - Recorded as an open S4 compatibility item for the playtests and S5 (the rules' own animation code), with what to
    do next: log `frametime` and the player's origin at each `PlayerPostThink` in C without the spy's overhead, or
    from a patched reference engine, around one respawn.
- **Tooling added on the way.**
  - `csrs-server --trace all|<part>,...`: the adapter's call trace from the start, also under `--replay`. Loading
    the library resets the trace, so the option applies after the load. Trace lines now carry the entity index.
  - `combat.sh` `SPY=1`.
  - `csrs-probe` keeps its last view when `--face`/`--aim` has no target.

### 6e-11. M4: twelve minutes in the unmodified browser with no prediction error [verified, ran]

`e2e/s4/browser.sh` with `GAME=library PREDICTION=1` (run `s6e-m4-2`, at `e458665`). The setup:
- one unmodified browser client (4000 MB, the routine guards; host free commit 8,105 MB at the start, 6,915 MB at
  the lowest) on `csrs-server --game library`, de_dust2;
- `developer 1; cl_showerror 1` set by console before joining, so the client writes its corrections for
  `e2e/a0/drive.mjs`'s recorder;
- after picking a team and class, 32 cycles of walking by console command: forward, strafe right, turn left, back,
  jump, strafe left, turn right, with a prediction report after each;
- `--nudge 60:10,75:100,90:10` as positive controls, as in 6c (`s6c-lib-browser8`).

The results:
- **Duration:** the walking ran 12 min 22 s (spawn screenshot 00:50:06, last cycle 01:02:28), 40,215 client frames.
- **Recorder:** found its lines (`slotsFound`).
- **Controls:** all three detected: corrections of 10 units at page time 43 s and 73 s, and a 100-unit teleport at
  58 s. The server's nudges were at 60, 75 and 90 s; the page clock starts about 17 s later.
- **Prediction errors otherwise:** none.
- **Teleports otherwise:** the intro camera to the spawn (3,847 and 1,364 units, as in 6c), and the two respawns when
  rounds ended by time at 290 s and 595 s (two `Target_Saved`; `mp_roundtime` 5).
- **Server:** no fail-stop or panic. S3's three verifiers on the capture report no mismatch (netchan, messages
  strictly, sign-on with the map CRC).
- **A run that did not count:** `s6e-m4-1` had custom actions without the two cvars. Its recorder never found a line,
  and it saw no control either, so its zeros measured nothing (as `s6d-duel-browser2`, 6d-9).

**M4 is met** for walking, turning and jumping. Deaths correct the prediction on both servers (6d-9) and stay outside
the criterion. This is a headless session; the manual playtests (6d, M3) reported no noticeable corrections.

### 6e-12. Task 8: the closing replay [verified, ran]

`scripts/s4-replay.sh` (new), at the closing work (`e458665` plus this part's scripts). It reruns the checks against
the C reference that S4's results rest on, from the recordings kept in `e2e/s05/out/` and `private/` (gitignored).
Counts only; **all steps passed**:

| Step | Result | As recorded earlier |
|---|---|---|
| `world_parity --session` with the SSE2 movement coverage streams, five maps | 483,034 queries compared, all equal, 0 deferred (88,286 / 105,417 / 131,498 / 87,115 / 70,718) | 483,034, 4h and 5b-2 |
| `pm_adapter_replay --chain` (i686), the strict SSE2 movement corpus | 21,346 of 21,346 calls exact; 21,337 of 21,337 chained commands exact | 21,346 and 21,337, 5b-2 and 5c |
| `game_load_shape`, `de_dust2` and `as_oilrig` call logs | "shape: equal", key/value counts 101 of 101 on each | 5b-2 |
| `follow_oracle` | 3,614 and 1,656 weapon relinks, all at their player's origin | 5,270 of 5,270, 5b |
| `scripts/s3-replay.sh` | all steps passed (netchan, messages strictly with the delta oracle, sign-on on `cap2` and `cap1`) | S3 task 7 |
| `scripts/gamedll-m1.sh` (both malloc fills, 13 steps) | all passed; M1 fields 893/893 edicts, 5,955/5,955 arguments, 817/817 answers; facts 16,075/16,075 | 6c, 6e-8 |
| The recorded session `private/s6e/replay/r4` replayed by today's server (6e-9) | 8,517 frames, 0 differing steps | 6e-9 |

- The first pass missed two things in the script, both corrected:
  - `pm_adapter_replay` refuses an x86-64 build (it copies i386 `playermove_t` bytes), so it now runs in the i686
    image;
  - `world_parity` without the coverage streams compared only the sessions' own 337,216 queries (all equal). The x87
    coverage stream (`cov-basics`) gives its known divergences (651 on `de_dust2`), so the SSE2 streams are the
    reference, as D15 set.
- Not in the closing replay: `rng_oracle`. It needs the capture's clock second as a search window, and its result
  (11,061 and 8,044 draws, 5b-2) does not depend on code changed since; noted rather than rerun.

### 6e-13. The radio-fix manifest on R2 (D32) [verified, ran]

With the owner's approval (D32), with `cf` and its existing login, as in 6e-2:
- **Before.** The bucket held four manifests (`…111002Z`, `…121832Z`, `…015458Z`, and `m/latest.json` naming
  `m/20261214T015458Z.json`) and 4,887 objects under `a/` (listed again, paged).
- **The new manifest names no new objects.** `m/20261215T052114Z.json` (1,077,470 B) has the same 5,095 paths, file
  entries and objects as `…015458Z`; only its sets differ (`sets.base` 223 → 262, the radio rule of 6e-3; `global`
  499). Its 4,887 distinct objects are all in the bucket, none extra. Each has the stored size and an ETag equal to the
  staged object's MD5. Each staged object's content (gunzipped where stored with gzip) has the manifest's SHA-256 and
  size. Nothing needed uploading but the manifest and the pointer.
- **Rollback kept.** The live pointer was downloaded first (`private/backups/r2-latest.json.before-20261215T052114Z`,
  its MD5 `ec934f7d…` equal to the bucket's ETag). The previous manifest stays in the bucket, served and byte-identical
  to the local copy (checked after the switch). Rolling back is one upload of that backup as `m/latest.json`.
- **Upload.** A dry run, then the manifest (returned ETag `b1be3b65…` = the local MD5), checked through the asset host
  (HTTP 200, `Cache-Control: public, max-age=31536000, immutable`, CORS for `http://localhost:8080`, bytes identical).
  Then the pointer last (ETag = local MD5; through the host `max-age=60`, `cf-cache-status: DYNAMIC`, bytes identical).
- **After, through the asset host:** every object of `sets.base`, `sets.global` and the `de_dust2` set (719 distinct,
  46 of them radio files) answers 200 with the manifest's SHA-256 and size, no `Content-Encoding`, and the CORS header.
- Not done: a browser session in `r2` mode. The final PT phase 2 session uses it (6e-15).

### 6e-14. ReGameDLL's bots and the Condition Zero hostage AI: the audit (D32) [verified unless marked]

Written up in `docs/zbot-audit.md`, with the pins in `refs/upstream/` and two test profiles in `configs/`. In short:
- `BUILD_BOTS=OFF` turns off YaPB only. The reference `cs_server.so` contains zBot.
- The bundled bot, navigation, chatter and hostage code is upstream `2195b47` with two local changes (an Apple-only
  shuffle; the 4-byte nav connection count that upstream committed later as `50bcd6d`). It lacks upstream's hardened
  `.nav` loader (`2b31a76`): the bundled one trusts the file's counts and name lengths, so only our own pinned meshes
  may be loaded. *(Not enforced when written; enforced since S4-R R6, review M2: `csrs-gamedll/src/navpin.rs`.)*
- `bot_profiles.zip` and `host_improv.zip` are pinned by SHA-256 (unchanged since 2016, the same at 5.30.0.814 and
  master `856e0d2`). Complete for the code: 487 of 487 chatter WAVs, 113 of 113 hostage WAVs (13 more unused), and the
  four CZ hostage models, whose sequences are all internal (no `Mod_LoadCacheFile`). None of the 623 files is in the
  private data, by path or content.
- Neither archive has navigation meshes, and bots and the improved hostages both need them. The proposal is to
  generate them on the C reference.
- The archives are Condition Zero content with no licence of their own. The owner decides their source.
- **The profile works on the reference** [ran]. The unmodified image with `configs/zbot` (no CZ data, no network):
  `bot_enable` 1, the bot commands registered, the missing `BotChatter.db`, `BotProfile.db` and `de_dust2.nav`
  reported, and `bot_add_t` refused for lack of profiles. Without the profile: `bot_enable` 0, and `bot_quota` and
  `bot_add_t` are unknown commands.
- `e2e/a0/run.sh` gains `GAME_INIT_CFG` and `PROFILE_DATA` (a private overlay). `SERVER_CFG` now accepts a relative
  path. The defaults are unchanged.
- Planned: S4 task 9 (ReGameDLL bot compatibility on the Rust engine) and the S5 roadmap items (`BUILD-PLAN.md`).
  Nothing uploaded.

### 6e-15. The final PT phase 2 playtest, prepared (D32) [verified, ran unless marked]

- **`docs/playtest-pt2.md` (new):** the runbook. Four terminals (`SERVER=rust scripts/play-local.sh r2`, with `local`
  as the fallback; `play-monitor.sh`; `play-browser.sh`; `play-probe.sh`). What to check (every radio-menu call and
  the automatic calls; blood on hits; a full round with two players; the replay) and what to mark.
- **`scripts/play-probe.sh` (new):** the second player that the *Done when* asks for. It runs `csrs-probe` against the
  play server with `jointeam`/`joinclass`, walking or standing, and logs into the session folder. Smoke test against an
  i686 `csrs-server` on `de_dust2` (scratch folder):
  - a standing terrorist and a walking counter-terrorist joined their teams: 4,430 and 4,408 messages, 0 read errors,
    0 refused commands; the server exited 0;
  - a second run with the defaults (`companion`, terrorists, walking) was recorded and replayed offline: 3,006
    frames, 0 differing steps.
  - The first version read `NAME` from the environment, which WSL sets to the computer's name, and used it as the
    player name. The variables are now `PROBE_NAME`, `PROBE_TEAM`, `PROBE_MOVE` and `PROBE_SECONDS`.
- The page's first load after the manifest change fetches the 39 new base files (1,281,648 B) and nothing else
  [verified from the two manifests; the browser not run].

## Task 9: ReGameDLL's bots and the Condition Zero hostage AI against C (D33)

D33 accepted the R2 manifest, the rollbacks and the audit, and approved task 9 with the current model: resources from
the owner's own Condition Zero installation where available, the pinned ReGameDLL archives for what is missing, nothing
proprietary in Git or a public package, the C reference unmodified, zBot and the improved hostages validated against C,
meshes generated on the reference and pinned, and optional delivery through a profile manifest. No native AI before S5,
no bot or hostage assets to R2 without separate approval.

### 9-1. Resources and provenance [verified]

- **Condition Zero is not installed.** Both Steam libraries on this machine were listed (the default one and a second
  library on another drive). Neither has the app manifest of Condition Zero (app 80) or a `czero` folder. Counter-Strike
  1.6 (app 10) is installed. Its `cstrike` folder has none of the files the profiles need: no `sound/radio/bot`, only
  the classic `sound/hostage/hos1.wav` to `hos5.wav` and `models/hostage*.mdl`, and no `.nav` file. Where they would be
  in an installation: `<library>/steamapps/common/Half-Life/czero/`, with `BotProfile.db`, `BotChatter.db`,
  `sound/radio/bot/*.wav`, `models/hostageA.mdl` to `hostageD.mdl` (and the `01` stubs) and `sound/hostage/<group>/*.wav`
  [the folder from Steam's layout; the file names inferred from the ReGameDLL archives, which reproduce them].
  Condition Zero's own meshes would not serve: its maps are its own versions (`*_cz`), and a mesh belongs to one BSP
  [inferred].
- **So the pinned ReGameDLL archives supply the missing resources** (`refs/upstream/regamedll-extra.lock`, upstream's
  `regamedll/extra/`). Every one of the 610 archive files in the three private profiles (`private/s9/game-zbot`,
  `game-hostage-ai`, `game-zbot-hostages`) matches `refs/upstream/regamedll-extra-members.tsv` byte for byte. Each
  profile has three further files: its `game_init.cfg` and the two generated meshes. The 13 archive members that no code
  names stay out (the audit's section 8.1).
- **Licensing distinction kept.** The archives come from upstream's repository, whose code is MIT. The files are
  Condition Zero game data, which is proprietary: they stay in `private/` and the staging folder, never in Git or in a
  manifest committed or uploaded. The pins are names and hashes only.
- **Meshes: generated by the reference and pinned** (`refs/upstream/nav-meshes.tsv`). `e2e/s4/navgen.sh` runs the
  unmodified server image with the zBot profile. `de_dust2`: 421,958 B, the same bytes in 3 runs. `cs_office`:
  442,774 B, the same in 2 runs. In every C session of this task, the spy hashed what `LoadFileForMe` returned, and the
  hashes are the pinned ones. No analysis started.
- **The upstream loader fix is kept for reference, not applied.** The reference stays unmodified. Upstream `2b31a76`
  (the hardened `.nav` loader) is pinned by full hash and diff hash in the lock file. The patch is kept in
  `private/s9/upstream/`: the files it touches mix upstream MIT with GPL-2.0-or-later headers and Valve-derived code
  (`docs/licensing.md`), so the diff is cited, not copied into this public repository. S5's loader implements its
  behaviour.

### 9-2. The C reference sessions [verified, ran]

`e2e/s4/zbot-ref.sh` (new) runs the reference engine (`target/refs/engine-sse2/xash`) with the reference library
(`target/refs/regamedll-x87/cs_server.so`) through the spy. It has no network, and a profile is mounted over
`/csjs/cstrike`. The operator's console lines go in on standard input: the bot cvars, the bots, then `quit`. With `BOTS=`
it starts no bots and sets no bot cvars. `rng_oracle` now handles the game's own bot commands (an `eng.RunPlayerMove`
whose seed the next `dll.CmdStart` reveals) and recovers each session's clock seed:

| Session | Profile, map | Play | Game events (from the log) | Draws reproduced |
|---|---|---|---|---|
| `dust2-1` | zBot, `de_dust2`, 2+2 bots | 30 s | a kill, a dropped bomb, a round draw | 21,440 / 21,440 |
| `dust2-2` | zBot, `de_dust2`, 2+2 bots | 120 s | 5 kills, the bomb planted, a defusal begun, 2 terrorist wins, 4 round ends | 64,636 / 64,636 |
| `office-hostages-1` | improved hostages, `cs_office`, no bots | 30 s | the hostages' idle AI (4,535 `Think`, 667 voice lengths) | 4,903 / 4,903 |
| `office-bots-1` | zBot and improved hostages, `cs_office`, 2+2 bots | 120 s | 8 hostages touched, 4 rescued, "All_Hostages_Rescued" | 76,285 / 76,285 |

Radio chatter is in each bot session: 23, 18 and 22 radio sends (`SendAudio`, `%!MRAD_*` and `radio/*.wav`). The bots
buy during play (`CreateNamedEntity` after the first frame). In `dust2-2`: 5 kevlar, an assault suit, an SG 552, an MP5
and an AK-47. In `office-bots-1`: 4 kevlar, 3 assault suits, 2 HE grenades, a UMP45, an MP5 and an M4A1.

### 9-3. The Rust-hosted game against them, call for call [verified, ran]

`crates/csrs-gamedll/tests/zbot_ref.rs` (new) hosts the same library on the Rust engine with the session's seed and
profile. It loads the map and plays the reference's frames with their own lengths (C's follow the wall clock), through
`NetServer` so that the send phase runs as in C. The operator's commands go in after the frame where C read them. At the
end it runs C's `quit` (the deactivation drops the bots). It then compares the load, and the frames up to
`ServerDeactivate`, in M1's three passes: order and depth; edict, argument and answer; every fact both sides record,
the random draws and the bots' command bytes and seeds included. The spy logs four slots untyped (`CreateFakeClient`,
`RunPlayerMove`, `GetFileSize`, `GetApproxWavePlayLen`), so the adapter's records of them are lowered to that form first.
C's host clock phase matters, because a bot's command is refused in the half second after a once-a-second clock check
(`SV_CheckCmdTimes`). The test recovers the phase from the frames where C refused commands (26 in each bot session).

| Session | Load calls | Frame calls equal in order and depth | Facts equal |
|---|---|---|---|
| `dust2-1` | 11,132 | 218,862 / 218,862 (3,942 frames) | 45,658 + 1,424,061 |
| `dust2-2` | 11,132 | 742,287 / 742,287 (13,019 frames) | 45,658 + 4,640,846 |
| `office-hostages-1` | 8,784 | 46,365 / 46,365 (3,809 frames) | 22,585 + 147,151 |
| `office-bots-1` | 13,419 | 880,905 / 880,905 | 52,895 + 4,320,094 |

Edicts, arguments and answers are equal in every session. ~~None of the reference's facts is left uncompared without a
written justification (`calllog::JUSTIFIED`).~~ *Corrected (S4-R R4, review H5):* that was not true. A global list of
"covered" keys (`a.e`, `a.s`, `a.key`, `a.val`, `a.name` and more) was dropped from every reference call before the
comparison, whatever the function, so values such as `TraceHull`'s points, `TraceTexture`'s end, `SetPhysicsKeyValue`'s
and `SetKeyValue`'s values were never compared, and a column the reference recorded but ours did not passed silently.
The comparison now defines the covered keys per function (`calllog::main_arg_keys`, built from the same branches as
`c_arg`), counts them only when their column was compared on that call, fails on any column recorded only by the
reference, and is tested with injected faults (`tests/calllog_faults.rs`). Run again, it found eight keys our adapter did
not log or logged under another name (now logged and equal), one key that belongs in an argument column, two spy-only
labels (justified), and no value that differed: `docs/s4r-remediation.md` R4, E5. The comparison found these differences. Each is fixed as C does it, and
each fix is checked by the comparison above:

1. **`<tgmath.h>`.** Xash's `xash3d_mathlib.h:21` includes it, so its `atan2`, `sin`, `cos` and `sqrt` on floats are
   the float functions. `VectorAngles` is all float; `VecToYaw` is `atan2f`, then double; `AngleVectors` is
   `sinf`/`cosf`; `Matrix4x4_ConvertToEntity` is `atan2f`/`sqrtf`, then double. The adapter (`VecToAngles`, `VecToYaw`,
   `MakeVectors`, `AngleVectors`) and `csrs-world` (`matrix_to_entity`) did these in double. `f32::atan2` is glibc's
   `atan2f` here: both images carry glibc 2.36-9+deb12u14. *(S4-R R7: replaced by `csrs_math::atan2f`, equal to it on
   i686 and the same on every target.)*
2. **`AllowLagCompensation`.** C's `SV_ShouldUnlagForPlayer` asks the game at four places
   (`sv_pmove.c:53-56`, `:136-154`, `:238-245`, `SV_SetupMoveInterpolant`). The engine now asks it at the same places,
   through a fourth nested event (`NestedEvent::AllowLagCompensation`). The rewind itself is still not implemented. The
   engine says so once when C would rewind (`sv_unlag`, the client's `cl_lc`); with bots, C never does. *Update
   (S4-R R3):* the rewind is implemented and the message removed (`docs/s4r-remediation.md`, R3).
3. **A `SOLID_NOT` link.** It returns before touches when `skin >= CONTENTS_EMPTY` (`sv_world.c:664-665`). Weapons that
   follow their owner touched the buy zone in ours.
4. **The find services start at slot 1** (`sv_game.c:1475-1492`, `:1553-1560`). With no start edict ours started at
   the world. A sphere around a point within its radius of the world's box at the origin answered the world, where C
   went on to the first player (found on `cs_office`, call 459,165). Also, the sphere search requires a spawned client
   even with one client slot (`SV_ClientFromEdict(ent, true)`); the string search relaxes that only for
   `maxclients == 1`. A synthetic-game test covers both (`movetypes.rs`).
5. **Deactivation drops the bots** (`SV_InactivateClients`, `sv_frame.c:946-950`): `ClientDisconnect` for each, before
   `ServerDeactivate`. It was a reported deviation since 6e.
6. **The `CmdStart` usercmd's padding is zero**, as C's initializer leaves it. Ours was stack bytes, which the game
   could read and which Rust gives no value. ~~It is now written from the fields.~~ *Corrected by S4-R R5
   (2026-12-16; review M1): as first written, only the copy for the log was written from the fields; the buffer given
   to the game was still a struct literal whose padding bytes (3, 29, 34, 35) were uninitialized, so the comparison
   reported equality for bytes C never received. The buffer is now the 52-byte image itself, and the log records the
   same bytes. A stand-in that reads every byte under Miri checks it (`csrs-gamedll/tests/cmd_buffer.rs`).*
7. **Logging only:** `Cmd_Argv`/`Argc`/`Args` and `Voice_Get`/`SetClientListening` are typed with their facts;
   `CreateEntity`, `FindEntityInSphere`, `PointContents`, `InfoKeyValue`, `SetClientKeyValue`, `SetClientMaxspeed`,
   `TraceTexture`, `SetView`, `Touch` (the other entity) and `PM_Move` (server, player) record what C's log records.

### 9-4. The engine's console and configuration files [verified, ran]

- `crates/csrs-engine/src/cmd.rs` is the command buffer: `exec`, `echo`, `wait`, `kick`, cvars, and the game's
  registered commands (`bot_add_t` ...). It runs at C's points: the game's `ServerExecute`, each console line, and
  start-up. The game's `exec game_init.cfg` in `GameDLLInit` runs before it decides whether bots exist.
- *New:* the host runs `exec <servercfgfile>` after the `--cvar` values and before the map, as C runs it after the
  command line (`host.c:1450-1453`; C's `map` only sets the next state, `host_state.c:69-87`). A map spawn queues
  `maps/<map>_load.cfg` and the map-change file (`sv_init.c:956-962`), and a deactivation queues `maps/<map>_unload.cfg`
  and the disconnect file (`:683-689`), to run at the next `Cbuf_Execute`. The reference `server.cfg` sets `sv_lan`,
  `mp_timelimit` and `sv_connect_timeout`, none of which the game reads differently here. The C bot sessions show the
  same order of `exec` lines.

### 9-5. The improved hostages in process [verified, ran]

`tests/hostages.rs` with `CSRS_HOSTAGE_AI=1` and the hostage profile (`CSRS_BOT_DATA`) now checks three things: that the
improved hostages ran (the game read `maps\cs_office.nav`, kept `hostage_ai_enable 1`, and timed 667 voices); that a
counter-terrorist's `+use` makes one follow; and that it is rescued, and another killed. The first run stopped at the
`+use`. The improved path checks a line of sight (`CanSeeUseable`, `player.cpp:4228-4252`), and the test's placement
put the counter-terrorist behind a window: `func_wall` 171, `rendermode 2` with `FL_WORLDBRUSH`, which C's
glass-ignoring trace also hits (`sv_world.c:1130`). The engine was right. The improved test places the
counter-terrorist on the hostage's other side, and the classic test is unchanged.

### 9-6. Optional delivery: the profile manifest [verified, ran; ~~nothing uploaded~~ uploaded later and deleted again: S4-R R11, D34]

- `csrs-assets profile <manifest> <profile-dir> <list>...` adds the profile's files that the lists name to a copy of the
  reference manifest, to its file table and to `sets.base`. Storage is decided as `plan-upload` decides it. The lists
  are `rules/profile-zbot.txt` (the chatter) and `rules/profile-hostage-ai.txt` (the models and voices).
  `rules/server-only.txt` names the bot databases, the meshes and `cstrike/*.cfg`: `profile` refuses a list that names
  one, and `stage` refuses a manifest that holds one. Today's loader needs no change, because the files are in `base`.
- `stage --overlay` finds the profile's files. `stage --shared <stage>` skips objects another stage holds, and
  `serve --objects <stage>` serves them from there.
- Built from the current reference (`m/20261215T052114Z`): **608 files added** (487 chatter WAVs, 8 models, 113
  voices; 599 gzipped), 16,570,048 B uncompressed in `sets.base`. Staged in `csrs-a0-stage-zbot/` (gitignored) as 608 new
  objects (10,845,094 B) beside 4,887 shared ones. Served locally, a profile-only chatter WAV and model and a shared map
  came back with the right SHA-256. No `.nav` or `.db` is in the manifest.

### 9-7. Players against the bots over the network [verified, ran; the browser session blocked by the host guard]

`e2e/s4/bots-net.sh` (new) starts `csrs-server --game library` (i686) with the zBot profile (`--game-dir`), the game's
file system, `--record`, `--metrics` and `--console`. Two of S3's headless clients (`csrs-probe`, over WebSocket) join
the counter-terrorists: one walks and fires, one stands and fires. The console adds the bot cvars and two terrorist
bots, as an operator types them. Run `bots1`, 120 s:

- The bots entered the game and joined the terrorists. They attacked the players 16 times with a Glock and a UMP45 (a
  bought weapon), killed each player twice, planted the bomb twice, and won two rounds ("Terrorists_Win").
- The clients: 19,850 and 20,051 messages, 0 read errors, 0 refused commands. The server log has 0 fail-stop,
  unsupported or panic lines and 0 engine errors. The server exited 0.
- **The replay:** the same binary with the same arguments, offline, ran 13,008 frames, 13,818 datagrams in and 12,015
  out, with **0 differing steps**. The bots' commands run inside the game's `StartFrame` from the engine's generator, and
  they replay exactly.
- `scripts/play-report.py` counted the game's `Terrorists_Win` lines as engine errors ("TERRORIST" contains "rror"). It
  now matches the word.

**The browser session.** `e2e/s4/browser.sh` gained `GAME_DIR`, `SERVER_CONSOLE`, `RECORD` (with the offline replay at
the end) and `ASSET_OBJECTS` (the profile stage beside the reference stage), so the unmodified client can play against
bots and fetch the chatter through the profile manifest. All three attempts were refused at start by the host memory guard:
the host's free commit was 6,822 MB, 5,238 MB and 4,050 MB, against the 8,000 MB floor. The guard was not overridden. The
command is in `docs/s4-exit-report.md`.

### 9-8. Checks for task 9 [verified, ran]

- **`scripts/gamedll-m1.sh`: all passed**, under both malloc fills (`MALLOC_PERTURB_=1` and `255`). The suite now also
  runs `bots`, the improved hostages, and `zbot_ref` once per C session.
  - The first full run found a test bug: the classic hostage run passed `CSRS_HOSTAGE_AI` set but empty, and
    `hostages.rs` treated it as the improved run. Now only a non-empty value means improved.
  - The coverage tables are now named after the test and its input (`CSRS_COVERAGE_TAG`). Before, the improved hostage
    run overwrote the classic run's table, and each `zbot_ref` session overwrote the previous one.
- **Coverage regenerated** (`docs/s4-coverage.md`, 18 runs): 108 of 159 slots implemented (105 before task 9:
  `CreateFakeClient`, `RunPlayerMove` and `GetFileSize` are new), 95 called by the suite, 0 unsupported or refused.
  Partial calls are now in 2 slots, `MessageEnd` and `DeltaAddEncoder`. The command slots (`ServerCommand`,
  `ServerExecute`, `AddServerCommand`) are full now that the engine has a command buffer.
- Workspace tests: 462 passed, 0 failed. `scripts/clippy.sh`: clean (host, i686, fuzz targets).
  `scripts/wasm-check.sh`: ok for `csrs-text`, `csrs-bsp`, `csrs-world`, and for `csrs-game`, `csrs-engine`,
  `csrs-game-synth` (D21).
- `experiments/synth-run`: i686 and wasm32 equal to x86_64 (3,001 tick hashes), and identical to the run earlier in
  this session.
- Miri (`experiments/miri/run.sh`, `csrs-gamedll` under Stacked and Tree Borrows): no undefined behaviour. The kept
  5a case is still reported, as designed.
- `e2e/s4/bots-net.sh bots1`: as in 9-7. The browser session: refused by the host memory guard, three times.
