# S4 results: a Rust engine that hosts the unmodified ReGameDLL

Status: **in progress** (started 2026-12-11, session 14, D20). Done: tasks 1 and 2 (2a-2d). Next: task 3, `csrs-bsp`. Plan:
`BUILD-PLAN.md`, stage S4.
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
