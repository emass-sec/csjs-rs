# Floating point: x87, SSE2 and the Rust movement code (S2 measurements)

Status: rewritten 2026-12-07 with measurements; session 9 (same day) added the SSE2-library-plus-SSE2-engine recordings
(the primary strict reference, D15), the math-function measurements and the client-parity results
(`docs/math-functions.md`, `experiments/math-parity/`, `experiments/client-parity/`). It replaces the S0.5 note, which predicted these effects from the code without
measuring them. Every number below is **verified** (built, run or measured in this session), unless it is marked
**inferred** or **recalled**. Line numbers refer to ReGameDLL `pm_shared/pm_shared.cpp` unless a file is named. Builds and tools:
`refs/README.md`.

## Decision (D14, 2026-12-07, owner)

`csrs-pmove` adopts **standard IEEE 754 semantics**:
- every `f32` operation is rounded to single precision;
- `f64` is used exactly where the C source promotes to double;
- no fused multiply-add;
- no x87 emulation.

The goal is one Rust movement implementation shared by the native server and the WebAssembly client.

There are three references:

| Reference | Binary | Comparison | Role |
|---|---|---|---|
| **x87 original** | the server image's `cs_server.so` and `xash` | diagnostic | historical server behaviour; all S0.5 goldens |
| **SSE2** | the same source, with `-mfpmath=sse -msse2 -ffp-contract=off -fno-fast-math`; library **and** engine (D15). Recordings `sse2full-cov-*` | **strict, bit for bit** | numerical parity of the Rust translation |
| **WebAssembly client** | `cs16-client/pm_shared/`, built with Emscripten 4.0.23 | measured (session 9) | client-side prediction. **Equal to the SSE2 server except where musl's `sinf`/`cosf` differ from glibc's**: 113 of 21,342 calls, numeric only ("Client" below) |

## Summary of the measurements

1. **The SSE2 reference is a sound strict oracle.**
   - The SSE2 library replays its own recordings bit for bit: **21,242 of 21,242 calls** in four sessions.
   - The original x87 library does the same on its own recordings: **33,675 of 33,675** in five sessions, plus 12,033 in a new one.
   - Both are deterministic, given the recorded inputs and world answers.
2. **Arithmetic differences alone, x87 against SSE2, with identical inputs, start states and world answers:**
   - 54% of calls give identical results.
   - 46% differ only in float values, mostly by 1 to 3 ULP.
   - **6 calls in 33,675 (0.018%) take a different path.** All 6 sit at one of two exact thresholds:
     - duck completion;
     - the walking-footstep speed.

   In the other direction (the x87 library on the SSE2 recordings), the result is the same: 4 path differences, at the same thresholds.
3. **The engine matters for collision parity.**
   - **Engine builds compared.** Asked the same 148,512 recorded world queries again, the image's engine reproduces every answer.
     The SSE2 engine differs in 2,174 of them (1.5%):
     - 3% of player traces;
     - 8% of model traces;
     - nothing else.
   - **What differs.** Mostly last bits. However, 8 traces in 4 calls hit a different surface.
   - **Consequence.** An SSE2 engine reference is needed once Rust answers world queries itself. Details are in "Engine" below.
4. **The math library is the only measured cause of client/server differences** (session 9). Movement calls one
   transcendental function, `sincosf`. glibc 2.36's equals Arm optimized-routines' on all 2^32 inputs; a Rust port of it
   does too; the browser client's musl does not ("Math library", "Client"). Earlier estimate:
   - **glibc against musl.** glibc's `sinf`/`cosf` (both server references, on i386 and x86_64 alike) and the Rust `libm` crate (a
     musl port, used by Rust on wasm) differ by 1 ULP on about 0.1% of inputs in [-2π, 2π].
   - **Effect on the recordings.** 0.4-0.6% of recorded calls feed such an input to `AngleVectors`.
   - Details are in "Math library" below.
5. **In the movement library, no gameplay-relevant difference was found beyond the two threshold cases.**
   - The largest velocity difference within one call is 6.1e-5 units/s (in the "velocity above the maximum" test). In ordinary
     movement it is 1.5e-5 to 4.6e-5 units/s.
   - The position after a call was identical in every call, because the movement code takes its new origin from the engine's
     trace answers, which the replay supplies from the recording. Only the trace *arguments* differed, by at most 1.2e-4 units.
   - A player cannot perceive either. Both are far below what the network rounds away: the protocol sends coordinates with
     at most 1/8 unit precision [recalled: delta encoding of origin]. Measured per call only; drift over a session is not measured
     (see "Limits").

## What each build computes with

All of the following was checked from the compiler's own assembly output (`-S` with each file's exact compile command; nothing was
disassembled), from `__FLT_EVAL_METHOD__`, and from `-Q --help=target`. Counts are in `refs/README.md`.

| Part | x87 original | SSE2 reference |
|---|---|---|
| ReGameDLL compile flags | `-m32 -O3 -msse3 -mtune=generic`, no `-mfpmath` (`regamedll/CMakeLists.txt:73-75, 108-113`; `server/Dockerfile:24-31`) | the same, plus the four flags above |
| Float arithmetic | x87, `__FLT_EVAL_METHOD__ 2`: intermediates in 80-bit registers, rounded to `float` only where the optimiser stores them; `-ffp-contract=fast` (no effect: there are no FMA instructions) | SSE scalar, `__FLT_EVAL_METHOD__ 0`; **0 x87 arithmetic instructions** in the whole library |
| Auto-vectorised parts | 42 packed SSE instructions (`addps`, `mulps`) in the movement files. They round per element, so even the x87 build is partly IEEE single precision | the same 42 |
| Math library | glibc's **single-precision** functions: `sincosf` 12, `sqrtf` 4, `atan2f` 2, `acosf` 1, `powf` 1, and `sqrt` (double) 1 | the same calls |
| Double promotions | evaluated in x87 extended precision, like everything else | `cvtss2sd` 52, `mulsd` 34 in the movement files: the places where the C source mixes `float` with a `double` constant |
| Engine (Xash3D) | `-m32 -O3 -march=pentium-m -mtune=core2` (waf `-T release -4`), x87, `__FLT_EVAL_METHOD__ 2` | the same, plus the four flags; 0 x87 arithmetic instructions |
| Run-time FP environment | x87 control word `0x037f` (extended precision, round to nearest), MXCSR `0x1f80` (no flush-to-zero, no denormals-are-zero), recorded per session in STREAM_INFO | the same values |

**Correction to the S0.5 note.**
- `Q_sin`/`Q_cos` expand to `sin`/`cos` (`public/strtools.h:103` and neighbours). In C++ with a `float` argument, the `<cmath>` overload
  resolves to the single-precision function.
- GCC then merges each `sin` and `cos` pair into one `sincosf` call. The movement code therefore uses glibc's `sincosf`, not
  double `sin`/`cos`.
- `real_t` is `float` in this build (`common/mathlib.h:30-36`).

**What the Rust port must mirror.**
- Round every `float` operation, which Rust does by default.
- Compute in `f64` exactly where the SSE2 assembly shows `cvtss2sd`/`mulsd`/`addsd`. Example: `flDuckTime / 1000.0` at :2164 is a
  double division.
- Call math functions that give the same results as glibc's `sincosf`, `atan2f`, `acosf`, `powf` (see "Math library" below).

## Method: isolating arithmetic

`scripts/pm-replay.sh` (`crates/csrs-spy/src/bin/pm-replay.rs`) loads a `cs_server.so` in an isolated process (no network) and runs
`PM_Move` for every recorded call:
- **Identical state.** It writes the recorded struct, command, entity lists, `physinfo`, movevars and hull data before each call,
  and restores the library's hidden state: the `rgStuckLast` throttle, checked and resynchronised per call.
- **Identical world answers.** It answers every engine callback from the recording, in recorded order. A query whose arguments
  differ is still answered from the recording, and the difference is reported.
- **Resync per call.** Each call starts from the recorded state, never from the replayed result. One rounding difference
  therefore shows up once, and does not cascade.
- **Strict result first, diagnostics second.** A run passes only if every argument and every state byte after the call is identical.
  - **Numeric** calls differ only in float values, along the same path.
  - **Logic** calls take a different path: a different query sequence, integer, flag or count.
  - For each float field, the report lists the ULP distance, the absolute error and a histogram. For logic calls it shows the first
    differing query. Exact, numeric and logic counts are also given per scenario segment.
  - After a path difference, the rest of that call is answered neutrally and is not compared.
- **Harness check.** The image's own library on its own recordings gives 33,675 exact calls out of 33,675. That full-stream replay
  also confirms the hidden-counter reconstruction (`docs/pmove-format.md`).

## Results: x87 library against SSE2 library

**Same inputs (SSE2 library replaying the x87 recordings):**

| Recording | Calls | Exact | Numeric | Logic |
|---|---:|---:|---:|---:|
| C1 basics (de_dust2) | 12,037 | 5,272 | 6,762 | 3 |
| C2 ladders (de_nuke) | 2,119 | 1,891 | 227 | 1 |
| C3 oilrig (elevator, swimming) | 3,171 | 823 | 2,346 | 2 |
| C4 shallow water (de_aztec) | 3,920 | 1,010 | 2,910 | 0 |
| session 5 (browser play, de_dust2) | 12,428 | 9,149 | 3,279 | 0 |
| **Total** | **33,675** | **18,145 (53.9%)** | **15,524 (46.1%)** | **6** |

**Numeric calls, by the largest ULP distance anywhere in the call:**

| ULP | 1 | 2-3 | 4-15 | 16-255 | 256-65535 | 65536 or more |
|---|---:|---:|---:|---:|---:|---:|
| Numeric calls | 6,064 | 8,987 | 300 | 155 | 18 | 0 |

**Mirror direction (x87 library replaying the SSE2 recordings):** 21,242 calls; 9,896 exact, 11,342 numeric, 4 logic. The 4 logic
calls are the duck threshold again, at the same places in the scenarios.

**Fields that differ** (all five x87 recordings; "times" counts calls):

| Field | Times | Max ULP | Max absolute |
|---|---:|---:|---:|
| `forward[0..1]`, `right[0..1]` (view vectors from `AngleVectors`) | 8,000-8,900 each | 64 | 1.2e-7 |
| `velocity[0..2]` | 703-3,063 each | 1,973 | 6.1e-5 units/s |
| `touch.trace.deltavelocity[0..2]` (velocity change per touch) | 164-3,162 | 2,743 | 4.6e-5 units/s |
| `punchangle[0..2]` | 49-141 | 103 | 4.8e-7 degrees |
| `view_ofs[2]` (eye height during duck) | 134 | 38 | 3.3e-6 units |
| `PlayerTrace` start and end arguments | 1-125 | 5 | 1.2e-4 units |
| `angles` | 1-88 | 2 | 7.6e-6 degrees |

**Per scenario segment** (largest absolute velocity difference after a numeric call; the origin after the call never differed):

| Segment | Numeric calls | Velocity (units/s) | Segment | Numeric calls | Velocity (units/s) |
|---|---:|---:|---|---:|---:|
| walk and turn | 986 | 3.1e-5 | ladder 0 to 3 (C2) | 7-107 | 1.5e-5 |
| walk slowly and duck-walk | 457 | 7.6e-6 | swim (C3) | 534 | 3.1e-5 |
| jump in place | 213 | 1.5e-5 | elevator ride (C3) | 697 | 1.5e-5 |
| bunny hop | 884 | 1.5e-5 | fall from height (C3) | 402 | 0 |
| air strafe | 725 | 1.5e-5 | wade in water 0, 2, 3 and 4 (C4) | 861-1,041 | 4.6e-5 |
| crouch jump and ducked jump | 447 | 1.5e-5 | stuck in the riverbed (C4) | 0 | 0 |
| players collide, stand on a player | 47-307 | 9.5e-7 | session 5 (browser play) | 3,279 | 3.1e-5 |
| velocity above the maximum, then NaN | 214 | 6.1e-5 | base velocity (conveyor) | 510 | 1.5e-5 |

How to read these numbers:
- **Large ULP counts on small values are not large errors.** 2,743 ULP of a velocity change close to zero is still only 4.6e-5 units/s.
  The absolute column is the one that matters for gameplay.
- **Where the differences concentrate.** Walking and turning, bunny hopping, air strafing, swimming and wading have the most numeric
  calls. Ladders have the fewest.

## Gameplay-relevant differences

| Area | Measured difference | Gameplay effect |
|---|---|---|
| **Duck completion** (`PM_Duck`, :2164: `flDuckTime / 1000.0 <= 1.0 - TIME_TO_DUCK`, `TIME_TO_DUCK` 0.4 at `pm_shared.h:61`) | At `flDuckTime == 600` the two sides of the comparison are equal in double precision: SSE2 finishes the duck. In x87 extended precision the left side is 2.2e-17 larger: x87 finishes **one command later** (10 ms at 100 commands/s). Verified by exact arithmetic and by 4 calls in C1 and C2 (seq 1621, 4919, 7820, 1309), in both directions | Duck reaches full height 10 ms later on the historical server. The hull switch happens at a different command, so the following traces differ. Not noticeable to a player, but a real behavioural difference |
| **Footstep speed** (`PM_UpdateStepSound`, :395: `speed <= 150.0`) | On the oilrig elevator the speed computed in extended precision is 150.0000044. Rounded to `float` it is exactly 150.0. SSE2 takes the slow-walk branch (step timer 400 ms); x87 takes the normal branch (300 ms). 2 calls in C3 (seq 2265, 2295) | Different footstep timing when the speed is exactly at the walk/run boundary. Audio only. The step timer is predicted state, so the prediction may differ |
| **Acceleration, friction, air acceleration** | velocity, last bits only: at most 6.1e-5 units/s within one call | none perceptible |
| **Jump and bunny hop** | numeric only. `PM_PreventMegaBunnyJumping` (speed against 1.2 x `maxspeed`) and the jump checks never took a different path | none observed |
| **Collision thresholds** (`normal.z` against 0.7 for ground, step height, stuck checks) | no path difference in the library. Trace arguments drifted by at most 1.2e-4 units. 186 queries were answered from the recording despite drifted arguments | with the recorded answers, none. **The engine's own answers do change**: with the SSE2 engine, 4 commands on de_aztec hit a 0.97 slope (walkable ground) instead of another entity's vertical plane, and about 300 traces per scenario touch at fraction 0 instead of about 1e-6 ("Engine" below). That decides which surface the player clips against, for one command at a time |
| **View vectors and punch angle** | 1-2 ULP in most calls | none: below what the client can display |
| **View vectors from `sin`/`cos`** | the math library, not x87: glibc and musl-style `libm` differ by 1 ULP for 0.56% of recorded commands | none perceptible; matters only for bit parity between server and wasm ("Math library") |
| **Prediction** | not measured | see "Client" below |

**Decision consequence (requirement: no x87 emulation without a demonstrated need).** The two threshold cases are the only
measured behavioural differences between the historical server and IEEE arithmetic. Neither changes what a player can see or do.
The Rust port therefore follows IEEE (the SSE2 reference), and the two cases are listed as **known divergences from the historical
server**: `docs/pmove-format.md`, "Known divergences". If a later free-run or live test shows a meaningful effect, a narrowly scoped
fix (computing one comparison in higher precision) is preferable to general x87 emulation.

## Engine: does collision need its own SSE2 reference?

**The question.** ReGameDLL's movement code asks the engine about the world: traces, point contents and the stuck test. A Rust
server will eventually answer those queries itself (approach C). That raises two questions:
- Does the engine's arithmetic change the answers?
- If it does, which engine should the Rust world queries be compared against?

**The experiment.** `crates/csrs-spy/src/ffi_reask.rs`, run with `REASK=<recording>`:
1. A live server loads the same map and runs the scenario, so the engine has the real `model_t` data loaded.
2. After the session, it puts each recorded call's state into the engine's struct. Model pointers are translated by name.
3. It asks every recorded world query again through the engine's own callbacks, and compares the answer with the recorded one,
   field by field.

Calls with a model never seen live (another player's studio model) are skipped and counted.

| Recording | Engine | Queries asked again | Different answers | Calls skipped |
|---|---|---:|---:|---:|
| C1 basics (de_dust2) | x87 (image) | 63,048 | **0** | 0 |
| C1 basics | SSE2 | 63,048 | 651 (all `PlayerTrace`) | 0 |
| C2 ladders (de_nuke) | x87 (image) | 20,183 | **0** | 0 |
| C2 ladders | SSE2 | 20,183 | 83 (all `TraceModel`) | 0 |
| C3 oilrig (as_oilrig) | x87 (image) | 26,203 | **0** | 0 |
| C3 oilrig | SSE2 | 26,203 | 7 (all `TraceModel`) | 0 |
| C4 shallow water (de_aztec) | x87 (image) | 39,078 | **0** | 0 |
| C4 shallow water | SSE2 | 39,078 | 1,433 (all `PlayerTrace`) | 0 |
| **Total** | x87 / SSE2 | 148,512 | **0** / **2,174 (1.5%)** | 0 |

What the re-ask shows:
- **The method is exact.** The image's own engine, asked the recorded questions again from a different live session, gives
  identical answers to all 148,512 queries. So world queries are a pure function of the recorded state, the entity lists and the
  map, and a re-ask difference can only come from the engine build.
- **Only traces differ.** `PointContents`, `TestPlayerPosition`, `HullPointContents`, `HullForBsp`, model type and bounds, and
  texture traces are identical with the SSE2 engine. Differences appear in:
  - `PlayerTrace`: 2,084 of 69,716, that is 3.0%;
  - `TraceModel` (ladders and the elevator): 90 of 1,145, that is 7.9%.
- **Mostly last bits.** End positions differ by at most 4.6e-4 units, plane distances by 1 to 4 ULP, and fractions by up to
  5e-4.
- **Some near-contacts flip.** About 300 traces per scenario hit at a tiny fraction (around 1e-6) in one build and at exactly
  0 in the other. That shows up as a huge ULP count, because the two values are separated by zero.
- **8 traces in 4 calls take a different collision decision.** These are on de_aztec, in the "wade in water 2" segment:
  seq 2235 and 2243-2245.
  - **x87 engine:** the player trace hits entity 2 at fraction 3.1e-6, on a vertical plane (normal 0, 1, 0).
  - **SSE2 engine:** it reports fraction 0, and the next trace hits the world on a sloped plane with normal z 0.97. That is above
    the 0.7 ground threshold, so the slope counts as walkable ground.

  This is a near-tie between two surfaces, and the build decides which one is hit first. With the same movement code, the
  player would clip against a different surface in those four commands.
- **Conclusion (requirement 7): yes, collision needs its own SSE2 reference.**
  - **Recorded replay.** Movement-only tests with recorded answers do not need the engine reference: they only need recordings
    made with a known engine.
  - **Native Rust collision.** Once native Rust collision answers queries (`docs/world-query.md`, S4), its answers must be compared
    bit for bit with the **SSE2 engine**. The x87 engine serves only for diagnosis.
  - **Where to look first.** The near-contact and tie-breaking cases above are where the port is most likely to differ. Each one is
    a small, recorded test case.
- **New recordings with both SSE2 builds.** Strict tests that cover the whole server need recordings made with the SSE2 library
  **and** the SSE2 engine (`GAMELIB=` and `ENGINE=` together). This is a one-line change to the scenario runner's call. The
  current `sse2-cov-*` recordings use the SSE2 library with the image's engine.

**Engine instruction census.** In the collision and world-query files (`pm_trace.c`, `pm_surface.c`, `sv_pmove.c`, `world.c`,
`sv_world.c`, `sv_phys.c`, `mod_bmodel.c`, `xash3d_mathlib.c`):
- **x87 build:** 1,621 x87 arithmetic instructions.
- **SSE2 build:** none.

The x87 engine also switches the x87 control word in place and restores it right after: the usual GCC pattern for
float-to-integer truncation [inferred from the pattern].

## Math library

**The libm in use.** The movement code calls `sincosf`, `atan2f`, `acosf`, `powf`, `sqrtf` and `sqrt`. These bind to the server
image's glibc 2.36 (`libm.so.6`; the library imports `sincosf@GLIBC_2.1`, read from our own SSE2 build's dynamic symbol table).
- Both server references use the same glibc in the same process, so libm adds no difference between x87 and SSE2.
- `sqrt` and `sqrtf` are exactly rounded by IEEE 754, so they are the same everywhere.

**Experiment `experiments/libm-parity/`** (verified 2026-12-07). It compares every `f32` in [-2π, 2π] (2.17 billion inputs):
- **glibc's `sincosf` against glibc's `sinf`/`cosf`:** identical.
- **glibc i386 against glibc x86_64** (run in the server image): identical counts throughout. That is consistent with the same
  implementation on both architectures, but it was not compared value by value.
- **glibc against the `libm` crate 0.2.16:**
  - `sinf` differs for 2,021,476 inputs and `cosf` for 848,060 (about 0.1%), always by 1 ULP;
  - the `libm` crate is closer to the correctly rounded result: it differs from the rounded double in 21,654 (sin) and 45,760 (cos)
    cases, against glibc's 2,041,926 and 892,972.
- **In the recordings:** 306 of 54,908 `PM_Move` calls (0.56%) feed at least one such input to `sin`/`cos` through
  `AngleVectors`. That covers the final view angles and an approximation of `PM_CalcRoll`'s angles; 219 calls from the final view
  angles alone. Those calls would fail the strict SSE2 comparison if the port used the `libm` crate. The count is a bound on this
  cause only: `atan2f`, `acosf` and `powf` were not measured.

**Session 9: all candidates measured** (`docs/math-functions.md` has the tables; `experiments/math-parity/`).
- **Only `sincosf` matters for movement.** Over 21,346 replayed calls the movement code made 130,050 `sincosf` calls and
  none to `sinf`, `cosf`, `acosf`, `atan2f` or `powf` (LD_PRELOAD shim). `powf` sits behind `mp_stamina_restore_rate > 0`
  (default 0); `atan2f` and `acosf` are never called.
- **glibc is Arm's algorithm, verified, not assumed.** On SSE2 CPUs glibc 2.36 i386 dispatches `sinf`/`cosf`/`sincosf` to its
  generic C code built with SSE2, which is Arm's. The sources match line for line. Over all 2^32 inputs, glibc, Arm upstream
  (built here) and a throwaway Rust port of Arm's code give identical results. glibc's i386 `acosf`/`atan2f` are x87
  assembly and differ from Arm's.
- **The client's libm is musl's FreeBSD-derived code.** It differs from glibc by 1 ULP on about 0.7% of all inputs (sine
  28.8 M, cosine 27.6 M of 4.29 G). The Rust `libm` crate is the same algorithm.
- **Effect.** With the libm swapped, the SSE2 server library gives 113 numeric calls (Rust `libm` crate) or none (Arm, the
  Rust port). No libm choice changed a path.
- **Proposal**: a shared `csrs-math` crate with the Rust port of Arm's `sinf`/`cosf`/`sincosf`, exhaustively verified
  against glibc (`docs/math-functions.md`, section 5). **Waiting for your approval.**

## Client: measured (session 9)

Full method and tables: `experiments/client-parity/README.md`.

**Why it could not be assumed.** The client's movement code is a different source (`cs16-client/pm_shared/pm_shared.cpp`,
3,248 lines, against ReGameDLL's 3,581; a whitespace-insensitive diff shows 6,829 changed lines). It is compiled by
Emscripten (clang) to WebAssembly, with a different math library.

**How it was measured.** The client's three movement files run unchanged behind pm-replay, on the primary recordings:
- natively, with GCC 12.2 and the SSE2 flags;
- natively, with the libm swapped by the LD_PRELOAD shim;
- in wasm, built with Emscripten 4.0.23 and the client's own flags, with pm-replay itself built for
  `wasm32-unknown-emscripten`.

The structure layouts are identical on i386 and wasm32. The client build was reproduced byte for byte (`__DATE__` pinned),
and its movement objects are the ones linked into the wasm replay.

| Movement code | libm | Exact | Numeric | Path |
|---|---|---:|---:|---:|
| SSE2 server library | glibc | 21,346 | 0 | 0 |
| client, native SSE2 | glibc | 21,343 | 0 | 3* |
| client, native SSE2 | Rust `libm` crate (musl's algorithm) | 21,230 | 113 | 3* |
| client, wasm (deployed objects) | Emscripten musl | 21,230 | 113 | 3* |

\* Stale bytes after the NUL of the texture-name buffer: the client copies with `strcpy`
(`cs16-client/pm_shared/pm_shared.cpp:401`), ReGameDLL with `Q_strlcpy` (`pm_shared.cpp:367`). Not movement.

**Answer.**
- **Same results apart from libm.** Apart from `sinf`/`cosf`, the client computes exactly what the SSE2 server computes on
  C1-C4.
- **Compiler and target change nothing.** The wasm and native-with-musl reports are byte-identical, call by call. Compiling
  with clang to WebAssembly instead of GCC to SSE2 makes no measurable difference here.
- **The duck and footstep thresholds follow the SSE2 branch.** They take the SSE2 branch in the client too. No call on these
  recordings differed in path.
- **Size of the libm difference.** It touches 0.53% of `PM_Move` calls. View vectors differ by at most 2 ULP, velocity by
  at most 3.1e-5 units/s, and the origin never differs.

**Still open.**
- The client's prediction-only paths (`server == 0`) are not exercised by server recordings.
- Free-run drift is not measured.
- The live check (S4) is still to do: count prediction corrections with the unmodified client.

## Limits of these measurements

- **Resync only.** Every call starts from the recorded state, so drift over a session, where small differences feed forward, is not
  measured. A free-run mode, where the replayed result becomes the next call's state, is the next diagnostic. It only makes sense
  together with re-asked world queries, because a drifted position needs new world answers.
- **Coverage.** These are the five sessions of `docs/movement-coverage.md`, with its listed gaps: no non-default `cl_pmove_version`,
  `sv_enablebunnyhopping`, or freezetime jump/duck. `mp_freezetime_duck` and `mp_freezetime_jump` are cvars read inside `PM_Move`
  (`game.cpp:175-176`, used at :2124 and :2695). They are **not recorded**, and every session used their default (1).
- **One compiler.** Both references are GCC 12.2. A different compiler could round elsewhere in the x87 build. The SSE2 build should
  not change with the compiler, as long as fast-math and contraction stay off [inferred].
