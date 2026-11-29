# goldsrc-rs-eval (task A0.2)

**Question.** Should `csrs-assets deps` use the `goldsrc-rs` crate (MIT) for BSP and WAD parsing, instead of the crate's own
small readers (`crates/csrs-assets/src/bsp.rs`, `wad.rs`)? Does it give the same texture and entity data on real maps?

**Method.** `src/main.rs` reads each file with both `goldsrc-rs` 2.0.0 (crates.io, the latest version on 2026-11-28; package
VCS commit `734d447`) and the `csrs-assets` readers, then compares:
- **BSP:** the set of (texture name, external) pairs, and the raw entity lump bytes.
- **WAD:** the set of lump names.

It prints only file names, counts and error labels. `run.sh` builds it in `rust:1-bookworm` and runs it on every `*.bsp` and
`*.wad` under `valve/` and `cstrike/`. It runs in a `--network none` container with the game data mounted read-only.

**Command.**
```sh
NET=1 ../../scripts/cargo.sh fetch --manifest-path experiments/goldsrc-rs-eval/Cargo.toml   # once, from the repo root
GAME_DATA=~/path/to/game-data ./run.sh       # writes out/compare.tsv (gitignored)
```

**Result (2026-11-28) [verified].**
- **All 150 BSPs: SAME.** Every map has the same texture names, the same external flags and a byte-identical entity lump.
  That includes `de_dust2` (29 external) and `cs_office` (113 external).
- **All 31 WADs: SAME** lump names. No file failed in either reader.

**Differences found by reading its source** (`src/bsp.rs`, `src/texture.rs`, `src/wad.rs` of the 2.0.0 package) [verified in code, not run]:
1. A miptex offset of `-1` (a texture slot with no data, which compilers can write) is read as an unsigned offset past the end.
   That fails the **whole map** with `OutOfRange`. `csrs-assets` skips the slot. No map in this game data has one.
2. Only `WAD3` is accepted. `csrs-assets` also reads `WAD2` directories.
3. It parses all 15 lumps and validates embedded texture pixels. That is stricter than `deps` needs, so a map with a damaged
   lump that `deps` doesn't use would fail.
4. "External" means *any* of the four mip offsets is 0. `csrs-assets` checks `offsets[0]`. The two agree on all real maps.
5. Cost: edition 2024 (Rust 1.85 or newer, while the workspace declares 1.80), plus `zerocopy`, `zerocopy-derive`, `thiserror`
   and `static_assertions`, and `syn`/`quote`/`proc-macro2` at build time. All are MIT or Apache-2.0 (`zerocopy` also offers BSD-2-Clause), read from their `Cargo.toml` [verified].

**Decision (recommended).** Keep the crate's own readers for `deps`. They are under 200 lines (without tests) with no dependencies and produce
identical results. They also tolerate the `-1` slot and `WAD2`. `goldsrc-rs` is a sound choice for later engine stages that need
the geometry lumps (planes, clip nodes, models): it read every map here correctly, with zero-copy typed views. Revisit it there.
