# Floating point: the 32-bit C build and a Rust port (S0.5 note, plan for S2)

Status: written 2026-12-07. The compiler's floating-point mode is **verified** (commands below). The list of differences is
**inferred** from the code and from how x87 and IEEE single precision work. Nothing about the size of real differences is measured
yet: that needs a Rust movement implementation (S2). One concrete case is verified from recordings (the stuck-check time, below).
Line numbers are in ReGameDLL `pm_shared/pm_shared.cpp` unless a file is named.

## What the original computes with

| Part | Build | Float mode |
|---|---|---|
| ReGameDLL (`cs_server.so`, runs `PM_Move` on the server) | CMake with `-m32` (`~/code/csjs/server/Dockerfile:24-31`) plus its own `-O3 -msse3 -mtune=generic` and no `-mfpmath` (`regamedll/CMakeLists.txt:73-75, 108-113`) | **x87**. GCC 12.2 (Debian bookworm) with these flags reports `__FLT_EVAL_METHOD__ 2` and `-mfpmath=387` (verified: `gcc -dM -E` and `gcc -Q --help=target` in the `csrs-rust-i686` image, which has the same Debian release and GCC as the server's `debian:bookworm-slim` build stage [the same version there is inferred]). `-msse3` makes SSE instructions available but does not move float math to SSE on 32-bit x86. No `-ffast-math` |
| Engine (Xash3D, answers the world queries) | waf `-T release -4`, which maps to the `humanrights` flag set: `-O3 -fno-semantic-interposition` (`game/engine/scripts/waifulib/compiler_optimizations.py:85-91, 193-194`) | **x87** as well (same default) [inferred from the same check without `-msse3`: `-m32 -O2` also reports `__FLT_EVAL_METHOD__ 2`]. No fast-math in this build type |
| Browser client (prediction) | its own copy of the movement code (`cs16-client/pm_shared/pm_shared.cpp`, already different from ReGameDLL's: `docs/interfaces.md` section 3), compiled to WebAssembly with Emscripten | **IEEE per operation**: WebAssembly `f32`/`f64` arithmetic rounds every operation [recalled: wasm spec] |

- `real_t` is `float` in this build (`common/mathlib.h:30-36`: `double` only with `PLAY_GAMEDLL`, which the server build does not
  define); `vec_t` is `float`.
- `Q_sin`, `Q_cos`, `Q_sqrt` are the C library's double functions (`public/strtools.h:103` and neighbours), called on promoted
  floats, for example in `AngleVectors` (`pm_math.cpp:20-24`); the results go back to `float`.
- With x87, every float and double value lives in 80-bit registers (64-bit mantissa) until it is stored to memory. GCC 12 compiles
  C++ with `-fexcess-precision=fast`, so **where** values are rounded to `float` depends on the optimiser's register allocation and
  spills, not on the source.

So the original server and the original client already compute movement with different rounding today. The server's state wins
and the client corrects its prediction. Bit-for-bit equality with the x87 server is a **test oracle**, not something the game needs.

## Where Rust differs

Rust on x86-64 and on wasm32 rounds every `f32` operation to single precision, with no excess precision, no automatic contraction
into fused multiply-add, and no reassociation.

| Source | x87 C (original) | Rust | Effect |
|---|---|---|---|
| Unrounded intermediates | `a*b + c*d` and similar keep 64-bit mantissas until a store | every operation rounded to 24 bits | last-bit differences in dot products, `VectorMA`, lengths, friction and acceleration terms; most likely source of drift |
| Rounding twice | each result is rounded to 64 bits, then to 24 on store | rounded once | harmless for single `+ - * / sqrt` (64 >= 2 x 24 + 2) [recalled: the known double-rounding bound], so on its own no difference; differences come from the row above |
| `float` and `double` mixed | a double literal (`0.05`, `0.5`) makes the expression double, evaluated in extended precision | the port must choose `f32` or `f64` explicitly | choosing wrong changes threshold decisions. Verified case below |
| Math library | glibc `sin`, `cos` (double) | Rust `std` calls the platform library on Linux (glibc); on `wasm32-unknown-unknown` it uses a Rust port of musl's [recalled] | possible last-bit differences in double, usually gone after rounding to `float`, not guaranteed. `sqrt` is exactly rounded everywhere |
| Float to integer | C cast: undefined on overflow or NaN (x87 gives `0x80000000`) [recalled] | `as` saturates, NaN gives 0 | only on error paths (NaN, huge values) |
| NaN | payload and sign as produced by x87 | as produced by SSE or wasm | compare NaN as NaN, not by bits |
| Fused multiply-add | none (no FMA on 32-bit x87; GCC's `-ffp-contract=fast` cannot apply) | none unless `mul_add` is written | no difference, if the port never uses `mul_add` |
| Subnormal numbers | handled in full, flushed or kept on store by the same rule | IEEE, no flush-to-zero by default | expected equal |

### A verified case: the stuck-check time

`PM_CheckStuck` reads `Sys_FloatTime()` (a `double`) into `fTime`, declared `real_t`, which is `float` here (:1718, :1767). It then
compares the stored check time with `fTime - PM_CHECKSTUCK_MINTIME`. Whether `fTime` is rounded to `float` first, or stays a double
in an x87 register, decides some throttle outcomes. The offline check in `experiments/s05-hidden-counters/` predicts every stuck check
in the recordings both ways. Rounding to `float` matches all 1,283 checks in C1 and C4. Keeping the double mispredicts 29 of them. So
this build rounds there, and the port must round at the same place.

## What S2 does about it

**Strict comparison stays the pass criterion.** Every query argument and the state after each call must equal the recording, bit
for bit, as `docs/pmove-format.md` ("How a replay should use it") describes. Nothing below relaxes that.

**Two reference builds** separate logic errors from precision effects:
1. **Production build (x87)**: the server image as it is. All S0.5 recordings come from it.
2. **SSE reference build** (proposal, ask before building): the same unmodified ReGameDLL source with `-mfpmath=sse -msse2` added.
   Single-precision operations are then rounded one by one, as in Rust. Recording with it needs no change to the spy, only a second
   build of `cs_server.so`.

| Comparison | Mode | Meaning of a mismatch |
|---|---|---|
| Rust movement against SSE-build recordings | strict | a logic or ordering error in the port (or a math-library difference, reported as such) |
| Rust movement against x87 recordings | strict, then diagnostic | expected to fail somewhere; the diagnostic mode says whether it is only precision |
| SSE build against x87 build (same scenarios) | diagnostic | how much the original itself depends on x87 precision: the baseline for any tolerance |

**Diagnostic mode** (extra, for S2): it runs when a strict comparison fails, or on request, and never turns a failure into a pass.
- **Per call**, compare field by field (origin, velocity, angles, punch angle, timers, flags, `onground`, water level, `movetype`,
  touch list) and each query's arguments. For floats, report the ULP distance (distance between the ordered bit patterns), plus the
  absolute and relative error. Integers and flags must match exactly.
- **Classify** each call:
  - *exact*;
  - *numeric*: only float differences, and the same functions called in the same order with the same discrete results;
  - *logic*: a different branch, query, count, flag or ground entity.
  For a *logic* call that follows *numeric* ones, show the comparison that flipped, with both values and the threshold (for example
  `normal.z` against 0.7 in `PM_CategorizePosition`, speed against 1.2 x `maxspeed` in `PM_PreventMegaBunnyJumping`, the 0.05 s stuck
  throttle). That separates "drift crossed a threshold" from "wrong code".
- **Resync**: after a *numeric* call, the next call starts from the recorded state before, not the port's own output, so one rounding
  difference does not cascade. A **free-run** option instead feeds the port's output forward, to measure how drift grows over a
  session.
- **Query matching under drift**: if a query's arguments differ only within a set ULP bound, answer it from the recording and flag
  it. Strict mode stops there instead.
- **Report**: counts of exact, numeric and logic calls; worst ULP per field; a histogram; the first logic divergence with its call,
  segment label (`MARK`) and preceding queries.

**Not planned:** emulating 80-bit x87 arithmetic in Rust. It is possible with a software float type, but slow and pointless for the
WebAssembly goal, where the client already computes with IEEE single precision.

## Open questions for S2

- How large is the drift between the x87 and SSE builds on the S0.5 scenarios? That is measurable without any Rust code, once the
  SSE build exists.
- Does the server's precision matter for prediction at all? The client copy is a different build (wasm) of a different source. A
  live check with the unmodified browser client, counting prediction corrections, answers it (S4).
