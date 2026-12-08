# World queries: one interface, three backends (design)

Status: **design** (the Rust trait is not implemented; the replay backend and the re-ask check exist for the C code, S2), **approved by you 2026-12-07 (D13)**. Written 2026-12-07 with the S0.5 world-query recording
(`docs/pmove-format.md`). What exists today: the recorder and the format (`crates/csrs-spy`). Everything below is for S2 and later.

## Why

Player movement (`PM_Move`) and collision are two subsystems with one narrow boundary between them: the 30 callbacks in
`playermove_t`. On one side, the movement code decides how a player moves. On the other, the world answers questions: what is at this
point, where does this box stop, which texture is underfoot. The original code already keeps these apart: ReGameDLL owns the movement
code, the engine owns the answers.

If the Rust port keeps that boundary as an interface, each side can be built and tested on its own:
- **movement** against recorded answers, before a BSP loader or a collision engine exists;
- **collision** against the recorded questions, by checking that it gives the same answers as the C engine;
- **both together** on real maps, which stays the final test.

## The interface

A Rust trait shaped after the callbacks, with plain values instead of pointers. Sketch, to be fixed in S2:

```rust
pub trait World {
    fn point_contents(&mut self, p: Vec3) -> (Contents, Contents);              // (contents, true contents)
    fn player_trace(&mut self, start: Vec3, end: Vec3, flags: TraceFlags, ignore: Option<EntIndex>, hull: Hull) -> Trace;
    fn test_player_position(&mut self, pos: Vec3, hull: Hull) -> (Option<EntIndex>, Trace);
    fn hull_for_bsp(&mut self, ent: EntRef) -> (HullHandle, Vec3);              // offset
    fn hull_point_contents(&mut self, hull: HullHandle, num: i32, p: Vec3) -> Contents;
    fn trace_model(&mut self, ent: EntRef, start: Vec3, end: Vec3) -> (f32, ModelTrace);
    fn trace_texture(&mut self, ground: EntIndex, start: Vec3, end: Vec3) -> Option<TextureName>;
    fn model_type(&mut self, m: ModelRef) -> ModelType;
    fn model_bounds(&mut self, m: ModelRef) -> (Vec3, Vec3);
    // *Ex variants take `&mut dyn FnMut(EntRef) -> bool` as the filter.
}

pub trait Effects {                     // side effects: performed live, compared in replay
    fn play_sound(&mut self, s: &Sound);
    fn particle(&mut self, p: &Particle);
    fn stuck_touch(&mut self, hitent: EntIndex, t: &Trace);   // also changes the move state, see the notes
    fn playback_event(&mut self, e: &Event);
}

pub trait Entropy {                     // nondeterministic inputs: live in a server, recorded in replay
    fn random_long(&mut self, lo: i32, hi: i32) -> i32;
    fn float_time(&mut self) -> f64;
}
```

Notes:
- The hull is an explicit argument. In C it is the implicit `usehull` field, which the recording keeps per query for exactly this reason.
- Entity references are indices into the call's entity lists, never pointers. The recording stores pointers inside the lists as list
  and index.
- `stuck_touch` is not only an effect: the engine appends the trace to the player's touch list (`engine/common/pm_trace.c:849-864`,
  `docs/pmove-format.md`). Every backend, including replay, must change the move state the same way. Found when the first replay
  reported a touch count of 0 where the recording had 1 (verified 2026-12-07).
- `Entropy` keeps randomness and time out of the movement code. That is what makes a move replayable and a server testable.
- The texture-type table (`materials.txt`) is plain data loaded at initialisation, not a world query. The Rust movement code takes it
  as a table. The recording keeps its hash and the lines read, so a test can check it has the same table.

## The three backends

| Backend | What answers | When | Used for |
|---|---|---|---|
| **C engine through FFI** | the original Xash3D collision code, called through the engine's own `playermove_t` callbacks | from S1/S2, while the C engine still runs the server (approach A) | running Rust movement inside the real server; recording more sessions |
| **Recorded replay** | a `pmove-v2.bin` stream: each query is checked against the next recorded one (function, arguments bit for bit, hull, order), then answered from the record | S2 | developing and testing Rust movement with no map and no collision code; regression tests in CI without game files beyond the recording |
| **Native Rust collision** | a Rust BSP loader and hull/trace code | S4 (engine core) | the full Rust server; also checked against recordings, by asking it the recorded questions and comparing its answers |

The same recordings serve two purposes:
- **Movement under test, world recorded.** The replay backend answers. A divergence means the movement code asked a different
  question than ReGameDLL did.
- **World under test, questions recorded.** The native collision backend answers the recorded questions. A divergence means the
  collision code answered differently than the C engine. This check does not need the movement code at all.

The second use already runs against the C engine (`REASK=` in `e2e/s05/scenario.sh`, `crates/csrs-spy/src/ffi_reask.rs`). It asks
the recorded questions again, either through the image's engine or through an SSE2 build of it. The image's engine gives identical
answers. The SSE2 engine differs in the last bits of some traces. The native Rust collision code should therefore be compared bit
for bit with the **SSE2 engine**, and with the x87 engine only for diagnosis (D14, `docs/float-determinism.md`).

## What replay is not

- **Not a substitute for map-based tests.** A recording only covers the questions one session happened to ask: places the players went,
  hulls they used. Collision code must also be tested on whole maps (all 150 maps parse in A0.2), with generated queries compared against
  the C engine through FFI. In the end, the unmodified browser client must play on the Rust server.
- **Not a substitute for the client.** The browser client runs its own copy of the movement code for prediction (`docs/interfaces.md`).
  Server movement that matches ReGameDLL bit for bit is necessary but not sufficient: the client's prediction must still agree in a
  live session.
- **Tied to one build.** A recording reflects one ReGameDLL build, one engine build and one `materials.txt`. Re-record when any of
  them changes. The stream header and the `PM_Init` call make the change visible: layout sizes, file hash.

## Staging

1. **S0.5 (done):** record. Streams are private: they contain game data (texture names, `materials.txt` lines, model names).
   Only the format and the tooling are in the repository. Coverage of movement paths and callbacks, and the gaps:
   `docs/movement-coverage.md`. Floating-point differences between the 32-bit C build and Rust: `docs/float-determinism.md`.
2. **S2:** the `World`/`Effects`/`Entropy` traits; a decoder for the replay backend with divergence reports; Rust movement code
   replayed against the recordings. Then Rust movement running inside the real server through the FFI backend.
   Strict bit-for-bit comparison is the pass criterion; a numerical-divergence diagnostic mode explains failures
   (`docs/float-determinism.md`). The two unreadable ReGameDLL counters are checked as `docs/pmove-format.md` ("Hidden counters")
   describes.
3. **S4:** the native collision backend, checked first against the recorded questions, then on full maps against the C engine, then
   in play with the unmodified client.
