# bsp-wasm (S4 task 3d, D21)

**Question.** Does `csrs-bsp` give the same result when built for `wasm32-unknown-unknown` and run in a JavaScript engine,
as it does natively? D21 makes WebAssembly a design target. `scripts/wasm-check.sh` only shows that the crate compiles
for wasm32; this experiment runs the compiled code.

**Method.** `src/lib.rs` loads a map with `csrs_bsp::load` (world, ReGameDLL's hulls) and hashes the `Debug` text of the
whole result with FNV-1a 64:
- the text holds every field, with floats in their shortest round-trip form, so equal text means equal bits (except NaN
  payloads);
- a refusal is hashed as its error.

The same source is built two ways:
- **natively** (`src/bin/native.rs`, x86_64, in `rust:1-bookworm`);
- **as a `cdylib` for `wasm32-unknown-unknown`** (in `csrs-rust-wasm`). `digest.mjs` instantiates it in Node 22
  (`csrs-emsdk-rust` image) with no imports, copies each map into its memory and calls `digest_at`.

`run.sh` does both, offline, with the game data read-only, and compares the digests.

**Command.**
```sh
GAME_DATA=~/path/to/game-data experiments/bsp-wasm/run.sh    # writes out/native.tsv and out/wasm.tsv (gitignored)
```

**Result (2026-12-11) [verified, ran].** **All 150 maps: equal digests** (150 distinct values, 1,255 MB of `Debug` text
hashed). The module is 153,140 bytes and needs no imports. So the load, including its single- and double-precision
arithmetic, is the same in wasm as natively on every map in the game data.
