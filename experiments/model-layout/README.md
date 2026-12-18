# model-layout (S4 task 3a)

**Question.** Where are the fields of the engine's brush-model structures (`model_t`, `mnode_t`, `mleaf_t`,
`msurface_t`, `mextrasurf_t`, `mfacebevel_t`, `hull_t`, `texture_t`, `areanode_t`, `server_physics_api_t`, ...) in memory,
in the exact i386 build that the SSE2 reference engine uses? The spy's model dump (`crates/csrs-spy/src/ffi_mdump.rs`)
reads them through raw pointers, so its offsets must come from the engine's own headers, not from memory.

**Method.** `probe.c` includes the engine's `common.h`, `mod_local.h` and `server.h` and prints `sizeof` and `offsetof`
for every field the dump reads, plus three constants (`mod_brush`, `AREA_NODES`, `MAX_MODELS`). `run.sh` compiles it
with the defines, include paths and target flags of `engine/common/mod_bmodel.c` in the SSE2 reference build, in the image
that built that engine (`csrs-ref-build`), with the engine source mounted read-only and no network.

**Command.**
```sh
experiments/model-layout/run.sh > experiments/model-layout/layout.txt    # ENGINE=~/code/csjs/game/engine by default
```

**Result (2026-12-11) [verified, ran].** `layout.txt` (127 lines): for example `model_t` is 392 bytes, `mnode_t` 52,
`mleaf_t` 60, `msurface_t` 92, `mextrasurf_t` 324, `mfacebevel_t` 28, `server_physics_api_t` 128. Node children are
pointers in this build (BSP version 30). These are the offsets in `ffi_mdump.rs`'s `mod lay`. The dumps of four maps
made with them have 0 anomalies, and `csrs-bsp` matches them field for field (`docs/s4-results.md`, task 3).
