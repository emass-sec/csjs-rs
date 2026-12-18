# client-parity: does the browser client's movement code compute what the SSE2 server computes?

**Question.** Client-side prediction runs the browser client's own movement code (`cs16-client/pm_shared/`, a different
source from ReGameDLL's), compiled by Emscripten to WebAssembly, with Emscripten's libm. Given identical inputs, start
states and world answers, does it produce the same results as the SSE2 server reference, bit for bit? If not, which part
causes the difference: the **source**, the **compiler and target**, or the **math library**?
(`docs/float-determinism.md`, "Client"; D14 and D15 in `BUILD-PLAN.md`.)

**Method.** The client's three movement files are compiled unchanged, with the client's own flags (from its build's
`compile_commands.json`: `-O3 -DNDEBUG -fPIC -fms-extensions` and its defines and include paths), and run behind the
same replay harness as the server library (`crates/csrs-spy/src/bin/pm-replay.rs`): every recorded call starts from the
recorded state, every world query is answered from the recording, and the comparison is strict, with ULP diagnostics.
`adapter.cpp` presents the client code to the harness as a game library (`GetEntityAPI` with the three movement slots).

| Build | Compiler and target | libm | Tool |
|---|---|---|---|
| native client | GCC 12.2, i686, `-msse2 -mfpmath=sse -ffp-contract=off` (the SSE2 reference's compiler and flags) | glibc 2.36 | `build-native.sh`, `scripts/pm-replay.sh` |
| native client, libm swapped | as above | Arm upstream, the Rust port, or the Rust `libm` crate, through the LD_PRELOAD shim in `experiments/math-parity` | `PM_REPLAY_DOCKER=...` |
| **wasm client** | em++ 4.0.23 (the client's Emscripten, pinned by digest), wasm32, the client's flags | Emscripten's musl 1.2.5 (statically linked: the same code the deployed engine module exports to the client, `experiments/math-parity`) | `build-wasm.sh`, `scripts/pm-replay-wasm.sh` (pm-replay built for `wasm32-unknown-emscripten`, under Node) |

Recordings: the primary strict reference, C1-C4 recorded with the SSE2 library **and** the SSE2 engine
(`e2e/s05/out/sse2full-cov-*`, reference label `sse2-lib+sse2-engine`, D15).

**Layout check first** (`layout/run.sh`). The recordings hold i386 structures. The movement structures were measured four
ways: i386 (gcc -m32) and wasm32 (emcc), each against the engine headers and the client's headers.
- i386 and wasm32 give the same value for all 179 offsets and sizes (engine headers) and all 146 (client headers).
- The client's headers differ from the engine's only at the ends of two structures: `playermove_t` lacks the Xash
  addition `PM_TraceSurface` (325,068 bytes instead of 325,072) and `movevars_t` lacks Xash's trailing fields (132 bytes
  instead of 160). Every field the client reads is at the same offset. So the recorded bytes can be loaded unchanged.

## Results (2026-12-07)

| Replay of `sse2full-cov-*` | C1 basics | C2 ladders | C3 oilrig | C4 shallow water | Total |
|---|---|---|---|---|---|
| SSE2 server library (self-replay) | 12,137 exact | 2,120 exact | 3,168 exact | 3,921 exact | **21,346 / 21,346 exact** |
| native client, glibc | 12,136 exact, 1 logic* | 2,118 exact, 2 logic* | 3,168 exact | 3,921 exact | 21,343 exact, 3 logic* |
| native client, Arm upstream or Rust port | same as glibc, call for call | | | | 21,343 exact, 3 logic* |
| native client, Rust `libm` crate | 12,119 exact, 17 numeric, 1 logic* | 2,118 exact, 2 logic* | 3,156 exact, 12 numeric | 3,837 exact, 84 numeric | 113 numeric, 3 logic* |
| **wasm client (Emscripten 4.0.23, musl)** | 12,119 exact, 17 numeric, 1 logic* | 2,118 exact, 2 logic* | 3,156 exact, 12 numeric | 3,837 exact, 84 numeric | **113 numeric, 3 logic*** |
| SSE2 server library, Rust `libm` crate | 12,120 exact, 17 numeric | 2,120 exact | 3,156 exact, 12 numeric | 3,837 exact, 84 numeric | 113 numeric |
| SSE2 server library, Arm upstream or Rust port | all exact | all exact | all exact | all exact | 21,346 exact |

\* The three "logic" calls are not movement differences. They are the bytes **after the terminating NUL** of the 256-byte
texture-name buffer: ReGameDLL copies the name with `Q_strlcpy` (`pm_shared.cpp:367`), the client with `strcpy`
(`cs16-client/pm_shared/pm_shared.cpp:401`), which leaves stale bytes behind the string. The string, the texture type
derived from it and everything else in those calls are identical.

What the results show:
- **Source.** On these recordings the client's movement source computes exactly what ReGameDLL's computes, apart from the
  texture-name bytes, although the two files differ in thousands of lines. The coverage limits of
  `docs/movement-coverage.md` apply: the 6 client and 32 ReGameDLL variant blocks are only exercised as far as C1-C4 reach.
- **Compiler and target.** The wasm build and the native GCC SSE2 build with the musl-equivalent libm give
  **byte-identical per-call reports** (all four TSV files identical). Compiling with clang to WebAssembly instead of GCC to
  SSE2 changes nothing measurable on these recordings.
- **Math library.** All 113 numeric calls come from `sincosf`. The client's libm (musl, FreeBSD-derived `sinf`/`cosf`)
  differs from glibc's by 1 ULP on some inputs. The view vectors then differ by at most 2 ULP (1.2e-7); velocity by at most
  3.1e-5 units/s; touch-list velocity changes by at most 37 ULP (3.1e-5 units/s); the origin never differs. No call takes
  a different path.
- **Swapping the libm settles it.** The server library with the Rust `libm` crate reproduces the wasm client's numeric calls
  exactly, and the client with Arm's implementation (or the Rust port of it) has none.

**Answer.** The unmodified browser client and the SSE2 server agree bit for bit except where their `sinf`/`cosf` differ.
A shared implementation that equals glibc's on every input (Arm's algorithm, `experiments/math-parity`) removes the
difference, natively and in wasm.

## Limits

- **Resynchronised per call**, like every pm-replay result: drift over a session is not measured.
- **Recordings made by the server.** Each call runs with the recorded `server` flag (1), so client code behind
  `server == 0` (prediction-only paths) is not exercised. The client normally runs `PM_Move` with `server == 0`.
- **Statically linked, not the deployed module itself.** The movement objects are the deployed client's (byte-identical,
  below), but they run inside the harness, linked against a static copy of Emscripten's musl rather than the deployed
  engine's exported one. The two libm copies were compared exhaustively (`experiments/math-parity`).

## Rebuild of the deployed client

`rebuild-client.sh` repeats the fork's `game/client/Dockerfile` stage `wasm-cs16` (same image by digest, same commands,
same path `/src`, offline) and compares the result with the deployed `game/client/dist/runtime/client_emscripten_wasm32.wasm`.
- **First run: not identical, 4 bytes.** Every section was identical, including the whole code section (483,999 bytes),
  except the data section, which holds `__DATE__`: "Dec  8 2026" against "Nov 28 2026" (the section table and the
  differing bytes were read as data; no code was decoded).
- **With `SOURCE_DATE_EPOCH` set to 2026-11-28** (honoured by clang): **byte-identical**, sha256 `800222dc...`.
- **The movement objects** (`pm_debug`, `pm_math`, `pm_shared`) of that build are byte-identical to the ones
  `build-wasm.sh` links into the wasm replay. So the replay runs the deployed client's own movement code; only the
  harness and the libm copy around it differ. The deployed libm was checked separately (`experiments/math-parity`).

## Files

- `layout/`: the four-way layout check (`run.sh`, `layout-client.c`, `names-client.txt`).
- `adapter.cpp`: the game-library face of the client's movement code.
- `build-native.sh`, `build-wasm.sh`, `emsdk-rust.Dockerfile` (local image: emsdk 4.0.23 by digest plus Rust 1.100.0 with
  `wasm32-unknown-emscripten`), `rebuild-client.sh`.
- Reports are written under `target/s2/replay/` (gitignored: they quote texture names from the recordings).
