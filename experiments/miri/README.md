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
own target directory (`experiments/game-interface-spike/target/miri`, gitignored), and since task 6b on
`crates/csrs-gamedll` (its unit tests and `tests/boundary.rs`, target directory `target/miri-gamedll`; the test
against the real library is i686-only and compiles to nothing here). `MIRIFLAGS` is passed through
(checked: an unknown `-Zmiri-…` flag is rejected, so the flags do reach Miri). Since task 6b-R, `run.sh` runs
`csrs-gamedll` twice whatever `MIRIFLAGS` says: under `-Zmiri-strict-provenance`, and under
`-Zmiri-strict-provenance -Zmiri-tree-borrows` (extra `MIRIFLAGS` are appended to both).

**i686** (task 6b-R, D26): `i686.Dockerfile` is the same pinned base and nightly with Miri's sysroot built for
`i686-unknown-linux-gnu` when the image is built (the only step that needs the network); runs are offline.
```sh
docker build -t csrs-miri-i686 -f experiments/miri/i686.Dockerfile experiments/miri
docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
  -e MIRIFLAGS="-Zmiri-strict-provenance -Zmiri-tree-borrows" -v "$PWD:/src" -w /src csrs-miri-i686 \
  sh -c 'cargo +$MIRI_NIGHTLY miri test -p csrs-gamedll --target i686-unknown-linux-gnu --target-dir target/miri-gamedll-i686'
```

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

**Result for `csrs-gamedll` (2026-12-13, S4 task 6b)** [verified, ran]: its 10 unit tests and the boundary test
(a C-shaped stand-in library loading a testkit map through the real engine: nested `CreateNamedEntity` →
`PvAllocEntPrivateData`, `RemoveEntity` → `OnFreeEntPrivateData`, `SetOrigin` → `SetAbsBox`, a call from a hook
refused, foreign `string_t`, cvar links, teardown) pass in all four modes: default, `-Zmiri-strict-provenance`,
`-Zmiri-tree-borrows`, and both. The stand-in derives each `STRING()` pointer from the allocation it names (the
engine's arena or its own block), as C's address arithmetic would reach it, so strict provenance checks the adapter
rather than failing on the stand-in's own casts.

**The 5a case under Tree Borrows** (found 2026-12-13): not reported. The case breaks Stacked Borrows, where the
`&mut` retag invalidates the pointer derived from `&Store`; under Tree Borrows that pointer only reads the store
struct, which nothing writes, so the program is accepted [inferred from the two models]. `run.sh` now requires the
report only under Stacked Borrows and shows the Tree Borrows outcome without failing; before, a Tree Borrows run of
`run.sh` ended in "Miri did NOT report the 5a aliasing bug".

**Result for `csrs-gamedll` after task 6b-R (2026-12-13)** [verified, ran]: unit tests 16 (1 ignored: it spawns a
process to see the fail-stop abort), the stand-in with the nested chains and the injected nested panic 3, the dual
store scenario 1 (20 ticks), the review's probes 5 (1 ignored: the process-global variant leaks on purpose, rule
7), doc examples 3. Clean under Stacked Borrows and Tree Borrows, both with strict provenance, on x86-64 and on
i686 (image `csrs-miri-i686`, real i386 layouts and 32-bit `string_t`). The real-library tests compile under Miri
but skip without inputs (they `dlopen` a C library, which Miri cannot run). Miri found undefined behaviour once,
in a new test (a `TraceResult` read with its padding through a transmute); the test was fixed.
On i686 both models report identical virtual times (Miri's isolated clock counts executed steps); the flags were
checked to reach Miri (an unknown flag is rejected).

**Limits.** Miri runs the Rust model of a C game, not ReGameDLL; it says nothing about the real library's pointer
use, its i386 layout or its threads (none). Single-threaded, as the adapter is by design.
