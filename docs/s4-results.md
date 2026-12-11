# S4 results: a Rust engine that hosts the unmodified ReGameDLL

Status: **in progress** (started 2026-12-11, session 14, D20). Done: tasks 1, 2a, 2c. Next: 2b, 2d. Plan:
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
