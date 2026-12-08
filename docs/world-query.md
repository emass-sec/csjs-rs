# World queries: the interface as implemented

Status: **implemented for movement (S2)**, rewritten 2026-12-08 to describe the code as it is. The design proposal of
2026-12-07 (D12, D13: one interface, three backends) is kept as the goal. Where the code differs from the proposal, the
differences are listed at the end, with the reason for each. Every statement about code here is **verified by reading**
`crates/csrs-pmove/src/world.rs`, `crates/csrs-pmove/tests/synthetic.rs` and `crates/csrs-spy/src/bin/pm-replay.rs` on
2026-12-08, unless it is tagged otherwise.

## Why the boundary exists

Player movement (`PM_Move`) and collision are two subsystems joined by a narrow boundary: the 30 callbacks in
`playermove_t`. The movement code decides how a player moves. The world answers questions: what is at a point, where does
a box stop, which texture is underfoot. ReGameDLL owns the movement code and the engine owns the answers. Keeping that
boundary as a Rust interface lets each side be built and tested on its own:
- **movement** against recorded answers, before a BSP loader or a collision engine exists (done in S2);
- **collision** against the recorded questions, by checking that it answers like the C engine (S4);
- **both together** on real maps, with the unmodified client. This remains the final test.

## The interface: `csrs_pmove::World`

One trait, `World` (`crates/csrs-pmove/src/world.rs`), with one method per callback that ReGameDLL's movement code
uses. That is **19 of the 30** `playermove_t` callbacks. `PM_Particle`, the twentieth that ReGameDLL references, is
unreachable (`docs/movement-coverage.md`). The other 10 are never referenced.

| Group | Methods |
|---|---|
| Collision queries | `player_trace`, `test_player_position`, `point_contents`, `hull_point_contents`, `hull_for_bsp`, `trace_model`, `get_model_type`, `get_model_bounds`, `trace_texture` |
| Side effects | `play_sound`, `stuck_touch`, `con_printf`, `con_dprintf` |
| Entropy and time | `random_long`, `sys_float_time` |
| Physics info | `physinfo_value_first_byte` (`PM_Info_ValueForKey` on `pm->physinfo`; the code only uses the first byte of the value) |
| Texture table loading (`PM_Init`) | `load_file`, `memfgets`, `free_file` |

The shape of the calls:
- **Every method takes `&mut PlayerMove`.** The engine's answers depend on the struct: the implicit `usehull` field
  and the entity lists. One query also writes to it: `PM_StuckTouch` appends to the touch list. So the hull is not an
  explicit argument. Backends read it from `pm.usehull`, as the C engine does.
- **Entity references** are `EntRef { list: Phys | Move | Vis, index }`. These are indices into the call's lists,
  bounds-checked by the slice, never raw pointers. `HullRef` carries the engine's opaque hull pointer plus its first clip
  node. `get_model_type` and `get_model_bounds` still take the engine's opaque `model` pointer from the physent.
- **Console callbacks** take the format string plus a slice of `int` arguments: the movement code prints only `%i`
  values.
- **Entry points:** `pm_init(pm, world, state)` and `pm_move(pm, movevars, server, world, state, game)`. These are
  generic over `W: World`, so there is no dynamic dispatch.

The state that the C code keeps in globals and statics is explicit:
- **`PmState`**: the stuck table, `rgStuckLast`, the stuck check times, the wading step counter `iSkipStep`, and the
  texture table.
- **`GameInputs`**: the ReGameDLL cvars and the player-object fields that `PM_Move` reads outside `playermove_t`.

## Backends that exist

| Backend | Where | What answers | Used for |
|---|---|---|---|
| `Callbacks` | `crates/csrs-pmove/src/world.rs` | the function pointers in `playermove_t`, whichever host set them | the C engine (live), and pm-replay (recorded answers) |
| Recorded replay | `crates/csrs-spy/src/bin/pm-replay.rs` (C ABI callbacks, not a Rust `World`) | a `pmove-v2.bin` stream. Each query is checked against the next recorded one (function, arguments bit for bit, `usehull`, order), then answered from the record. `PM_StuckTouch` changes the touch list as the engine does | S2 parity for the C libraries and the Rust library alike (`docs/s2-results.md`) |
| `Planes` (test) | `crates/csrs-pmove/tests/synthetic.rs` | a native Rust world of two planes, a floor and a wall | the synthetic course: a pinned digest on x86_64, i686 and wasm32, with no game data |
| Native Rust collision | not written (S4) | a Rust BSP loader with hull and trace code | the full Rust server, checked against recorded questions and then against the C engine on whole maps |

Replay goes through `Callbacks` too: pm-replay loads the Rust library like any `cs_server.so` (`dlopen`, `GetEntityAPI`)
and fills `playermove_t` with its recorded-answer callbacks. The Rust library and the C libraries are therefore tested
through exactly the same ABI path. For S1, `csrs-game-thin` uses `Callbacks` with the live engine's pointers.

The **second use of the recordings** (world under test, questions recorded) runs today against the C engine only:
`REASK=` in `e2e/s05/scenario.sh` with `crates/csrs-spy/src/ffi_reask.rs`. The image's engine gives identical answers.
The SSE2 engine differs in the last bits of some traces. The native Rust collision code (S4) is to be compared bit for
bit with the **SSE2 engine**, and with the x87 engine only for diagnosis (D14).

## Differences from the 2026-12-07 proposal, and why

| Proposal | As built | Reason |
|---|---|---|
| Three traits: `World`, `Effects`, `Entropy` | One trait, `World`, with the effects and entropy as methods | A replay backend must check the **order** of all queries, including sounds and random numbers, in one sequence (`docs/pmove-format.md`). One object that sees every call keeps that order without a shared log. The groups above keep the split visible |
| Plain values (`Vec3`, `Contents`, `Trace`) and an explicit `hull` argument | The C types (`PmTrace`, `c_int` contents) and `&mut PlayerMove` on every call | Bit-for-bit parity was the S2 goal, and the engine's answers depend on fields in the struct. Converting at every query would add a second representation to test. A value-typed facade can be added for the native backend in S4 if it helps |
| `hull_for_bsp(ent) -> (HullHandle, Vec3)` | `hull_for_bsp(pm, EntRef, &mut offset) -> HullRef`, with the engine's opaque pointer | The movement code passes the hull back into `hull_point_contents` unchanged. A native backend can keep its own handle in the pointer field |
| `materials.txt` as plain data, not a world query | Loaded in `pm_init` through `load_file`, `memfgets` and `free_file`, then kept in `PmState.textures` | ReGameDLL reads it through these callbacks, and the recording checks the calls. The table is still plain data after `PM_Init` |
| `*Ex` variants with a Rust closure filter | Not in the trait | ReGameDLL's movement code never calls the `*Ex` callbacks (`docs/movement-coverage.md`) |
| A replay backend as a Rust `World` | The replay backend is pm-replay's C ABI callbacks | One replay tool now serves the C libraries and the Rust library through the same ABI. A Rust `World` replay (no `dlopen`, usable in `cargo test`) is a possible later addition, not needed for S1 |

## What replay is not

- **Not a substitute for map-based tests.** A recording covers only the questions one session happened to ask: the
  places the players went and the hulls they used. Collision code must also be tested on whole maps (all 150 maps parse
  in A0.2), with generated queries compared against the C engine through FFI. In the end, the unmodified browser client
  must play on the Rust server.
- **Not a substitute for the client.** The browser client runs its own copy of the movement code for prediction
  (`docs/interfaces.md`). Server movement that matches ReGameDLL bit for bit is necessary but not sufficient: the
  client's prediction must still agree in a live session. That is S2's open criterion, measured in S1.
- **Per-call parity, not drift.** Replay starts every call from the recorded state, so it does not measure drift over a
  free run (`docs/s2-results.md`).
- **Not proof of hidden state.** The two counters ReGameDLL keeps in function statics are checked only where a use makes
  them visible. `docs/pmove-format.md` ("Hidden counters") lists which checks ran and which are still outstanding.
- **Tied to one build.** A recording reflects one ReGameDLL build, one engine build and one `materials.txt`. Re-record
  when any of them changes. The stream header and the `PM_Init` call make a change visible (layout sizes, file hash).

## Staging

1. **S0.5 (done):** record. The streams are private, because they contain game data (texture names, `materials.txt`
   lines, model names). Only the format and the tooling are in the repository.
2. **S2 (implementation done, 2026-12-08):** the `World` trait, `Callbacks`, Rust movement replayed against the
   recordings, bit for bit against the SSE2 reference (`docs/s2-results.md`).
3. **S1 (next):** the Rust game library runs the movement code live through `Callbacks` against the C engine. This is
   the first live use of the FFI backend.
4. **S4:** the native collision backend, checked first against the recorded questions, then on full maps against the C
   engine, then in play with the unmodified client.
