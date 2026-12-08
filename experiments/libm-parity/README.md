# libm-parity: do glibc and the Rust `libm` crate give the same `sinf`/`cosf`?

**Question.** The movement code (ReGameDLL `pm_shared/pm_math.cpp`, `AngleVectors`) calls `sincosf`. On the server, that is
glibc's (the server image's `libm.so.6`, glibc 2.36). Rust uses glibc on `x86_64-unknown-linux-gnu`, but the `libm` crate (a
musl port) on `wasm32-unknown-unknown` [recalled]. Can one Rust movement implementation match the SSE2 server reference bit for
bit and also run identically in wasm? (D14, `docs/float-determinism.md`, "Math library".)

**Commands.** These are built in `csrs-rust-i686` (offline, after a one-time `cargo generate-lockfile` that fetched `libm` 0.2.16
from crates.io). They run in the unmodified server image (`csjs-public-server`), so its glibc is the one tested, with no network.

```sh
# from the repo root
docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home -v "$PWD:/src" \
  -w /src/experiments/libm-parity csrs-rust-i686 sh -c \
  'cargo build --release --target i686-unknown-linux-gnu --bin libm-parity && cargo build --release'
B=$PWD/experiments/libm-parity/target
# 1. every f32 with |x| <= 2*pi, 32-bit glibc, then 64-bit glibc (6 and 4 threads)
docker run --rm --network none --mount type=bind,src=$B/i686-unknown-linux-gnu/release/libm-parity,dst=/t,readonly \
  --entrypoint /t csjs-public-server 6.2831855 6
docker run --rm --network none --mount type=bind,src=$B/release/libm-parity,dst=/t,readonly \
  --entrypoint /t csjs-public-server 6.2831855 4
# 2. the recorded calls: mount each pmove-v2.bin under /d/<name>/ and pass the paths
docker run --rm --network none --mount type=bind,src=$B/release/angle-vectors,dst=/t,readonly \
  --mount type=bind,src=$PWD/e2e/s05/out/cov-basics/pmove-v2.bin,dst=/d/cov-basics/pmove-v2.bin,readonly \
  --entrypoint /t csjs-public-server /d/cov-basics/pmove-v2.bin
```

**Result 1: exhaustive, |x| <= 2π** (`result-i686.txt`, `result-x86_64.txt`; 2,173,837,240 inputs, about 20 s each):

| Comparison | 32-bit glibc | 64-bit glibc |
|---|---:|---:|
| glibc `sincosf` against glibc `sinf`/`cosf` | 0 differ | 0 differ |
| glibc `sinf` against `libm::sinf` | 2,021,476 differ, at most 1 ULP | identical counts |
| glibc `cosf` against `libm::cosf` | 848,060 differ, at most 1 ULP | identical counts |
| differ from the double result rounded to float: glibc `sinf` / `libm` `sinf` | 2,041,926 / 21,654 | identical counts |
| the same for `cosf` | 892,972 / 45,760 | identical counts |

- The rounded double (glibc's `sin`/`cos` on the promoted input, rounded to `float`) is a tiebreaker, not a proof of correct
  rounding.
- By that measure, the `libm` crate is closer to correctly rounded than glibc.
- The two glibc builds agree in every count, which is consistent with the same implementation on both architectures. This was
  not compared value by value.

**Result 2: the recordings** (`result-recordings.md`):
- In how many `PM_Move` calls does at least one view angle reach `sin`/`cos` with an input on which glibc and `libm` differ?
- A is the final view angles (`pm_shared.cpp:3146`). B adds the command's view angles plus the punch angle, which approximates
  `PM_CalcRoll`'s call at `:2970`.

| Recordings | Calls | A | A or B |
|---|---:|---:|---:|
| SSE2 C1-C4 | 21,238 | 99 | 138 |
| x87 C1-C4 and session 5 | 33,670 | 120 | 168 |
| **All** | **54,908** | **219 (0.40%)** | **306 (0.56%)** |

**A check that failed, and why.** The first version compared recomputed view vectors with the recorded ones, and matched only
about 15% of calls. The vectors in the recording are not `AngleVectors`' output: the walk, air, water and ladder code zeroes their
z component and normalises them in place, and the step code uses `pmove->up` as scratch (`pm_shared.cpp:1096-1101`, `:1231`,
`:1503-1508`, `:1902`, `:2565`). A separate C check confirmed glibc's value for 10°: `sincosf` gives `cos = 0x3f7c1c5c`, while the
recording holds `0x3f7c1c5e` after normalisation. The tool therefore counts inputs, not outputs.

**Conclusion.**
- **Choosing `libm` fails strict comparison.** A Rust port that calls the `libm` crate (or `std` on wasm) fails strict comparison
  against the SSE2 reference in about 0.5% of commands, for this reason alone.
- **One implementation everywhere.** A shared implementation that reproduces glibc's algorithm would remove this. glibc's
  `sinf`/`cosf` come from Arm's optimized-routines [recalled; check the source and its license before porting].
- **Not measured:** `atan2f`, `acosf`, `powf`. No Emscripten build was run, so the client's `sinf` is not measured either.
