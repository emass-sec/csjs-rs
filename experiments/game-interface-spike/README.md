# game-interface-spike (S4 task 5a)

Throwaway. **Not the interface**: it answers one question for `docs/game-interface.md` (section 9) and its names will not
be copied into `csrs-game`.

**Question** (`BUILD-PLAN.md`, S4, the riskiest assumption added by D21). Can one engine core serve both a native Rust
game with typed state and a C-style game that writes entity fields straight into its own memory and re-enters the
engine from inside its callbacks, with one authoritative copy of each entity, no per-frame copying, stale handles
detected, and the measured re-entry (`SetOrigin > SetAbsBox`, `RemoveEntity > OnFreeEntPrivateData`) working without a
Rust `&mut` aliasing memory C writes?

**What it is** (original code, std only):
- `src/engine.rs`: an engine core generic over an `EntityStore` (where the shared fields live): slots with serial
  numbers and the engine's reuse rule (`SV_AllocEdict`: free time under 2 s or older than 0.5 s), the services a game
  calls (`Cx`: `create`, `remove`, `set_origin`, `set_size`, `ent`, `resolve`), a frame that thinks in slot order and
  re-reads the slot count on every step. No `unsafe`.
- `src/native.rs`: a native game. Records are a Rust struct in a `Vec`; private state is the game's own, keyed by
  handle; hooks are pure functions.
- `src/cabi.rs`: a C-style game (`extern "C"` tables, raw record pointers, private data keyed by address, globals) and
  the adapter between it and the engine: a fixed-capacity C-layout store, the engine context published as a scoped raw
  pointer during C calls, trampolines, and hooks that run with the context withdrawn. All of the spike's `unsafe`.
- `tests/spike.rs`: 6 tests.

**Commands** (repo root; offline containers):
```sh
E=experiments/game-interface-spike
scripts/cargo.sh test --manifest-path $E/Cargo.toml --target-dir $E/target
# i686 (the server's target) and Clippy, in the csrs-rust-i686 image:
docker run --rm --network none -e CARGO_NET_OFFLINE=true -u "$(id -u):$(id -g)" -e HOME=/tmp \
  -e CARGO_HOME=/src/target/.cargo-home -v "$PWD:/src" -w /src csrs-rust-i686 \
  cargo test --manifest-path $E/Cargo.toml --target-dir $E/target --target i686-unknown-linux-gnu
#   ... cargo clippy --all-targets [--target i686-unknown-linux-gnu] -- -D warnings
# wasm32, in the csrs-rust-wasm image:
#   ... cargo build --release --lib --target wasm32-unknown-unknown
```

**Result (2026-12-11)** [verified, ran]:
- 6 of 6 tests pass on x86_64 and on i686; Clippy is clean on both with `-D warnings`; the library builds for
  `wasm32-unknown-unknown`.
- **The same engine code drives both games to the same state and the same call structure** (depth and service of
  every engine step, from the first spawn to the last think): `think > set_origin > abs_box` and
  `think > remove > on_free`, the shapes measured in the call logs.
- **One copy.** Records implement neither `Clone` nor `Copy`; the engine reads fields where they live (a Rust `Vec`, or C
  memory), so a second copy of a record cannot be written without changing the types.
- **The borrow checker enforces the re-entry rule.** Every service that can call back into the game needs the context
  mutably, so engine or native-game code that holds a record reference across such a call does not compile. This
  happened while writing the native game (`E0503`: reading `cx.time` while holding a record from `cx.ent_mut`).
- **Stale handles.** A freed handle never resolves, also after its slot is reused with the next serial. Reuse follows
  the engine's rule: at once during the first 2 s of server time (the call logs show 50 serials on one slot during
  the map load), otherwise only 0.5 s after the free.
- **Hooks cannot re-enter.** A C `SetAbsBox` that calls the engine is refused and counted, not allowed to alias the
  context (the measured `SetAbsBox` and `OnFreeEntPrivateData` never call the engine: 0 nested calls on both maps).
- An entity created during a frame thinks in that frame, because the frame re-reads the slot count.

**Found on the way:**
- **The C store must be fixed-capacity.** C keeps record pointers, so records may never move: the C store allocates
  `max_edicts` records at once (as Xash3D does); only the native store may grow.
- **A C game can write fields without telling the engine.** The first fake C game wrote `mins`/`maxs` directly
  instead of calling `SetSize`, so its abs box was never computed. ReGameDLL writes `pev` fields directly all the
  time; the engine sees such writes only when it next reads the field. So the Rust engine must read entity fields
  when it uses them and keep no cached copies (`docs/game-interface.md`, rule O2).

**Limits:**
- The "C" game is Rust compiled with `extern "C"` functions in the same crate, not the real i386 ReGameDLL; task 6
  (`csrs-gamedll`) does that, and M1 checks it.
- Not run under Miri (the local toolchains have no Miri component; adding one needs the network).
- Single-threaded by design: the scoped context uses a thread-local, which also works on `wasm32-unknown-unknown`.
