# world-wasm (S4 task 4, D21)

**Question.** Does `csrs-world` answer world queries the same way when built for `wasm32-unknown-unknown` and run in a
JavaScript engine, as it does natively? `scripts/wasm-check.sh csrs-world` shows only that it compiles; this runs it.

**Method.** As `experiments/bsp-wasm`, one source built natively (`src/bin/native.rs`, x86_64, `rust:1-bookworm`) and as a
`cdylib` for wasm32 (`csrs-rust-wasm`), run in Node 22 (`csrs-emsdk-rust`) with no imports. For each map, `src/lib.rs`:
- loads it as the world (ReGameDLL's hulls) and places **every inline model as a brush entity**, half of them turned by
  random angles, so the `sinf`/`cosf`, matrix and transformed-plane paths run; and 8 player-sized **studio entities** with a
  synthetic three-hitbox model, whose bones a made-up `Bones` source turns by the request's angles, blending and
  controllers (half of them clients with `sv_clienttrace` 1, half with `STUDIO_TRACE_HITBOX`, half without a shield);
- asks **20,000 queries** from a fixed SplitMix64 list (seed 1), one of every eight a zero-length move: `pfnTraceLine`
  (both `no_monsters`), `pfnTraceHull` (hulls 0-3), `pfnPointContents`, `pfnTraceModel`, `pfnTraceTexture`, and for movement
  `PM_PlayerTrace`, `PM_TestPlayerPosition`, `PM_TraceModel` with `usehull` 0-3 (2 takes the hitboxes);
- hashes the `Debug` text of every answer, errors included, with FNV-1a 64 (floats in shortest round-trip form, so equal
  text means equal bits except NaN payloads).

**Command.**
```sh
GAME_DATA=~/path/to/game-data experiments/world-wasm/run.sh    # out/native.tsv and out/wasm.tsv (gitignored)
```

**Result (2026-12-11) [verified, ran].** **All 150 maps: equal digests**, 150 distinct values, 3,000,000 answers, 588 MB of
`Debug` text hashed; the module is 189,239 bytes and needs no imports. **21,453 answers carry a hitgroup** (a studio hitbox
hit; the native binary counts them in its fifth column). Of the answers, 35,822 (1.2 %) are errors, all of one kind
(tallied by a scratch copy that records each error's text), made by this experiment on purpose: `PM_TraceModel` asked about
one of its studio physents, which have no brush model (`PM_HullForBsp` would dereference a null model in the engine;
`csrs-world` refuses). So answers, refusals included, are the same in wasm as natively on every map in the game data,
studio hitboxes included.

The first run (task 4 part 1, before the studio entities) also gave equal digests on all 150 maps, with 35,814 errors of
the same kind.
