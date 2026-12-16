# Math functions for the Rust movement code: findings and proposal (S2, D15)

Status: findings **verified** 2026-12-07 (built, run and measured in session 9, unless marked). The proposal at the end
was **approved by you on 2026-12-08 (D16)** and is implemented: `crates/csrs-math`, used by `csrs-pmove`
(`docs/s2-results.md`). `acosf` and `powf` stay deferred until a stage needs them; `atan2f` is in the crate since S4-R R7 (section 6).
*S4 task 9 (`docs/s4-results.md` 9-3):* the engine's `VecToAngles`, `VecToYaw` and `Matrix4x4_ConvertToEntity` call
`atan2f` (Xash's `xash3d_mathlib.h:21` includes `<tgmath.h>`). ~~The engine uses `f32::atan2`, which is glibc's `atan2f`
in the i686 build (glibc 2.36-9+deb12u14 in the reference image and the Rust image, the same package). That makes it
equal to C there, but not portable: a wasm build would need `atan2f` in `csrs-math`, as the movement code's `sinf`/`cosf`
are. It is a candidate for S5.~~ *Corrected (S4-R R7, review M4):* not only wasm: the native x86-64 build differed too
(the review measured about 16% of random inputs). The engine now calls `csrs_math::atan2f` (section 6).

Experiments: `experiments/math-parity/` (the math functions, exhaustively) and `experiments/client-parity/` (the client's
movement code in the replay harness). Reference recordings: C1-C4 made with the SSE2 library **and** the SSE2 engine
(`e2e/s05/out/sse2full-cov-*`, D15), the primary strict reference.

## 1. What the movement code actually calls

| Function | Call sites | Called in the recordings? |
|---|---|---|
| `sincosf` | `AngleVectors` (ReGameDLL `pm_math.cpp:12-49`, client `pm_math.cpp:16-53`), reached from `pm_shared.cpp:2260`, `:2970`, `:3146` (ReGameDLL) and `:2030`, `:2660`, `:2832` (client). GCC merges each `sin`/`cos` pair into one `sincosf` call; the wasm client calls `sinf` and `cosf` separately (its module imports both, not `sincosf`) | **yes: 130,050 calls** in the 21,346 replayed calls of C1-C4 (counted by the LD_PRELOAD shim) |
| `sqrtf`, `sqrt` | vector lengths | yes; IEEE 754 requires correct rounding, so every implementation agrees (Rust `f32::sqrt`, SSE `sqrtss`, wasm `f32.sqrt`) |
| `powf` | `pm_shared.cpp:1072`, inside `REGAMEDLL_ADD`, only when `mp_stamina_restore_rate > 0` (default `"0"`, `dlls/game.cpp:196`). The client has no such code | no (0 calls) |
| `atan2f`, `acosf` | `VectorAngles`, `AngleBetweenVectors` (`pm_math.cpp:199`, `:357`) | no (0 calls); nothing outside `pm_math.cpp` references these two functions |

So the movement code's results depend on exactly one transcendental function, `sincosf`. The other three matter later, for
game rules (S5), and are measured here for completeness.

## 2. Which implementation each party uses

| Party | Implementation | How it was established |
|---|---|---|
| SSE2 and x87 server references (i386) | glibc 2.36. `sinf`/`cosf`/`sincosf`/`powf`: dispatched at load time to the generic C code built with `-msse2 -mfpmath=sse` (`sysdeps/i386/i686/fpu/multiarch/s_sinf.c` and neighbours select `__sinf_sse2` when the CPU has SSE2). That generic code (`sysdeps/ieee754/flt-32/`) is Arm's algorithm. `acosf`, `atan2f`: **x87 assembly** (`sysdeps/i386/fpu/e_acosf.S`, `e_atan2f.S`), unrelated to Arm's code | glibc 2.36 source (tarball sha256 `1c959fea...`), read; results measured below |
| Arm optimized-routines, upstream | `math/scalar/ha/{sinf,cosf,sincosf,powf}.c`, `math/scalar/pa/{acosf,atan2f}.c`, commit `414526d7` (2026-12-04), MIT OR Apache-2.0 WITH LLVM-exception (LICENSE, read 2026-12-07) | source read and diffed against glibc 2.36: `sinf`, `cosf`, `sincosf`, their range reduction, polynomials and tables are the same algorithm with renamed macros. `powf` is the same except near the overflow threshold, where upstream changed the edge handling after 2.36. `acosf`/`atan2f` are different algorithms from glibc's i386 assembly |
| Browser client (deployed) | Emscripten 4.0.23's musl 1.2.5, exported by the engine module (`xash.wasm`, `-sMAIN_MODULE=1`) and imported by the client's side module. `sinf`/`cosf`/`acosf`/`atan2f`: FreeBSD-derived. `powf`: Arm's (musl adopted it). `JS_MATH` is off by default (`src/settings.js:623`), so no JavaScript `Math` functions are involved | the deployed modules' import and export tables; the Emscripten image's sources and settings |
| Rust `libm` crate 0.2.16 (also what Rust's `std` calls on `wasm32-unknown-unknown`: recalled, not checked here) | FreeBSD-derived ports, including `powf` (the old FreeBSD `e_powf.c`, not Arm's) | crate source headers |

## 3. Bit-for-bit results

Five environments (`experiments/math-parity/README.md`):
- **E1**: i686 in the server image, with glibc 2.36 32-bit, the server's own.
- **E2**: x86_64 in the same image.
- **E3**: Emscripten 4.0.23 wasm, under Node.
- **E4**: the deployed `xash.wasm`'s exported functions (sha256 `92c10274…`).
- **E5**: Rust compiled to `wasm32-unknown-unknown`, under Node.

Each environment hashes every output bit pattern, per chunk of 2^24 inputs. Equal digests in all chunks mean identical
outputs. NaN outputs are compared as "NaN", because wasm does not specify NaN payloads. Where Arm's C code could be built
(E1-E3), every input is also compared with that build. Full tables: `experiments/math-parity/result-*.md`.

**One-argument functions, exhaustive: all 2^32 inputs.** Implementations with equal digests are grouped:

| Function | Group 1: equal to the server (glibc 2.36 i386) | Group 2 | Other |
|---|---|---|---|
| `sinf`, `cosf`, `sincosf` (both outputs) | glibc i386; **Arm C** on i686, x86_64, wasm (emcc); **Rust port** on i686, x86_64, `wasm32-unknown-unknown` | **Emscripten musl, deployed `xash.wasm`**, Rust `libm` on all three targets. 1 ULP different from group 1 on 28,763,206 sine and 27,587,082 cosine inputs (0.67% and 0.64%) | glibc x86_64: 12 sine and 22 cosine inputs differ by 1 ULP, all with \|x\| from 17 to 117. On this FMA-capable CPU glibc x86_64 dispatches to a variant compiled with `-mfma -mavx2` (`sysdeps/x86_64/fpu/multiarch/Makefile:36-38`), so its result depends on the CPU |
| `acosf` | glibc i386 (x87 assembly), equal on every input to glibc's double `acos` rounded to `float` | Arm C on all three targets (1 ULP different from group 1 on 162,362,544 inputs) | Emscripten musl, deployed `xash.wasm`, Rust `libm`: one group, 1 ULP different from Arm on 1,856,733,095 inputs. glibc x86_64 is a fourth result |

**Two-argument functions, sampled: 2^28 deterministic pairs each, identical inputs everywhere.**

| Function | Groups |
|---|---|
| `atan2f` | (1) glibc i386 (x87), equal to the double result rounded once. (2) Arm C on all targets: differs from (1) on about 26% of the samples, up to 3 ULP. (3) Emscripten musl, deployed `xash.wasm` and Rust `libm`: one group, differs from Arm on 68.5 M samples, up to 3 ULP. (4) glibc x86_64 is its own result |
| `powf` | (1) glibc i386 and x86_64, Arm C on all targets, Emscripten musl and **the deployed `xash.wasm`**: identical on every sample, including the stamina formula's range. (2) Rust `libm` (an older FreeBSD algorithm): 1 ULP different on 15.9 M samples (5.9%) |

**What this settles.**
- **glibc's sine and cosine are Arm's.** The algorithm glibc 2.36 runs on the server is Arm's, verified on every input
  rather than assumed from the source.
- **The Rust port is portable.** It gives the server's results on i686, x86_64 and wasm32.
- **The deployed client runs musl's algorithm**, and the Rust `libm` crate is the same algorithm, bit for bit, on every
  input of every one-argument function. That is why the crate reproduces the wasm client in the replays (section 4).
- **`std` is not deterministic.** `f32::sin` gives different results by platform: on x86_64 Linux it is glibc's, which
  is CPU-dependent (measured); on `wasm32-unknown-unknown` it is the `libm` crate's (recalled). It cannot serve as the shared implementation.

**On the recorded inputs.** The 130,050 `sincosf` calls of the SSE2 replays have 4,976 distinct inputs (from -3.14 to
6.28 radians). Arm upstream and the Rust port equal glibc on all of them. The Rust `libm` crate, and so Emscripten's musl,
differs on 121 (55 sine, 66 cosine), always by 1 ULP.

## 4. Effect on movement state and control flow

Replays of the four primary recordings (21,346 calls), with the libm swapped by the LD_PRELOAD shim, and the client's
movement code natively and in wasm (`experiments/client-parity/README.md`):

| Movement code | libm | Exact | Numeric only | Different path |
|---|---|---:|---:|---:|
| SSE2 server library | glibc (reference) | 21,346 | 0 | 0 |
| SSE2 server library | Arm upstream C | 21,346 | 0 | 0 |
| SSE2 server library | Rust port of Arm | 21,346 | 0 | 0 |
| SSE2 server library | Rust `libm` crate | 21,233 | 113 | 0 |
| client source, native SSE2 | glibc, Arm or Rust port | 21,343 | 0 | 3* |
| client source, native SSE2 | Rust `libm` crate | 21,230 | 113 | 3* |
| **deployed client's movement objects, wasm** | Emscripten musl | 21,230 | 113 | 3* |

\* Not movement: stale bytes after the NUL of the texture-name buffer (`strcpy` in the client, `Q_strlcpy` in ReGameDLL).

- The 113 numeric calls are the same calls, with the same field differences, in all three "113" rows: the wasm report and the
  native-with-Rust-`libm` report are byte-identical, call by call.
- What differs in them: view vectors by at most 2 ULP (1.2e-7); velocity by at most 3.1e-5 units/s; touch-list velocity
  changes by at most 37 ULP (3.1e-5 units/s). The origin never differs in a resynchronised replay.
- **No control-flow divergence** from the libm choice in any replay: no branch, query, integer or count differs.
- Per call only. Over a session, small differences feed forward; free-run drift is not measured.

## 5. Proposal: one shared `csrs-math` crate with Arm's single-precision sine and cosine

**Implemented (session 10, D16).** The crate exists as proposed. Its regression tests run on x86_64, i686 and
wasm32-unknown-emscripten (`scripts/test-math.sh`):
- golden values from glibc 2.36 i386 for 55 edge inputs and a 2^20-input stride;
- the exhaustive 2^32 test, which is ignored by default;
- a scan of the sources for platform math.

The 2^32 test passes on all three targets. `experiments/math-parity` now tests the crate instead of the prototype. With
the crate, the strict replays give 21,346 of 21,346 exact (`docs/s2-results.md`). The text below is the proposal as
approved.

**What.**
- A small crate, `crates/csrs-math`: `no_std`, no dependencies, no `unsafe`.
- It provides `sinf`, `cosf` and `sincosf`, translated from Arm optimized-routines at a pinned commit: the algorithm that
  glibc 2.36 runs on the server. The prototype is `experiments/math-parity/src/port.rs`.
- **Licence.** Those files keep Arm's licence, MIT OR Apache-2.0 WITH LLVM-exception, with the upstream copyright line.
  The licence text is in `licenses/arm-optimized-routines/LICENSE`, with an entry in `NOTICE`. Porting from upstream Arm,
  not from glibc, keeps LGPL code out of the repository.
- `csrs-pmove` calls only these functions for trigonometry. `f32::sin`, `f32::cos`, `sin_cos` and `mul_add` are banned in
  `csrs-pmove` and `csrs-math` (clippy `disallowed-methods`).
- The native server and the future Rust wasm client link the same code.

**Why a separate crate.**
1. **Licence boundary.** Its code is MIT/Apache, the rest of the repository GPL-3.0-or-later. One crate with its own licence
   field keeps the attribution clear.
2. **Shared by targets.** The same source must run unchanged on i686, x86_64 and wasm32, which the exhaustive test checks.
3. **Later functions.** Game rules (S5) will need `atan2f`, `acosf` and `powf` with the same discipline.
4. **Its own test.** The exhaustive test runs for minutes and has nothing to do with movement.

**Rules the port must keep** (all from the C source and the measurements):
- Evaluate in `f64` exactly as the C code does, and round to `f32` once.
- No fused multiply-add. Rust never contracts on its own, so the only risk is writing `mul_add`, which is banned.
- Use the `TOINT_INTRINSICS == 0` variant: the scaled float-to-int quadrant, as compiled on x86 and wasm.
- Integer arithmetic in the large-argument reduction exactly as in C. In particular, the first product is a 32-bit
  multiplication.

**Verification, required before `csrs-pmove` relies on it:**
- Exhaustive over all 2^32 inputs against glibc 2.36 i386 in the server image: 0 differences for `sinf`, `cosf` and
  `sincosf`.
- The same digests on i686, x86_64 and wasm32 (`wasm32-unknown-unknown`; the emscripten target runs the same code). The
  prototype already meets both (section 3).
- The strict replays with the crate swapped in: 21,346 of 21,346 exact. The prototype meets this through the shim.

**What it means for the unmodified browser client.**
- The client keeps musl's `sinf`/`cosf`, so its prediction differs from the server's in about 0.5% of commands (113 of 21,342
  `PM_Move` calls), numerically only. That is exactly what it does against today's C server.
- The Rust server changes nothing here. Matching the old client instead (porting musl's algorithm) would break the strict
  SSE2 comparison in those same calls. That would need the tolerance exception D15 rules out.
- A future Rust wasm client using `csrs-math` would agree with the server bit for bit.

**Not proposed now.**
- `atan2f`, `acosf`, `powf`: not on the movement path. When S5 needs them, glibc i386's `acosf`/`atan2f` (x87, equal to the
  double result rounded once to `float` for `acosf` on every input) need a different approach from a port of Arm's code. A
  correctly rounded double evaluation might match them, but that is not shown: the double `acos` and `atan2` themselves
  differ between i386 and x86_64 (on at least 2 `acosf` inputs and 1 `atan2f` sample: the two counts of differences from Arm are not equal). `powf` is simpler: Arm's code already equals glibc
  and the deployed client on every sample. Exhaustive checks will be needed when S5 starts.
- x87 emulation and floating-point tolerances: not needed, and ruled out by D15.

**Decision for you.** Approve `csrs-math` as above (Arm `sinf`/`cosf`/`sincosf`, exhaustively verified against glibc on
i686, x86_64 and wasm32), or
choose otherwise. On approval, the crate is the first S2 code; `csrs-pmove` follows.

## 6. `atan2f` (S4-R R7, 2026-12-16)

**What.** `csrs_math::atan2f` (`crates/csrs-math/src/atan2f.rs`): fdlibm's double-precision `atan2` (FreeBSD msun
`e_atan2.c`, `s_atan.c`, translated after the Rust `libm` crate's port; notices in the file and in `NOTICE`), with only
IEEE basic operations, then rounded once to `float`. That is what glibc 2.36 i386 computes: its `atan2f` is x87
`fpatan` rounded once (`sysdeps/i386/fpu/e_atan2f.S`), measured above to equal the double result rounded once. The
engine's three users (`VecToAngles`, `VecToYaw` in `csrs-gamedll/src/engfuncs.rs`; `matrix_to_entity`, which is
`Matrix4x4_ConvertToEntity`, in `csrs-world/src/math.rs`) call it. Two test tools still use `f32::atan2` to aim
(`csrs-server`'s place-and-face command, `csrs-probe`): neither is on the game's path.

**Checks [ran].**
- On i686, where `f32::atan2` is glibc's `atan2f`: element by element on every pair of 38 edge values (signed zeros,
  subnormals, limits, infinities, NaN, game values) and 10,485,760 generated pairs, half raw bit patterns and half game
  coordinates (-8192 to 8192): **0 differences** (`crates/csrs-math/tests/atan2f.rs`, `--release -- --include-ignored`).
- On x86_64, i686 and wasm32 (Emscripten, under Node): the digest of `csrs_math::atan2f` over the same inputs equals
  glibc i386's digest, recorded from the i686 run, for the fast set (2^17 pairs, every `cargo test`) and the full set
  (`ALL=1 scripts/test-math.sh`, or `--include-ignored`).
- **A rotating entity in the three-target check:** the synthetic game glues a `MOVETYPE_COMPOUND` hinge to de_nuke's
  rotating door, so `SV_Physics_Compound` runs `matrix_to_entity` as the door turns (20 thinks with the hinge turned).
  `experiments/synth-run`: x86_64, i686 and wasm32 equal on all 3,001 tick hashes. Negative control: with
  `matrix_to_entity` put back on `f32::atan2`, i686 differs from x86_64 on 2,879 ticks (from tick 101) and wasm32 on
  2,343.
- On i686 the change is invisible to the C comparisons: M1, the level changes and the four zBot sessions compare
  `VecToAngles` and `VecToYaw` answers with C's and stay equal (`scripts/gamedll-m1.sh`).

**Limit.** The 10 M pairs are a sample, not all 2^64; a pair whose true value lies within about 2^-52 (relative) of a
halfway point between two floats could round differently from x87's 64-bit intermediate. None was found.

