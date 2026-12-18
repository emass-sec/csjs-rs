# unlag-oracle (S4-R R3)

**Question.** Does the Rust engine's lag compensation (`crates/csrs-engine/src/unlag.rs`) rewind the other players
exactly as the engine's own `SV_SetupMoveInterpolant` does, and put them back as `SV_RestoreMoveInterpolant` does
(`engine/server/sv_pmove.c:680-875`), apart from the intended difference D6?

**Method.**
- `oracle.c` is our own command-line driver. It `#include`s the engine's **unmodified** `engine/server/sv_pmove.c`,
  compiled read-only from the fork, to reach its two `static` functions, and defines only the state they read
  (`svs`, `svgame`, `host`, the three cvars, `SV_UPDATE_BACKUP`), a game whose `AllowLagCompensation` answers 1 (as
  ReGameDLL's, `dlls/client.cpp:5461`), and no-op `SV_LinkEdict` and `Cvar_DirectSet`. The rest of `sv_pmove.c` is
  dropped by the linker (`--gc-sections`). The input format is at the top of the file; floats travel as bit patterns.
- `build.sh` compiles it twice in `csrs-ref-build` (GCC 12.2, no network, as the host user), with the flags of
  `experiments/delta-oracle`: `oracle-x87` (the reference server engine's flags) and `oracle-sse2` (plus the SSE2
  reference's IEEE flags, D14: the strict numeric target). `XASH_DEDICATED` is on, as in the server build.
- `crates/csrs-engine/tests/unlag_oracle.rs` drives both through pipes (skipped when they are not built; required in
  `scripts/test-all.sh` step 2a). 20,000 generated scenes per build: 2 to 32 clients; a target at 250 units/s (also
  0, 1 and 2,000); latency 0, 100 ms, 0.5, 1.5, 2 s and random; `lerp_msec` at and past the 100 ms cap, negative;
  update intervals; `sv_maxunlag` 0.5, 0, negative and random; `sv_unlagpush` ±50 ms and 2 s; `sv_unlag 0` and
  `cl_lc 0` (10% each); unspawned players, the moving client among them; dead and `EF_NOINTERP` players; jumps over
  64 units; players missing from frames; non-player entity numbers; repeated send times and 1.5 s gaps; rings with
  fewer than 64 frames sent; the game moving a rewound player during the command. Every 50th scene, all players
  sent 0.05 units off, the D6 case.
- Compared: `has_update`, each client's `sv_interp_t` (the four flags, `mins`, `maxs`, `curpos`, `oldpos`, `newpos`,
  `finalpos`) and every origin after the setup, bit for bit; every origin after the restore, where the only allowed
  difference is D6 (C leaves a player rewound when it moved by no more than `ON_EPSILON` on every axis; the Rust
  engine puts it back exactly).
- A fault test checks the comparison itself: with the oracle answering for the true scene and our side given one
  input off (latency +10 ms, `lerp_msec` +30, `sv_unlagpush` +20 ms, the newest frame dropped), each fault is caught.

**Commands.**
```sh
experiments/unlag-oracle/build.sh           # target/unlag-oracle/oracle-x87, oracle-sse2
scripts/cargo.sh test -p csrs-engine --test unlag_oracle -- --nocapture
```

**Result** (2026-12-16) [verified, run]:
- Build hashes: `oracle-x87` `0a57f3c7…`, `oracle-sse2` `8c0def24…` (GCC 12.2.0).
- **SSE2: 20,000 scenes equal bit for bit** (11,560 rewound, 28,909 players moved); 5,278 restores where C leaves the
  player rewound by at most `ON_EPSILON` and Rust puts it back exactly (D6; most of them from the forced scenes and
  the slow targets, so this is not a frequency in play).
- **x87: 221 scenes differ**, every one first in a value C's x87 build keeps in extended precision: `curpos` 192
  (the interpolation, `sv_pmove.c:821`, rounded once from extended precision; e.g. -35.78584 against -35.785835),
  `moving` 17 (a rounded `curpos` equal to the origin or not), `finalpos` 9 (`finalpush`, a `float`, compared
  unrounded with the send times at `:761`, so the walk stops a frame apart), `nointerp` 3 (the teleport test's
  difference unrounded, `:674`). None in `has_update`, `active`, `firstframe`, `mins`, `maxs` or `oldpos`. The SSE2
  build is the numeric reference (D14) and the C engine the references were recorded with is the SSE2 build.
- Fault test: caught in 38, 40, 104 and 193 of 500 scenes (latency, `lerp_msec`, `sv_unlagpush`, dropped frame); in
  the others a clamp (`sv_maxunlag`, the 100 ms cap) or no rewind hides the fault.

**Limits.** The oracle checks the two functions on generated state, not the engine around them: the frames and the
latency it is given are checked by the engine's own tests (`csrs-game-synth/tests/unlag.rs`) and by the real-library
sessions, not against C. `SV_LinkEdict` is a no-op here; the Rust engine relinks without touches, as C's `false`.
