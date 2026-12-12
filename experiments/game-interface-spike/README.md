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
- `tests/spike.rs`: 6 tests. `tests/boundary.rs` (task 5b): 4 tests of the C boundary, written to run under Miri.
  `tests/miri_regression.rs` (task 5c): the 5a aliasing bug, kept; ignored natively, and Miri must report it
  (`experiments/miri/run.sh`).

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

**Task 5b: the C boundary under Miri (2026-12-11)** [verified, ran]. `experiments/miri/` (README there) runs the
spike's tests under Miri with a pinned nightly inside a container. The boundary tests (`tests/boundary.rs`):
- `pointers_that_name_no_record_are_ignored_without_being_read`: null, misaligned, one-past-the-end, inside a record,
  and a pointer to a stack value, all passed in by the fake C game; each is refused by address arithmetic alone.
- `a_kept_pointer_follows_the_slot_as_in_c`: the C game keeps a record pointer after the entity is removed and
  writes through it once the slot is reused. As in Xash3D, the write lands in the new occupant's record (valid C
  behaviour, kept), and it is a defined write into live memory, not undefined behaviour.
- `the_engine_table_after_shutdown_is_refused`: engine calls with no active context are refused and counted, the
  pointer never touched.
- `nested_callbacks_keep_one_live_context`: think → set_origin → abs-box hook → a refused engine call, then the
  next think, with exactly one context live at every depth.

Results: 6 + 4 tests pass natively (x86_64 and i686) and under Miri in three modes: default Stacked Borrows,
`-Zmiri-strict-provenance`, and `-Zmiri-tree-borrows -Zmiri-strict-provenance`.

**Miri found undefined behaviour in the 5a adapter, now fixed.** The adapter published the store as
`*const CStore`, a pointer derived from a shared reference to the store struct, and the trampolines read record
pointers through it. When the engine later took `&mut` to the same store (`sv.spawn`), that retag invalidated the
published pointer's tag, so the next trampoline read through a dead tag (Stacked Borrows: "trying to retag from … for
SharedReadOnly … tag does not exist"). The native tests passed; only Miri saw it. The fix (`Region` in
`src/cabi.rs`): publish only the records allocation's own raw base pointer (from `Box::into_raw`, never from a
reference) and the capacity; `index_of` turns a C pointer into a slot by address arithmetic and checks null,
alignment and range before anything is dereferenced; `ptr(i)` gives a raw pointer derived from the base. The lesson
for `csrs-gamedll`: **a pointer the adapter keeps for C must come from the raw allocation, never from a Rust
reference to a struct that Rust code later borrows mutably.**

**Limits:**
- The "C" game is Rust compiled with `extern "C"` functions in the same crate, not the real i386 ReGameDLL; task 6
  (`csrs-gamedll`) does that, and M1 checks it. Miri checks this Rust model of the C side, not ReGameDLL: it is no
  substitute for running the real library.
- Single-threaded by design: the scoped context uses a thread-local, which also works on `wasm32-unknown-unknown`.
