# miri (S4 task 5b)

**Question.** Does the C-style adapter pattern of `experiments/game-interface-spike` (raw record pointers handed to
C, a scoped engine context reached from `extern "C"` trampolines, nested callbacks, pointers kept by C after a
free) obey Rust's aliasing, provenance and allocation-lifetime rules? The native tests cannot tell: undefined
behaviour can pass them. Miri can, for the Rust model of the C side. It cannot check the real i386 ReGameDLL, which
stays the job of task 6 and M1.

**Toolchain** (approved for this task: in a container, nothing on the host). `Dockerfile` here, image `csrs-miri`:
- base `rust:1-bookworm@sha256:75d26c23…` (the digest `fuzz/Dockerfile` pins), whose stable toolchain stays the default:
  rustc 1.100.0 (0ef1bc386 2026-11-09);
- one pinned nightly, `nightly-2026-12-08`, with the `miri` and `rust-src` components: rustc 1.102.0-nightly
  (0d885462f 2026-12-07), cargo 1.102.0-nightly (17f7fa48a 2026-12-05), miri 0.1.0 (0d885462f4 2026-12-07);
- Miri's sysroot built at image build time (`MIRI_SYSROOT=/opt/miri-sysroot`), so test runs are offline.

The workspace build stays on stable Rust; only `cargo +$MIRI_NIGHTLY miri …` in this image uses the nightly.
Building the image needs the network once; it was built on 2026-12-11.

**Command** (repo root):
```sh
experiments/miri/run.sh                                              # Stacked Borrows (default)
MIRIFLAGS=-Zmiri-strict-provenance experiments/miri/run.sh
MIRIFLAGS="-Zmiri-tree-borrows -Zmiri-strict-provenance" experiments/miri/run.sh
```
`run.sh` builds the image if missing, then runs `cargo miri test` on the spike offline, as the host user, with its
own target directory (`experiments/game-interface-spike/target/miri`, gitignored). `MIRIFLAGS` is passed through
(checked: an unknown `-Zmiri-…` flag is rejected, so the flags do reach Miri).

**The kept regression case** (task 5c): `tests/miri_regression.rs` in the spike reproduces the 5a aliasing bug in a
few lines (a store pointer published from `&Store`, then `&mut Store`, then a read through the published pointer).
It is `#[ignore]`d natively, being undefined behaviour on purpose; `run.sh` runs it under Miri with `--ignored` after the
normal tests and **requires** Miri to report undefined behaviour, so the check fails if the pattern ever stops being
caught. Result (2026-12-11): reported ("Undefined Behavior: attempting a read access using <tag> … but that tag does
not exist in the borrow stack").

**Result (2026-12-11)** [verified, ran]:
- The spike's 6 tests and the 4 boundary tests (`tests/boundary.rs`: bad pointers, a pointer kept across reuse,
  calls after shutdown, nested callbacks) pass under all three modes, with no undefined behaviour reported.
- **Before the fix, Miri reported undefined behaviour** in the 5a adapter: the store was published to the trampolines
  as a pointer derived from a shared reference, and a later `&mut` borrow of the store invalidated it. The fix
  (publish only the allocation's raw base pointer and capacity) and the lesson for `csrs-gamedll` are in the spike's
  README.

**Limits.** Miri runs the Rust model of a C game, not ReGameDLL; it says nothing about the real library's pointer
use, its i386 layout or its threads (none). Single-threaded, as the adapter is by design.
