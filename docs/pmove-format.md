# Movement recording formats (S0.5)

Status: **verified** against the code in `crates/csrs-spy` (encoder `src/ffi_pm.rs`, decoder and validator `src/pmq.rs`, tests
`tests/pmq.rs`) and the i386 layouts measured by `crates/csrs-spy/layout/run.sh` (clang to LLVM IR against the engine headers).
Date: 2026-12-07.

The spy writes two movement streams side by side. Neither replaces the other.

| | v1 `pmove.bin` | v2 `pmove-v2.bin` |
|---|---|---|
| Magic | `CSRSPM01` | `CSRSPM02` |
| Calls | `PM_Move` | `PM_Init` and `PM_Move` |
| Shape | fixed 1,772-byte records | chunks, `u16 kind` + `u32 length` + payload |
| Content | player state before/after, command, move vars, physinfo, hulls | everything in v1, plus the entity lists, every callback with arguments and results in execution order, game-state checkpoints, client commands |
| Use | the S0.5 corpus (`private/s05/session4/`), simple statistics | isolated, deterministic testing of movement (S2) without a map loader or collision code |

All integers and floats are little-endian. Structures copied as raw bytes use the i386 layout of the engine headers.

## v1 (unchanged)

8-byte magic, `u32` record size (1,772), then records:
- `u32` sequence number, `i32` server argument, `f32` server time;
- before the call: the first 592 bytes of `playermove_t`, `usercmd_t` (52), `nummoveent`, `numvisent`, `physinfo` (256), the
  `movevars_t` the pointer refers to (160), `player_mins`/`player_maxs` (96);
- after the call: the first 592 bytes again, then `numtouch`.

The v1 corpus and the golden message fixtures stay as recorded (`docs/s05-results.md`, `docs/golden-messages.md`).

## v2

### Value encodings

| Name | Encoding |
|---|---|
| vec3 | 3 x `f32` |
| opt vec3 | `u8` present, then vec3 if present (for a pointer that may be null) |
| str | `u16` length, then the bytes without the NUL; length `0xFFFF` = null pointer |
| physref | `u8` list (0 `physents`, 1 `moveents`, 2 `visents`) + `u32` index; or list `0xFF` + `u32` raw pointer when the pointer is not inside a list |
| modelref | `u32` raw pointer, str model name (from the engine's `model_t`), `i32` model type (-1 when null) |
| hullref | `u32` raw pointer, `i32` handle (the ordinal of the `PM_HullForBsp` query in the same call that returned this pointer, or -1), `u8` present, then `hull_t` bytes 8..40 (`firstclipnode`, `lastclipnode`, `clip_mins`, `clip_maxs`) |
| pmtrace | 68 raw bytes of `pmtrace_t`. `ent` (offset 48) is an index into `physents` |
| trace_t | 56 raw bytes of the engine's `trace_t` |

Raw pointers are kept only as identities, so a replay can check that two queries got the same object. They are never dereferenced
at replay time.

### Chunks

| Kind | Name | Payload |
|---|---|---|
| 0x01 | STREAM_INFO | text `key=value` lines: format version, layout sizes, recording notes, game-state availability. May repeat |
| 0x10 | CALL_BEGIN | `u32` seq (consecutive from 0 over the stream), `u8` entry (0 `PM_Init`, 1 `PM_Move`, 2 synthetic: a batch of the spy's own queries in wq-random mode, only in `pmove-random.bin`, S4 task 2c), `i32` server argument (-1 for `PM_Init` and synthetic calls), `f32` server time, `i32` `player_index` |
| 0x11 | STATE_BEFORE | head[592], `usercmd_t`[52], `i32` nummoveent, `i32` numvisent, physinfo[256], movevars[160], player_mins/maxs[96], `i32` runfuncs |
| 0x12 | ENTITIES | `u8` list, `u32` count, then per entity: `physent_t`[224], str model name, `i32` model type. One chunk per list (physents, moveents, visents) |
| 0x13 | GAME_STATE | str name, `u32` length, bytes. Today: `rgStuckLast` (256 B, game library global, read through its exported symbol) |
| 0x20 | QUERY | `u32` ordinal, `u16` function id, `u8` depth, `u8` class, `i32` usehull at entry, `u16` + args, `u16` + result |
| 0x30 | STATE_AFTER | head[592], `i32` numtouch, then `numtouch` x pmtrace (the touch list) |
| 0x3F | CALL_END | `u32` seq, `u32` number of QUERY chunks in the call |
| 0x40 | CLIENT_COMMAND | `i32` entity index, `f32` server time, str command line. Written between calls, when the game receives it |
| 0x41 | MARK | `f32` server time, str label. A segment label from the movement-coverage director (`docs/movement-coverage.md`); added to format 2 without a version change, since readers skip unknown kinds |

A call is: CALL_BEGIN, STATE_BEFORE, three ENTITIES, GAME_STATE (if available), QUERY chunks, STATE_AFTER, CALL_END.
Readers skip unknown kinds by their length, so later versions can add chunks without breaking old readers.

**Order.** A query's ordinal is taken when the callback is entered, and its chunk is written when the callback returns. So a nested
query (the engine calling the game's filter during a `*Ex` trace) has a higher ordinal than its parent but is written before it.
Execution order is the ordinal order. `depth` is 0 for calls from the movement code and 1 for calls into the game during a query.

**STATE_BEFORE is what the engine hands over**, not what the movement code works with after its first steps. Two fields matter for
analysis tools (both verified in the recordings): `onground` is always -1, because the engine resets it before every multiplayer call
(Xash `engine/server/sv_pmove.c:549`) and `PM_CategorizePosition` recomputes it; `maxspeed` is the server's `sv_maxspeed` (900) until
`PM_CheckParameters` clamps it to the player's own (250 with a knife). The water level is also recomputed. Replay starts from STATE_BEFORE
as recorded, which is exactly right; a tool that classifies calls must read these values from the queries or from STATE_AFTER
(`crates/csrs-spy/src/coverage.rs` does).

**Classes** (per function, also stored in each QUERY): 0 world query, 1 side effect, 2 nondeterministic input, 3 game callback,
4 utility or resource.

### Callbacks (function ids)

Ids 1-30 follow the order of the function pointers in `playermove_t` (`pm_shared/pm_defs.h:180-215`). "Used" means ReGameDLL's
movement code calls it (`regamedll/pm_shared/pm_shared.cpp`, call sites counted 2026-12-07).

| Id | Callback | Class | Used | Args | Result |
|---:|---|---|:-:|---|---|
| 1 | `PM_Info_ValueForKey` | utility | yes | str s, str key | str |
| 2 | `PM_Particle` | side effect | yes | opt vec3 origin, i32 color, f32 life, i32 zpos, i32 zvel | - |
| 3 | `PM_TestPlayerPosition` | world | yes | vec3 pos, u8 has trace | i32, then pmtrace if has trace |
| 4 | `Con_NPrintf` | side effect | no | str format (values not recorded) | - |
| 5 | `Con_DPrintf` | side effect | yes | str format | - |
| 6 | `Con_Printf` | side effect | yes | str format | - |
| 7 | `Sys_FloatTime` | nondeterministic | yes | - | f64 |
| 8 | `PM_StuckTouch` | side effect | yes | i32 hitent, u8 has trace, pmtrace | - |
| 9 | `PM_PointContents` | world | yes | vec3 p, u8 wants true contents | i32, then i32 true contents if wanted |
| 10 | `PM_TruePointContents` | world | no | vec3 p | i32 |
| 11 | `PM_HullPointContents` | world | yes | hullref, i32 num, vec3 p | i32 |
| 12 | `PM_PlayerTrace` | world | yes | vec3 start, vec3 end, i32 flags, i32 ignore_pe | pmtrace |
| 13 | `PM_TraceLine` | world | no | vec3 start, vec3 end, i32 flags, i32 usehull, i32 ignore_pe | u8 non-null, pmtrace |
| 14 | `RandomLong` | nondeterministic | yes | i32 low, i32 high | i32 |
| 15 | `RandomFloat` | nondeterministic | no | f32 low, f32 high | f32 |
| 16 | `PM_GetModelType` | world | yes | modelref | i32 |
| 17 | `PM_GetModelBounds` | world | yes | modelref | opt vec3 mins, opt vec3 maxs |
| 18 | `PM_HullForBsp` | world | yes | physref | hullref (handle = its own ordinal), opt vec3 offset |
| 19 | `PM_TraceModel` | world | yes | physref, vec3 start, vec3 end, u8 has trace | f32, trace_t if has trace |
| 20 | `COM_FileSize` | utility | no | str name | i32 |
| 21 | `COM_LoadFile` | utility | yes | str path, i32 usehunk, u8 has length | u32 buffer pointer, i32 length, u8 has hash, sha256[32] of the contents |
| 22 | `COM_FreeFile` | utility | yes | u32 buffer pointer | - |
| 23 | `memfgets` | utility | yes | u32 buffer pointer, i32 size, i32 position in, i32 buffer size | u8 non-null, i32 position out, str line |
| 24 | `PM_PlaySound` | side effect | yes | i32 channel, str sample, f32 volume, f32 attenuation, i32 flags, i32 pitch | - |
| 25 | `PM_TraceTexture` | world | yes | i32 ground, vec3 start, vec3 end | str texture name |
| 26 | `PM_PlaybackEventFull` | side effect | no | i32 flags, i32 client, u16 event, f32 delay, opt vec3 origin, opt vec3 angles, f32 f1, f32 f2, i32 i1, i32 i2, i32 b1, i32 b2 | - |
| 27 | `PM_PlayerTraceEx` | world | no | vec3 start, vec3 end, i32 flags, u8 has filter | pmtrace |
| 28 | `PM_TestPlayerPositionEx` | world | no | vec3 pos, u8 has trace, u8 has filter | i32, pmtrace if has trace |
| 29 | `PM_TraceLineEx` | world | no | vec3 start, vec3 end, i32 flags, i32 usehull, u8 has filter | u8 non-null, pmtrace |
| 30 | `PM_TraceSurface` | world | no | i32 ground, vec3 start, vec3 end | u32 surface pointer (Xash3D-specific; identity only) |
| 31 | filter (`pfnIgnore`) | game callback | - | physref | i32 (non-zero = ignore this entity) |

Unused callbacks are recorded anyway: a different game build, or a Rust rewrite of the movement code, might call them.

**Implicit inputs.** `usehull` is stored with every query, because `PM_PlayerTrace` and `PM_TestPlayerPosition` read it from
`playermove_t` rather than taking it as an argument, and the movement code changes it while ducking. The entity lists, the move
variables and `physinfo` do not change during a call. They are stored once, in STATE_BEFORE and ENTITIES.

## What deterministic replay needs, and where it is

| Dependency | Where it comes from | In the recording |
|---|---|---|
| Player state, command, move variables, physinfo, hull sizes | `playermove_t` | STATE_BEFORE |
| Collision world: brush models, other players, ladders | the entity lists + the engine's collision code | ENTITIES; every world query and its result |
| Hull selection while ducking | `usehull` | per QUERY |
| Random numbers (step sounds, stuck offsets) | `RandomLong` (`pm_shared.cpp:183, 251, 2681, 2954`) | QUERY results |
| Time | `Sys_FloatTime` (stuck check, `pm_shared.cpp:1767`) | QUERY results |
| Texture type table | `sound/materials.txt`, loaded once in `PM_Init` (`pm_shared.cpp:3573`) | the `PM_Init` call: path, length, SHA-256 and every line read |
| Stuck-offset state carried between calls | `rgStuckLast[32][2]`, a global (`pm_shared.cpp:6`) | GAME_STATE before every call (the symbol is exported, found at load) |
| Stuck-check times and the step-skip counter carried between calls | `rgStuckCheckTime` and `iSkipStep`, function statics (`pm_shared.cpp:1723`, `:173`) | not readable. Their effects are recorded, and they are reproduced by replaying **all calls of the stream in order**: see "Hidden counters" below |
| ReGameDLL's per-player movement settings (`m_flJumpHeight`, `m_flDuckSpeedMultiplier`, bunny-hop flags, `m_MovementVersion`) | `CCSPlayer` fields read through `pmoveplayer` (`pm_shared.cpp:1639-2770`) | not readable without the game's private layout. They default to 0/false/0.0.0 (`CSPlayer.h:51-58`, `pm_defs.h:106-116`); only a plugin through ReGameDLL's API, or the client command `cl_pmove_version` (`client.cpp:3377`), changes them. CLIENT_COMMAND records every client command, so a replay can confirm `cl_pmove_version` never arrived |
| Side effects: sounds, particles, events, stuck touches, console output | callbacks | QUERY chunks (class 1). Console output: the format string only |
| Results written back | touch list, player state | STATE_AFTER |

Not captured: the arguments of the variadic console callbacks (Rust cannot define a C-variadic function; an assembly stub records the
format string and passes the call through unchanged), and engine memory behind raw pointers beyond the fields listed above.

## Hidden counters: how S2 verifies their reconstruction

Two statics inside ReGameDLL's movement code carry state from call to call. They cannot be read: they are function-local, so they
have no exported symbol, and reading the game library's memory layout is out of bounds for this project.

| Static | Declared | Scope | Start | Read and written |
|---|---|---|---|---|
| `rgStuckCheckTime[32][2]` (`float`) | `pm_shared.cpp:1723` | per player and per side (0 server, 1 client) | 0 when the library loads | `PM_CheckStuck`: a stuck check runs only if more than `PM_CHECKSTUCK_MINTIME` (0.05 s, `pm_shared.h:56`) passed since the last check that ran; that check stores the current time (:1767-1773) |
| `iSkipStep` (`int`) | `pm_shared.cpp:173` | **one for the whole process**: all players, all maps | 0 when the library loads | `PM_PlayStepSound`, wading steps only (`STEP_WADE`, :276-286): with value 0 the step is silent and the value becomes 1; values 1 to 3 play the step, and 3 wraps to 0. So skip, play, play, play |

Both start at library load, not at `PM_Init`, and a map change does not reset them. The spy opens its streams at library load, so
one stream holds one process from the start. Replay therefore runs **every call of every player in stream order, from the start of
the stream**.

**What the recording shows.** Each one leaves one observable bit per use:
- A stuck check makes a `Sys_FloatTime` query. If the throttle let it run, a `PM_StuckTouch` query follows; if not, the call ends.
- A footstep makes a `RandomLong(0, 1)` query (:183, its only use with that range). The next query is a `pl_wade` sound for a played
  wading step, nothing for a skipped one, or another surface's sound (or the tile step's `RandomLong(0, 4)`, :251) for a step that
  is not wading.

**Checked in S0.5, without any movement code.** `experiments/s05-hidden-counters/check.py` rebuilds both counters from those bits
and predicts every use in a stream:

| Recording | Stuck checks | Predicted, time rounded to `float` | Predicted, time kept as `double` | Wading steps | Skip pattern mismatches |
|---|---:|---:|---:|---:|---:|
| C1 (`de_dust2`, two players stuck in each other and in the floor) | 1,088 | 1,088 | 1,064 | 0 | - |
| C4 (`de_aztec`, wading, stuck in the riverbed) | 195 | 195 | 190 | 16 | 0 |
| run 5, C2, C3 | 0 | - | - | 0, 0, 0 | - |

So the model holds for every recorded use, and it settles one detail the port must copy: the time is rounded to `float` before the
comparison (`real_t` is `float` in this build; `docs/float-determinism.md`). The wading sample is small (16 steps, one player).

**How S2 verifies the reconstruction.**
1. **Model check over the whole corpus** (offline, in CI, needs no game files beyond the recordings): the check above as a test.
   It fails if any recorded use contradicts the model. It also writes the reconstructed counter values at every call: a checkpoint
   table.
2. **Replay check**: the Rust movement code keeps the two counters as explicit state (a movement context, not statics) and runs
   against the recorded backend. A wrong counter shows up as a query-sequence divergence at an exact call and ordinal: a missing or
   extra `PM_StuckTouch` and `PM_TestPlayerPosition`, or a missing or extra wade sound.
3. **State comparison at every call**: the Rust code's counter values are compared with the checkpoint table after each call, not
   only when a use makes them visible. That catches an error that has no visible effect yet, such as an off-by-one before the next
   wading step.
4. **Starting mid-stream**: a test that replays one segment, or one player, seeds the counters from the checkpoint table at its
   first call. Without that, only full-stream replay is valid.
5. **Corpus gaps to close in S2**: a longer wading session with two players stepping in turn (the counter is shared); a stream with a
   map change inside one process (the counters must survive it); client-side recordings for index 1 of `rgStuckCheckTime`.

**Which of these checks have actually run (audited 2026-12-08, against the code and the result files).** Replay parity
shows that the movement code **asked the same questions and produced the same observable state**. It does not show
that the two counters held the right value at every call. A counter error with no visible effect yet would pass.

| Check | State | Evidence |
|---|---|---|
| 1. Model check over the corpus | **Partly done.** `experiments/s05-hidden-counters/check.py` ran once by hand on the five x87 recordings of S0.5: 1,283 stuck checks and 16 wading steps predicted, 0 mismatches. **Not done:** it is not a routine test, it does not write the checkpoint table, and it was not run on the SSE2 recordings (`sse2-cov-*`, `sse2full-cov-*`) | `experiments/s05-hidden-counters/README.md` |
| 2. Replay check (a counter error shows up as a query divergence) | **Done** for the C libraries (x87 and SSE2) and for the Rust library: full-stream replay of all 12 recordings, every stuck check and footstep at the recorded ordinal | `docs/s2-results.md`, below |
| 3. State comparison at every call against the checkpoint table | **Not done.** No checkpoint table exists, and the Rust library's `PmState` counters (`stuck_check_time`, `skip_step`) are not exposed to pm-replay. The only hidden state compared at every call is `rgStuckLast`, which ReGameDLL exports | `crates/csrs-spy/src/bin/pm-replay.rs:649-654` |
| 4. Seeding the counters for a mid-stream replay | **Not done.** Only full-stream replay is valid, and pm-replay only does that | |
| 5a. Two players wading in turn (the counter is process-wide) | **Not recorded.** C4 has 16 wading steps from one player | |
| 5b. A map change inside one process (the counters must survive it) | **Recorded and replayed (S1, 2026-12-08).** Two live sessions span `changelevel de_dust2` in one process: the Rust library's (3,472 calls) replays exactly through the SSE2 C library, and ReGameDLL's (5,918 calls, x87) gives identical per-call reports through the Rust and the SSE2 C libraries. Both rebuild the counters from the stream start, so a counter error across the change would show as a query divergence. Short: about 10 s of movement on the second map (a browser memory limit). `PM_Init` runs once per process, not per map | `docs/s1-results.md`, "Map change"; `target/s1/replay/` |
| 5c. Client-side recordings (`rgStuckCheckTime[..][1]`) | **Not recorded.** The server only runs index 0. The client's copy is a different library (`experiments/client-parity/`), replayed per call | |

Checks 1 (as a routine test with a checkpoint table), 3, 4, 5a and 5c are **outstanding**; 5b is covered by replay but
short. In S1 the counters live in the game library's movement state, which persists for the life of the process across
players, connections and map changes, as the C statics do (`docs/s1-results.md`). Replay parity, including across the
level change, is evidence about the observable queries, not proof that every internal counter value matched.

**Verified by full replay (S2, 2026-12-07).** `pm-replay` runs each stream from its start, so the library rebuilds both counters
itself. Before each call it compares the library's `rgStuckLast` with the recorded value (a difference would count as a logic
difference, and is then resynchronised); there was none. The image's own library replays all five x87 recordings with 33,675 of
33,675 calls identical, including every stuck check and footstep. The SSE2 library does the same on its four recordings (21,242 of
21,242).

## How a replay should use it

Built in S2 for the C library (2026-12-07): `crates/csrs-spy/src/bin/pm-replay.rs`, run with `scripts/pm-replay.sh`. It follows the
rules below for a `cs_server.so`; the Rust movement code will use the same recorded backend. Results: `docs/float-determinism.md`.

- Run the movement code under test once per recorded call, **in stream order from the start of the stream**, starting from
  STATE_BEFORE and ENTITIES.
- Hand it a recorded world-query backend. Each time the code calls a callback, the backend takes the next expected query in
  ordinal order and checks it:
  - the function id must match;
  - the arguments must match exactly, floats compared by bit pattern;
  - the implicit `usehull` must match;
  - for game callbacks (the filter), the code under test is run and its answer compared.
  Only after these checks does the backend return the recorded result. The first mismatch stops the call and reports the seq, the
  ordinal, the expected and actual function and the first differing field. That is the divergence point.
- At CALL_END, the backend checks that every expected query was consumed. It then compares the code's STATE_AFTER with the recorded
  one: player state, touch list.
- Side effects are compared, not performed, with one exception: `PM_StuckTouch` changes the struct. The engine's version
  (`engine/common/pm_trace.c:849-864`) returns early if the entity is already in the touch list or the list is full. Otherwise it
  copies the player's velocity into the trace's `deltavelocity`, sets its `ent` and appends the trace to the touch list. A backend must do the same, or the touch count after the call is wrong. `pm-replay` does.
- **Inputs not in the recording.** The cvars `mp_freezetime_duck` and `mp_freezetime_jump` (`game.cpp:175-176`, default 1) are read
  inside `PM_Move` (:2124, :2695). A replay assumes the defaults, which all recorded sessions used.

Replay checks the movement code against the original. It does not test collision: the recorded answers come from the C engine's
collision code. Map-based integration tests (the Rust collision engine and BSP loader against a real map, and finally the unmodified
client) remain required. See `docs/world-query.md`.

## Known divergences from the historical server

Where the Rust movement code (IEEE arithmetic, the SSE2 reference) is **expected** to behave differently from the x87 server image.
They were measured with identical inputs; the details are in `docs/float-determinism.md`. Strict tests run against the SSE2
reference. Against x87 recordings, these calls are reported, not hidden.

The Rust port (S2, 2026-12-08) diverges from the x87 recordings in exactly these 6 calls and in no other path; its per-call
reports equal the SSE2 C library's (`docs/s2-results.md`).

| Where | x87 server | IEEE / SSE2 | Seen in |
|---|---|---|---|
| `PM_Duck` completion, `flDuckTime / 1000.0 <= 1.0 - TIME_TO_DUCK` (:2164) at `flDuckTime == 600` | false: the duck completes one command later | true | C1 seq 1621, 4919, 7820; C2 seq 1309 |
| `PM_UpdateStepSound`, `speed <= 150.0` (:395) when the extended-precision speed is just above 150 | normal step (300 ms) | slow step (400 ms) | C3 seq 2265, 2295 |
