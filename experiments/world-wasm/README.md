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
- then (S4 task 5c) visibility: the PAS built, a fat PVS or PAS at the centre of every leaf in a cluster and at 2,000
  random points, and 2,000 random boxes linked for their PVS leafs (a quarter of them big enough to pass 48 leafs and go
  through the headnode), each tested with `check_visibility` against a sample of the sets;
- hashes the `Debug` text of every answer, errors included, with FNV-1a 64 (floats in shortest round-trip form, so equal
  text means equal bits except NaN payloads).

The native binary is also built for **i686** (the server's target, `csrs-rust-i686`) since task 5c, and its output must
equal the x86_64 one.

**Command.**
```sh
GAME_DATA=~/path/to/game-data experiments/world-wasm/run.sh    # out/native.tsv and out/wasm.tsv (gitignored)
```

**Result with visibility, three targets (2026-12-11, task 5c) [verified, ran].** All 150 maps: x86_64, i686 and wasm32
give equal digests, collision and visibility answers included.

**Result (2026-12-11, task 4) [verified, ran].** **All 150 maps: equal digests**, 150 distinct values, 3,000,000 answers, 588 MB of
`Debug` text hashed; the module is 189,239 bytes and needs no imports. **21,453 answers carry a hitgroup** (a studio hitbox
hit; the native binary counts them in its fifth column). Of the answers, 35,822 (1.2 %) are errors, all of one kind
(tallied by a scratch copy that records each error's text), made by this experiment on purpose: `PM_TraceModel` asked about
one of its studio physents, which have no brush model (`PM_HullForBsp` would dereference a null model in the engine;
`csrs-world` refuses). So answers, refusals included, are the same in wasm as natively on every map in the game data,
studio hitboxes included.

The first run (task 4 part 1, before the studio entities) also gave equal digests on all 150 maps, with 35,814 errors of
the same kind.
