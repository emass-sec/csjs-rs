# S4 results: a Rust engine that hosts the unmodified ReGameDLL

Status: **in progress** (started 2026-12-11, session 14, D20). Plan: `BUILD-PLAN.md`, stage S4.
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
[verified, measured]:

| Recording (map) | `PM_Move` calls | `PM_PlayerTrace` (hull 0/1/2) | `PM_TestPlayerPosition` (0/1) | `PM_PointContents` (0/1) | `PM_HullPointContents` / `PM_TraceModel` | `PM_TraceTexture` |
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
player boxes, on the standing and ducked hulls, and some large-hull (2) traces.

**Gaps that 2b and 2c must fill:**
- **The game library's own traces.** `pfnTraceLine` (2,004 calls in the census), `pfnTraceHull`, `pfnPointContents`
  and `pfnTraceTexture` go through the engine's `SV_Move`, not pmove. None is in these recordings. Bullets, line of
  sight and grenades depend on them.
- **The point hull (3) and studio hitboxes.** No pmove trace used hull 3 or a studio model. Hitbox traces against
  players are the bullet path.
- **Hull 2 is thin** (522 traces, one map), and hull 1 is missing on `de_aztec`.
- **Ordinary movement only.** The queries cluster where the scenarios walked. Random queries (2c) cover the
  rest of each map.
