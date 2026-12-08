# math-parity: which single-precision math functions agree bit for bit?

**Question.** `csrs-pmove` needs one `sinf`/`cosf` implementation that gives the SSE2 server's results on the native
server and in wasm (D14, D15). Which candidates agree bit for bit, on which inputs, and what does a difference do to
movement state and control flow? Candidates: the server's glibc 2.36, Arm optimized-routines upstream, the Rust `libm`
crate, the browser client's Emscripten libm (statically linked, and the deployed engine module's own exports), and a
Rust port of Arm's code (first a prototype in `src/port.rs`, now the `csrs-math` crate, which `src/lib.rs` re-exports as `port`). `acosf`, `atan2f` and `powf` are measured too, although movement never
calls them (`docs/math-functions.md`, section 1). This supersedes `experiments/libm-parity/`, which compared only glibc
and the `libm` crate on [-2π, 2π].

**Do not assume, measure.** glibc's i386 code was read (`sysdeps/i386/i686/fpu/multiarch/`, `sysdeps/ieee754/flt-32/`)
and diffed against Arm's upstream sources before anything was run: same algorithm for `sinf`/`cosf`/`sincosf` (renamed
macros only), `powf` changed upstream near the overflow threshold, and glibc's i386 `acosf`/`atan2f` are x87 assembly.
The runs below then compare outputs, never sources.

## Method

- **Digest per chunk.** Every driver evaluates every function on the same inputs and hashes the output bit patterns per
  chunk of 2^24 inputs, with two 32-bit word hashes (`src/digest.rs`). It is implemented identically in Rust, in C
  (`wasm/exhaust.c`) and in JavaScript (`wasm/deployed.mjs`). NaN outputs are canonicalised, because wasm does not specify
  NaN payloads. Equal digests over all 256 chunks mean identical outputs.
- **The anchor.** Where an environment can build Arm's C code, each implementation is also compared input by input with that
  build: count, ULP histogram, "NaN against number", and up to 4,096 differing inputs per chunk in `diff/`.
- **Exhaustive** for the one-argument functions: all 2^32 inputs. **Sampled** for `atan2f` and `powf`: 2^28 deterministic
  pairs each, in three classes (any bit patterns; [-1024, 1024) or `powf` x in [0, 2), y in [-4, 4); [-1, 1) or the
  stamina formula's range). The same generator runs in all three languages.
- **Environments:**
  - **E1** i686 in the server image: glibc 2.36 32-bit, the server's own.
  - **E2** x86_64 in the server image.
  - **E3** wasm: Emscripten 4.0.23 by digest, under Node.
  - **E4** the deployed `xash.wasm`'s exported functions, called with every import stubbed.
  - **E5** the Rust code on `wasm32-unknown-unknown`, under Node.
- **Recorded inputs and movement.** `shim/` is an LD_PRELOAD library for pm-replay. It logs every libm call the game
  library makes, or swaps in another implementation (`CSRS_MATH=glibc|aor|port|rlibm`). `analyze log` evaluates every
  implementation on the logged inputs.

**Commands** (from the repository root; outputs under `target/s2/math/`, gitignored):

```sh
./experiments/math-parity/fetch-aor.sh          # Arm optimized-routines at the pinned commit -> target/ext/aor
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e CARGO_NET_OFFLINE=true -v "$PWD:/src" -w /src/experiments/math-parity csrs-rust-i686 sh -c \
  'cargo build --release && cargo build --release --target i686-unknown-linux-gnu && cd shim && cargo build --release --target i686-unknown-linux-gnu'
experiments/math-parity/wasm/build.sh           # emcc 4.0.23
experiments/math-parity/wasm-port/build.sh      # Rust to wasm32-unknown-unknown (local image csrs-rust-wasm)
experiments/math-parity/run-all.sh              # native (E1, E2), wasm (E3), deployed (E4), port (E5), sample
experiments/math-parity/target/release/analyze digests target/s2/math/*/chunks.tsv
# pm-replay with the shim, for example the SSE2 library with the Rust libm crate:
SHIM=$PWD/experiments/math-parity/shim/target/i686-unknown-linux-gnu/release/libmath_parity_shim.so
PM_REPLAY_DOCKER="--mount type=bind,src=$SHIM,dst=/shim.so,readonly -e LD_PRELOAD=/shim.so -e CSRS_MATH=rlibm" \
  scripts/pm-replay.sh target/refs/regamedll-sse2/cs_server.so e2e/s05/out/sse2full-cov-basics/pmove-v2.bin target/s2/replay/x
```

## Results (2026-12-07)

Run times on 4 cores: E1 908 s, E2 508 s, E3-E5 and the samples together 15.5 min. Tables:
- `result-digests.md`: the one-argument functions, all 2^32 inputs;
- `result-sample2.md`: `atan2f`, `powf`, 2^28 pairs each;
- `result-recordings.md`: the logged inputs.

**`sinf`, `cosf`, `sincosf` (both outputs), all 2^32 inputs: two groups.**
- **Group 1**: glibc 2.36 i386 (the server); Arm C on i686, x86_64 and wasm; the Rust port on i686, x86_64 and
  `wasm32-unknown-unknown`. Identical digests in all 256 chunks.
- **Group 2**: Emscripten's musl, the deployed `xash.wasm`, and the Rust `libm` crate on all three targets. 1 ULP from
  group 1 on 28,763,206 sine and 27,587,082 cosine inputs.
- **Outside both groups:**
  - glibc x86_64 differs from group 1 on 12 sine and 22 cosine inputs (|x| in [17, 117]). On this CPU, which has FMA,
    it runs its `-mfma -mavx2` variant.
  - glibc's double function rounded to float differs from both groups.

**`acosf`.** Each result below is distinct from the others:
- glibc i386 (x87), which equals the double `acos` rounded once;
- Arm C, the same on all three targets: 162,362,544 inputs differ from glibc i386 by 1 ULP;
- musl, the deployed module and Rust `libm`, which form one group;
- glibc x86_64.

**`atan2f`** (samples). The same structure as `acosf`; up to 3 ULP between groups.

**`powf`** (samples): one group of glibc (both), Arm C (all targets), musl and the deployed module. Rust `libm` is separate,
1 ULP different on 5.9% of the samples.

**The recorded inputs.**
- The SSE2 library makes 130,050 calls over C1-C4, all to `sincosf`, with 4,976 distinct inputs.
- Arm C and the port equal glibc on all of them.
- Rust `libm` (= musl) differs on 121 inputs, by 1 ULP.

**Movement.** The shim swaps the libm in the strict replays:
- SSE2 library with Arm C or the port: 21,346 of 21,346 exact.
- SSE2 library with Rust `libm`: 113 numeric calls, no path differences. These are the same calls as the wasm client's
  (`experiments/client-parity/README.md`).

**Answer.**
- Only Arm's algorithm (glibc's own, on i386) gives the server's `sinf`/`cosf`/`sincosf` on every input and every target.
  The Rust port of it does so on i686, x86_64 and wasm32.
- The browser client runs musl's algorithm, which the Rust `libm` crate reproduces exactly.
- Proposal and limits: `docs/math-functions.md`.

## Files

- `csrs-math` (`crates/csrs-math`, re-exported as `port` in `src/lib.rs`): the Rust port of Arm's `sinf`/`cosf`/`sincosf`
  (MIT OR Apache-2.0 WITH LLVM-exception, see its header and `NOTICE`), approved as the implementation (D16). The prototype
  `src/port.rs` it grew from is removed. `src/bin/golden.rs` checks the crate's golden values (`edges`, `stride`, `combine`)
  against glibc in the server image.
- `src/digest.rs`, `src/native.rs`, `src/bin/{exhaust,sample2,analyze}.rs`, `build.rs` (builds Arm's C with gcc, renames
  its symbols with objcopy; no `cc` crate, offline).
- `shim/`: the LD_PRELOAD library. `wasm/`: the Emscripten driver and the deployed-module host. `wasm-port/`: the Rust code
  on wasm, and the Dockerfile of the local `csrs-rust-wasm` image.
- `fetch-aor.sh`, `run-all.sh`; `result-*.md` (the analysis output of 2026-12-07).
