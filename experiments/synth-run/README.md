# synth-run (S4 task 5b)

**Question.** Does the native engine slice (`csrs-engine`) running the synthetic game (`csrs-game-synth`) on a real
map produce the same state, tick by tick, on x86_64, on i686 (the server's target, x87-free SSE2 code) and as
`wasm32-unknown-unknown` under Node? Same code, same seed, executed, not just compiled.

**What runs.** `src/lib.rs`: load `de_nuke` from its bytes (with `sound/materials.txt` for movement sounds), connect
one player, and run `TICKS` frames of the scripted walk (`csrs_game_synth::script`: walk, strafe and jump, duck,
back, stand; a 60 ms command every 20 ticks in the last phase, which the engine chops). The synthetic game opens
doors, tosses crates, fires a missile that kills itself on touch, runs timers, spawners and children. After each
tick it records two hashes: the engine's state hash (times, globals, RNG state, slots and serials, every record
field, strings by content, area links, precache tables) and the game's own. `src/bin/native.rs` prints them;
`run.mjs` runs the wasm module under Node and prints the same lines.

**Command** (repo root; offline containers; the game data mounted read-only and never copied):
```sh
GAME_DATA=<your game-data directory> experiments/synth-run/run.sh       # TICKS=3000 SEED=7 by default
```
Output in `out/{x86_64,i686,wasm32}.tsv` (gitignored): tick hashes and a summary of counts, nothing from the map.

**Result (2026-12-16, 3000 ticks, seed 7, S4-R R7)** [verified, ran]:
- The synthetic game now glues a `MOVETYPE_COMPOUND` hinge (`synth_hinge`) to the map's rotating door, so the run
  covers `SV_Physics_Compound`'s matrix path and its `atan2f` (`csrs-world` `matrix_to_entity`, now
  `csrs_math::atan2f`).
- i686: equal to x86_64 (3001 tick hashes); wasm32: equal to x86_64 (3001 tick hashes).
- Summary (identical on all three): 171 entities at the end (the hinge); 211 spawned, 51 removed during `Spawn`; 360
  thinks (the hinge thinks every 0.1 s); 17,820 touches; 34 door moves, 0 blocked; children 1 of 1; **20 hinge turns**
  (thinks in which the hinge's yaw had changed); 0 movement errors; 0 world errors; 59 sounds; `player_bits` unchanged.
- Negative control: with `matrix_to_entity` back on the platform's `f32::atan2` (temporarily, not committed), i686
  differed from x86_64 on 2,879 of the 3,001 tick hashes, from tick 101, and wasm32 on 2,343.

**Result (2026-12-13, 3000 ticks, seed 7, S4 task 6b)** [verified, ran]:
- i686: equal to x86_64 (3001 tick hashes); wasm32: equal to x86_64 (3001 tick hashes).
- Summary (identical on all three): 170 entities at the end; 211 spawned, 51 removed during `Spawn`; 61 thinks;
  17,820 touches; 34 door moves, 0 blocked; 2 engine frees notified; children 1 of 1 in order, 0 order violations;
  0 movement errors; 0 stale handles resolved; 0 world errors; 59 sounds; `player_bits` `4549d9f6c449f5a2c39dfc00`.
- Task 6b changes nothing here: the committed `9331637`, built in a scratch worktree, gives identical tick hashes.
  The counts differ from the 5c result below since task 6a (the D23 spawn fix measured identical hashes before and
  after), most likely through the engine's own random draws added in 6a, which shift the numbers the synthetic game
  draws [inferred, not traced].

**Result (2026-12-12, 3000 ticks, seed 7, after S4 task 5c)** [verified, ran]:
- i686: equal to x86_64 (3001 tick hashes); wasm32: equal to x86_64 (3001 tick hashes).
- Summary (identical on all three): 170 entities at the end; 211 spawned, 51 removed during `Spawn`; 61 thinks;
  17,900 touches; 34 door moves, 0 blocked; 2 engine frees notified; children born 0 in the same frame and 2 in the
  next, 0 order violations; 0 movement errors; 0 stale handles resolved; 0 world errors; 59 sounds.
- Changed from the task 5b result (167 entities, 18,072 touches, children 1/1) by task 5c part 6, which added the
  STEP, PUSHSTEP and COMPOUND entities to the script but left this README behind: the committed part 7 code gives
  the counts above, with the same `player_bits`. Parts 8-12 change no count and not `player_bits`, also checked
  with the new models removed and with the movement-trace fix reverted. They do change the per-tick hashes,
  most likely because the hashed record gained network fields (5c-8) [inferred, not traced field by field].

**Limits.** One map and one script; the synthetic game is a test game, not CS rules. Equality across targets shows
determinism of this code, not agreement with the C engine; that is checked separately (the C call-log shape
comparison in `crates/csrs-spy/examples/game_load_shape.rs`, the RNG oracle, `world_parity`, the movement replay).
