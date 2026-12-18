# S2 results: the Rust player movement (`csrs-pmove`) against the C references

Status: **closed** 2026-12-08 (D18). **Verified** in session 10 (built, run and measured unless a line says otherwise);
criterion 3 was measured in S1, session 11. Plan: `BUILD-PLAN.md`,
stage S2. Decisions: D14 (IEEE baseline), D15 (references), D16 (`csrs-math` approved, scope of S2).

## Verdict

| Exit criterion (`BUILD-PLAN.md`, S2) | Result |
|---|---|
| 10,000+ recorded calls bit-identical to the SSE2 reference | **Met.** 21,346 of 21,346 calls exact on the primary strict reference (`sse2full-cov-*`: SSE2 library and SSE2 engine): C1 12,137, C2 2,120, C3 3,168, C4 3,921. "Exact" means the whole state head, the touch list and every world query with its arguments are equal, byte for byte |
| Against x87, only the known divergences of `docs/pmove-format.md` | **Met.** 6 calls take a different path, all of them listed in `docs/pmove-format.md`: duck completion (C1 seq 1621, 4919, 7820; C2 1309) and the step-sound threshold (C3 2265, 2295). The numeric differences are the ones the SSE2 C library has too: the per-call reports are **identical files** for the Rust and the SSE2 C library on all eight x87 and mixed recordings |
| Swapped into the S1 library, a 5-minute walk without rubber-banding | **Met as a measurement** in S1 (session 11, `docs/s1-results.md`): 0 prediction errors and 0 teleports in 300 s (18,043 client frames) with `csrs-pmove` in the server. This is measured prediction consistency. Nobody watched the headless session, so the absence of visible rubber-banding is **not visually confirmed** |

Also measured:
- **WebAssembly.** The same Rust code compiled for `wasm32-unknown-emscripten` (Emscripten 4.0.23, the client's
  toolchain) gives a per-call report identical to the native one on all 12 recordings (strict pass on the four primary
  ones).
- **No platform math.** The i686 library imports no math function (undefined dynamic symbols listed with `nm -D`: no
  `sin`, `cos`, `sqrt`, `pow`, `atan`, `acos`, `exp`, `log`, `fma`). Trigonometry comes from `csrs-math`, square roots are
  the IEEE instruction.
- **Regression test.** A synthetic course (below) gives the same pinned digest on x86_64, i686 and wasm32.

## What was built

| Crate or file | What it is | Licence |
|---|---|---|
| `crates/csrs-math` | Arm optimized-routines' `sinf`, `cosf`, `sincosf` in Rust, `no_std`, no `unsafe`, no dependencies (D16, `docs/math-functions.md`) | MIT OR Apache-2.0 WITH LLVM-exception (upstream) |
| `crates/csrs-pmove` | the movement code: a translation of ReGameDLL's `pm_shared.cpp` (about 1,800 lines with comments), `#[repr(C)]` `playermove_t`, the `World` trait for engine queries, explicit state in place of C globals | GPL-3.0-or-later; Half-Life SDK derived (`NOTICE`) |
| `crates/csrs-pmove-dll` | `csrs-pmove` behind the game-library ABI: `GiveFnptrsToDll`, `GetEntityAPI` (version 140, slots 34-36 `PM_Move`, `PM_Init`, `PM_FindTextureType`), exported `rgStuckLast` | GPL-3.0-or-later |
| `scripts/s2-parity.sh` | the parity run: builds both libraries, replays the 12 recordings natively and in wasm, checks the criteria above | |
| `scripts/test-pmove.sh` | the routine tests on x86_64, i686 and wasm32 | |
| `scripts/build-pmove-wasm.sh`, `RUST=1 scripts/pm-replay-wasm.sh` | pm-replay for Emscripten with the Rust library linked in (feature `rust-pmove` of `csrs-spy`) | |

Design (from session 9, unchanged): the engine's `playermove_t` is used in place, with no copy. Every engine query goes through
`World`: `Callbacks` forwards to the function pointers in the struct, and a native Rust backend can implement the same
trait later (`docs/world-query.md`). `PmState` holds what the C code keeps in globals and statics: the stuck table and
offsets, the stuck check times, the wading step counter and the texture table. `GameInputs` holds what ReGameDLL reads
outside `playermove_t`: the cvars, the player object's API fields and the freeze period.

## Canonical variant (S2 task 5): applied, **for your confirmation**

The port matches the ReGameDLL build that the reference server runs, as compiled by the fork's `server/Dockerfile`:
- **Defines on:** `REGAMEDLL_FIXES`, `REGAMEDLL_ADD`, `REGAMEDLL_API`, `CLIENT_WEAPONS`, `BUILD_LATEST`, `USE_QSTRING`.
- **Defines off:** `CLIENT_DLL`; `PLAY_GAMEDLL` (so `real_t` is `float`); `REGAMEDLL_SSE`; `HAVE_OPT_STRTOOLS`.
- **Arithmetic:** IEEE binary32/binary64 as the SSE2 build computes it (D14).
- **Defaults:** all `m_MovementVersion` branches are taken with version 0.0.0, as on a server whose clients send no
  `cl_pmove_version`. The other branches are ported too.
- **The client's copy** (`cs16-client/pm_shared`) is not the canonical variant. Its only difference on the recordings is
  musl's sine and cosine (`experiments/client-parity/`). Its prediction-only paths are documented below, not ported.

**FMA contraction needs no compiler flags.** Rust does not contract `a * b + c` into a fused multiply-add on its own
(inherited from `docs/math-functions.md`). The crates' sources contain no `mul_add`: a test scans them, and clippy bans it
where available. The measured bit-identity on i686 (SSE2) and wasm32, and the identical synthetic digest on x86_64, agree
with this.

## How it was checked

- **Replay** (`crates/csrs-spy/src/bin/pm-replay.rs`, unchanged since session 9 apart from the `rust-pmove` feature):
  1. pm-replay loads the Rust library exactly like a `cs_server.so`, with `dlopen`, `GetEntityAPI` and `PM_Init`, then
     `PM_Move` for each recorded call.
  2. Each call starts from the recorded state and entities.
  3. Every callback is answered from the recording after its arguments are checked.
  4. `rgStuckLast` is resynced from the recording before each call, as for the C libraries.
- **Same verdict as the C reference, call by call.** The SSE2 C library was replayed on the same recordings. The Rust TSV
  report (class, number of differing fields, largest ULP difference and first difference, per call) is byte-identical to
  the C one on every recording.
- **The library under test** is named in each report by its sha256 (session 10 build: `2cd4eb3b...`).

| Recording | Library and engine of the recording | Rust: exact / numeric / path | Same as SSE2 C | wasm = native |
|---|---|---|---|---|
| `sse2full-cov-basics` (C1) | SSE2 + SSE2 | 12,137 / 0 / 0 | strict pass | yes |
| `sse2full-cov-ladders` (C2) | SSE2 + SSE2 | 2,120 / 0 / 0 | strict pass | yes |
| `sse2full-cov-oilrig` (C3) | SSE2 + SSE2 | 3,168 / 0 / 0 | strict pass | yes |
| `sse2full-cov-shallow-water` (C4) | SSE2 + SSE2 | 3,921 / 0 / 0 | strict pass | yes |
| `sse2-cov-*` (C1-C4) | SSE2 + x87 engine | 21,242 / 0 / 0 | yes | yes |
| `cov-basics` | x87 + x87 | 5,272 / 6,762 / 3 (1621, 4919, 7820) | yes | yes |
| `cov-ladders` | x87 + x87 | 1,891 / 227 / 1 (1309) | yes | yes |
| `cov-oilrig` | x87 + x87 | 823 / 2,346 / 2 (2265, 2295) | yes | yes |
| `cov-shallow-water` | x87 + x87 | 1,010 / 2,910 / 0 | yes | yes |

The first build passed all of this. The only change after it is the stuck-offset index fix below, which no recording
reaches; the whole table was rerun after it. The older browser sessions (`session1`-`session5`) have v1 recordings only,
which pm-replay does not read.

## Paths the recordings do not reach: checked by reading

Replay only proves what the recordings exercise (`docs/movement-coverage.md`, "Not exercised"). Each path below was
compared statement by statement with `pm_shared.cpp`, including the C types of every expression. Each row is
**verified by reading**, not by running.

| Path | Lines in `pm_shared.cpp` | Result |
|---|---|---|
| Step sounds on dirt, tile (the fifth-sound roll), slosh, snow; the wading skip counter; `runfuncs == 0` | 171-322 | equal, including the sample order (`step1, step3, step2, step4`) and the counter's post-increment |
| Step volume and timing for each surface; duck and ladder adjustments | 375-496 | equal; `knee`/`feet` heights and the 0.35 factor in double, as in C |
| `PM_FlyMove_New` (`mp_flymove_method` != 0) | 645-814 | equal, except the `endVelocity` values, which C computes from an uninitialised variable and never uses |
| Water currents | 1605-1614 | equal (the scale `50.0 * waterlevel` is an exact integer, so float or double evaluation agree) |
| Stamina slowdown with `mp_stamina_restore_rate > 0` | 1060-1078 | **not ported**: needs `powf` (deferred by D16). The Rust code panics with a message; the default is 0 |
| Client unstick loop (`server == 0`) | 1736-1759 | equal |
| Spectator `IN_RUN` speed-up; movement version 1.0 branches | 1893-1900, 1929, 1639 | equal |
| Blocked unduck, `PM_FixPlayerCrouchStuck`, `unduck_method`/`PLAYER_PREVENT_DDUCK` | 2001-2101 | equal |
| `PLAYER_PREVENT_DUCK`/`_JUMP`/`_CLIMB`, freeze-time cvars | 2123-2132, 2694-2699, 3185 | equal; the freeze period is a `GameInputs` field |
| Water jump (`PM_WaterJump`, the ledge test of `PM_CheckWaterJump`) | 2379-2401, 2817-2890 | equal |
| `MOVETYPE_TOSS`/`BOUNCE` (`PM_Physics_Toss`, `PM_PushEntity`, `PM_AddGravity`) | 2403-2543 | equal |
| Long jump (`slj`), long-jump force and height, auto-bunnyhopping, mega-bunny-jumping fields | 2587-2812 | equal |
| Dead player (`PM_CheckParameters`, the unduck when dead) | 3004-3072 | equal |
| Unknown movetype message | 3201 | equal |

One fix came from this review. `PM_GetRandomStuckOffsets` computes `idx % ARRAYSIZE(...)` with `idx` converted to the
32-bit `size_t`; the Rust code now does the same. The two forms differ only for a negative index, after 2^31 stuck
retries, which is unreachable in practice.

## Deliberate differences from the C code

None of them is reachable with valid input (**verified by reading**):
- `PM_FlyMove_New`'s unused `endVelocity` arithmetic is not computed: it reads an uninitialised variable, and its values
  never reach the movement state.
- `PM_AddToTouched` with 600 touches already listed: C prints a message and then writes past the end of the array. Rust
  prints the same message and drops the entry.
- An out-of-range index (player index, hit entity, entity counts from the engine) panics instead of reading arbitrary
  memory. A panic in an `extern "C"` function aborts the process (**recalled**: the Rust behaviour since 1.81).
- `mp_stamina_restore_rate > 0` panics (above).

## For the host (S1 swap-in), from reading

- `GameInputs` must carry the server's real values: `mp_flymove_method`, `mp_stamina_restore_rate`, `mp_unduck_method`,
  `mp_freezetime_duck`/`_jump`, `mp_jump_height`, `sv_autobunnyhopping`, `sv_enablebunnyhopping`, the freeze period, and
  the player's API fields. `csrs-pmove-dll` passes the defaults, which every recording used.
- ReGameDLL's `PM_Move` also stores the command, after the movement code has changed it, in the player object
  (`SetLastUserCommand`, `pm_shared.cpp:3538-3541`). That is game state, not movement; the S1 library must do it if it
  needs it.
- `g_onladder` (declared at :13, set at :3180-3193) has no reader outside `pm_shared.cpp` (searched the whole ReGameDLL tree): not exported.
- The stuck check times are internal to the C code as well (a function static), so they are not exported. pm-replay
  needs no resync for them: every stuck call matched.

## Routine tests (`scripts/test-pmove.sh`)

- `tests/no_platform_math.rs`: the source scan of `csrs-math`, applied to `csrs-pmove` (`sqrt` stays allowed).
- `tests/synthetic.rs`, the synthetic course:
  - a world of two planes (a floor and a wall);
  - 2,400 commands of walking, strafing, turning through every quadrant, jumping, ducking and sliding along the wall.
    The test asserts that each behaviour is reached: 1,635 calls on the ground, 765 in the air, 358 ducked, 12 jumps,
    497 with wall contact, 37 sounds;
  - a digest of the state after every command and of the side effects must equal the pinned value. It is equal on
    x86_64, i686 and wasm32.

  It needs no game data or recording, so it can run in CI. It detects accidental changes and differences between
  targets. Parity with C stays the job of `scripts/s2-parity.sh`, which needs the private recordings.

## Not done in S2, by decision (D16)

- **Client prediction-only paths** (`CLIENT_DLL` code, the client's `server == 0` and `runfuncs == 0` runs in its own
  build): documented here and in `docs/movement-coverage.md`, to be checked in the client and integration stages (S4).
- **Cumulative drift.** Replay starts every call from the recorded state, so it measures per-call parity, not drift over
  a free run. This belongs to the integration tests with the Rust collision code and the unmodified client.
- **`atan2f`, `acosf`, `powf`:** deferred until a stage needs them.
- **The S1 swap-in criterion**, after S1.
- `numas13/xash3d-sdk` (named in S2 task 4 as a design reference) was not consulted, and nothing is derived from it.
