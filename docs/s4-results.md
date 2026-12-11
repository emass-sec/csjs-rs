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
