# Reference builds (S2)

Three references define "correct" movement for the Rust port (decision D14, `BUILD-PLAN.md`):

| Reference | What it is | Used for |
|---|---|---|
| **x87 original** | The server image's own `cs_server.so` and `xash`, unchanged | Historical server behaviour. All S0.5 golden recordings |
| **SSE2** | The same source and build, with only the floating-point flags changed | Numerical parity of the Rust translation: strict bit-for-bit target for `csrs-pmove` |
| **WebAssembly client** | The browser client's own movement code (`cs16-client/pm_shared/`), built with Emscripten | Client-side prediction. Parity with the SSE2 server is **not demonstrated** (`docs/float-determinism.md`) |

Everything here is a local build from the fork's unmodified source (`~/code/csjs`, read-only). No binary, assembly
file or recording is committed: they live in the gitignored `target/refs/` and `e2e/s05/out/`.

## How they are built

`scripts/build-ref.sh <regamedll|engine> <x87|sse2>`:

- Build image `csrs-ref-build` (`build-image.Dockerfile`): the same base and packages as the build stage of the fork's
  `server/Dockerfile`, with apt pinned to `snapshot.debian.org` at 2026-11-28 (the day the server image was built). The
  live bookworm archive no longer resolves that package set (`linux-libc-dev:i386` is not installable, checked
  2026-12-07). Compiler: GCC 12.2.0-14+deb12u1, the version recorded in both binaries' `.comment` strings.
- The source is mounted read-only, copied inside the container to the path the server image used, and built with the
  image's exact commands: CMake for ReGameDLL (`server/Dockerfile:22-31`), waf for the engine (`:8-20`). Offline.
- `x87` adds nothing. `sse2` adds only `-mfpmath=sse -msse2 -ffp-contract=off -fno-fast-math` (`SSE2_FLAGS`).
  `-ffp-contract=off` and `-fno-fast-math` restate defaults that matter: no contraction into fused multiply-add,
  no value-changing optimisations.
- ReGameDLL stamps its build time with `date` (`regamedll/version/appversion.sh:121-124`); a `date` wrapper in the
  container returns the server image's build time, so builds are reproducible.

## Instrumented variants (S4 task 6a)

`PATCH=<file under refs/patches> TAG=<name> scripts/build-ref.sh <component> <variant>` applies one patch to the
container's copy of the source before the build (never to `~/code/csjs`) and writes `target/refs/<component>-<variant>-<tag>/`,
with `patch.txt` naming the patch. A patched build never takes a plain reference name, so it cannot be mistaken for
one. Patches are diffs written in this repo, with only the context lines `patch` needs.

| Patch | Build | What it adds |
|---|---|---|
| `engine-rngtrace.patch` | `PATCH=refs/patches/engine-rngtrace.patch TAG=rngtrace scripts/build-ref.sh engine sse2` | One trace line per call into the generator (`COM_RandomLong`, `COM_RandomFloat`, the seeding), with the caller's source site (or, for a call through a function pointer, the shared object and offset), arguments, result, rejection-loop steps, table refills, the state before and after and a table hash. Written to the file `CSRS_RNGTRACE` names; nothing changes without it. Format and reader: `crates/csrs-spy/src/rngtrace.rs` |

`e2e/s05/scenario.sh` runs the traced engine with `RNGTRACE=1`; `e2e/s4/rng-real-client.sh` runs it with two real
WebSocket clients (headless probes).

## What was verified (2026-12-07)

| Check | ReGameDLL | Engine |
|---|---|---|
| x87 control build equals the server image's binary | **byte-identical**, sha256 `32da0f80...` | **byte-identical**, sha256 `f6620f63...` |
| SSE2 build | sha256 `c60874df...`; rebuilt, byte-identical | sha256 `ef17efa2...`; built three times, same hash |
| Flags on every compile command | `compile_commands.json` | `waf build -v` log |
| `__FLT_EVAL_METHOD__` with the build's flags | x87 2 (excess precision), SSE2 0 | x87 2, SSE2 0 |
| `-mfpmath` / `-ffp-contract` | x87 387 / fast; SSE2 sse / off | x87 387; SSE2 sse |

**Instructions.** `refs/fp-census.py` counts floating-point instructions in the compiler's own assembly output
(`-S` with each file's exact compile command; nothing is disassembled):

| Build | Files | x87 arithmetic | x87 load/store | SSE scalar | SSE packed | FMA | libm calls |
|---|---|---:|---:|---:|---:|---:|---:|
| ReGameDLL x87 | movement (`pm_shared.cpp`, `pm_math.cpp`, `pm_debug.cpp`) | 762 | 2,408 | 0 | 42 | 0 | 21 |
| ReGameDLL SSE2 | movement | **0** | 55 | 772 | 42 | 0 | 21 |
| ReGameDLL SSE2 | whole library (156 files) | **0** | 1,698 | 12,537 | 57 | 0 | 406 |
| Engine x87 | collision and world queries (`pm_trace.c`, `pm_surface.c`, `sv_pmove.c`, `world.c`, `sv_world.c`, `sv_phys.c`, `mod_bmodel.c`, `xash3d_mathlib.c`) | 1,621 | 5,326 | 0 | 11 | 0 | 40 |
| Engine SSE2 | same files | **0** | 43 | 1,648 | 11 | 0 | 40 |
| Engine SSE2 | whole engine (220 files) | **0** | 151 | 3,612 | 93 | 0 | 96 |

What the counts show:
- The SSE2 builds have no x87 arithmetic at all. The remaining x87 loads and stores are the i386 calling convention:
  a function returns `float` or `double` in an x87 register, so the value passes through it. These moves do not
  change a value that is already `float` or `double`.
- **The x87 builds are not purely x87.** With `-msse3` (ReGameDLL) or `-march=pentium-m` (engine), GCC vectorises a
  few vector additions and multiplications into packed SSE (`addps`, `mulps`), which round every element to single
  precision. Both builds have the same number of them (42 in the movement files).
- The movement code calls the **single-precision** libm functions `sincosf`, `sqrtf`, `atan2f`, `acosf`, `powf` (and
  `sqrt` once). Both builds call the same glibc in the same process, so libm adds no difference between them.
- The x87 engine changes the x87 control word in place (`fnstcw` 2, `fldcw` 8 in the focus files), the usual GCC pattern
  for float-to-integer truncation without SSE3's `fisttp` [inferred from the pattern], and restores it right after.
- `cvtss2sd`/`mulsd` in the SSE2 movement code mark the places where the C source promotes `float` to `double`
  (double constants such as `1000.0`). The Rust port must promote at exactly these places.

**Floating-point environment at run time.** The spy records the x87 control word and MXCSR in every new recording
(STREAM_INFO `fpenv` lines), and `pm-replay` reports its own. Live server, both libraries: `x87_cw=0x037f` (extended
precision, round to nearest, exceptions masked), `mxcsr=0x1f80` (round to nearest, no flush-to-zero, no
denormals-are-zero), unchanged for the whole session. Neither the engine nor ReGameDLL source changes it (no `fldcw`,
`fesetround`, `_mm_setcsr` or similar outside compiler-generated truncation, checked with ripgrep).

## Recordings

`e2e/s05/scenario.sh` with `GAMELIB=`, `ENGINE=`, `REFERENCE=` (labels in `reference.txt` and STREAM_INFO):

| Folder (`e2e/s05/out/`) | Reference | Contents |
|---|---|---|
| `cov-*`, `session*` | x87 original (unlabelled, recorded before labels existed) | S0.5 goldens, read-only, hashes in `private/s05/x87-goldens.sha256` |
| **`sse2full-cov-basics`, `-ladders`, `-oilrig`, `-shallow-water`** | **`sse2-lib+sse2-engine`** | **the primary strict reference (D15)**: the four coverage scenarios with the SSE2 library **and** the SSE2 engine (2026-12-07). Streams valid, v1 = v2 in all 21,342 `PM_Move` calls; the SSE2 library replays them bit for bit (21,346 of 21,346 calls) |
| `sse2-cov-basics`, `-ladders`, `-oilrig`, `-shallow-water` | `sse2` | the four coverage scenarios with the SSE2 library and the image's (x87) engine; superseded as the strict reference by `sse2full-cov-*`, kept |
| `x87-fpenv-basics` | `x87-original` | C1 again with the current spy, for the labels and the `fpenv` lines |
| `reask-x87engine-*`, `reask-sse2engine-*` | `x87-original`, `x87-lib+sse2-engine` | re-ask sessions: the x87 recordings' world queries asked again through the image engine (0 of 148,512 differ) and the SSE2 engine (2,174 differ); `docs/float-determinism.md`, "Engine" |
| `attempt1-reask-*` | as above | first attempt, superseded: models that appear only in the visible-entity list were not collected, so many calls were skipped |
| **`calllog-dust2-v3`, `-v3-repeat`, `calllog-oilrig-v3`** | `x87-lib+sse2-engine` | **the engine-call oracle (S4 task 2b, 2026-12-11)**: `calllog.jsonl` with the original ReGameDLL, hibernation off; `calllog-report.md` and `map-facts.md` (task 2d) beside it. The `-v2` and earlier `calllog-*` folders are superseded development runs, kept |
| `wq-dust2-s1`, `wq-nuke-s1`, `wq-oilrig-s1`, `wq-aztec-s1`, `wq-dust2-s1-repeat` | `x87-lib+sse2-engine` | random world queries through the SSE2 engine (S4 task 2c) |
| **`mdump-dust2`, `mdump-nuke`, `mdump-oilrig`, `mdump-aztec`** | `x87-lib+sse2-engine` | **the brush-model oracle (S4 task 3a, 2026-12-11)**: `models.bin` (format `CSRSMD01`), every brush model the SSE2 engine loaded with the original ReGameDLL, 0 anomalies each; `bsp-parity.md` (task 3d) beside it. `mdump-dust2-try1` is a superseded run (scenario without players), kept |

**Pinned (S4-R R10, review M6).** The recordings the comparisons read are pinned in `refs/recordings.tsv`
(`scripts/pin-recordings.sh`): every file with its size, SHA-256, and the C engine and game library that made it (from
its `reference.txt`). The real-library tests read a recording only if its hash is pinned and load only the library
that made it (`crates/csrs-gamedll/tests/calllog/mod.rs`, `read_pinned`, `assert_recorded_with`);
`scripts/gamedll-m1.sh`, `s3-replay.sh` and `s4-replay.sh` check the folders before they start. Pins are only
added, never rewritten: a recording made again is a new recording, under a new name. The zBot sessions
(`private/s9/zbot-ref/`, `e2e/s4/zbot-ref.sh`) name their library in `reference.txt` (`game_library=`) from S4-R on.

## Tools

- `scripts/pm-replay.sh <lib|image> <pmove-v2.bin> <out-prefix>`: replays a recording through a library with the
  recorded world answers (`crates/csrs-spy/src/bin/pm-replay.rs`). Strict result plus ULP and absolute-error diagnostics.
- `REASK=<pmove-v2.bin> e2e/s05/scenario.sh ...`: asks a recording's world queries again through the running engine
  (`crates/csrs-spy/src/ffi_reask.rs`); with `ENGINE=` another engine build.
- `WQRANDOM=<n>[,<seed>] e2e/s05/scenario.sh e2e/s05/scenarios/wq-random.scn <map> <name>` (S4 task 2c): asks the
  running engine generated world queries and records the answers (`sv-random.bin`, `pmove-random.bin`;
  `crates/csrs-spy/src/ffi_wqrandom.rs`). With `ENGINE=target/refs/engine-sse2/xash`, the collision oracle for
  `csrs-world`. `cargo run -p csrs-spy --example wq_inventory` summarizes and compares the files.
- `CALLLOG=1 SERVER_ARGS="+sv_hibernate_when_empty 0" e2e/s05/scenario.sh <scn> <map> <name>` (S4 task 2b): the
  engine-call log, format in `docs/calllog-format.md`. `SERVER_ARGS` (any script) adds console arguments before
  `+map`. Hibernation must be off for fake-player-only sessions, or the server runs at about 20 Hz.
  `cargo run -p csrs-spy --example calllog_report -- <dir> [--census <census.tsv>]...` reports on a log, and `--same
  <A> <B>` compares two.
- `cargo run -p csrs-spy --example map_facts -- <dir> --bsp <map.bsp> [--resources <tsv>] [--engine-crc <n>]
  [--game-data <dir>]` (S4 task 2d): checks a map file against the call log, a capture's resource lists and the
  engine's map CRC. The resource lists come from `cargo run -p csrs-msg --example verify_capture -- <capture>
  --delta-lst <delta.lst> --resources <out.tsv>` (keep the output in `private/`).
- `BSPDUMP=1 e2e/s05/scenario.sh e2e/s05/scenarios/bspdump.scn <map> <name>` (S4 task 3a): the model dump,
  `models.bin`. The spy exports `Server_GetPhysicsInterface` to reach the engine's models, and returns 0 when the real
  game library has no such export (the original ReGameDLL has none), which the engine treats as a missing export.
- `cargo run -p csrs-spy --example bsp_parity -- <models.bin> --bsp <map.bsp> [--out <report.md>]` (S4 task 3d):
  `csrs-bsp` against a model dump, every field, floats by their bits.
- `cargo run -p csrs-bsp --example bsp_sweep -- <maps dir>...` (S4 task 3d): every map read by `csrs-bsp`, with no panic
  and with the id promise checked (`Bsp::check_ids`).
- `scripts/wasm-check.sh [crate...]`: builds the browser-bound crates (default `csrs-text`, `csrs-bsp`) for
  `wasm32-unknown-unknown`. `experiments/bsp-wasm/` also runs `csrs-bsp` in wasm under Node against the native build.
- `experiments/text-parity/`, `experiments/bsp-goldsrc-xcheck/`, `experiments/model-layout/`: `csrs-text` against the
  engine's `crtlib.c`, `csrs-bsp` against `goldsrc-rs`, and the engine's brush-model layouts.
- `python3 -I refs/fp-census.py [--focus=...] target/refs/<build>/asm ...`: the instruction census.
- `experiments/libm-parity/`: glibc's `sinf`/`cosf` against the Rust `libm` crate, exhaustively and on the recordings.
- `experiments/math-parity/`: glibc, Arm optimized-routines, the Rust `libm` crate, Emscripten's musl and the deployed engine's
  libm over all 2^32 inputs; the LD_PRELOAD shim that swaps pm-replay's libm (`PM_REPLAY_DOCKER`).
- `experiments/client-parity/`, `scripts/pm-replay-wasm.sh`: the browser client's movement code natively and in wasm behind
  pm-replay.
