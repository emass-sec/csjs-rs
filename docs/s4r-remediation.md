# S4-R remediation matrix

Milestone S4-R (`BUILD-PLAN.md`, D35) answers `docs/s4-independent-completion-review.md` (reviewed commit `bf56316`).
Branch `s4/r`. This file maps every finding of the review to its correction, its regression tests and the evidence.

**Status words:** **done** (implemented, tested, evidence below), **partial** (some criteria met; the rest named),
**open** (not started), **owner** (needs the owner), **deferred** (allowed by the review to wait; the reason given).

**Evidence marks:** **[ran]** run in this milestone, with the command; **[read]** read in the source; **[inferred]**
reasoning only; **[untested]** behaviour that no test exercises.

## 1. Required corrections (review section 13)

| # | Finding(s) | Status | Implementation | Regression tests | Evidence |
|---|---|---|---|---|---|
| R1 | H1, H2 | **done** (one proposed departure from the criterion: 32 clients, not 64; section 6) | H1: `csrs-engine/src/signon.rs` `userinfo_changed`, `storable_name` (departure D1). H2: `csrs-engine/src/consistency.rs` `consistency_response` stops at an index that is not a checked resource of the current map, as C does (`sv_custom.c:99-106`); not a departure | `csrs-game-synth/tests/client_safety.rs` (both), `signon::tests::storable_names_are_accepted_with_any_suffix` | E1 |
| R2 | H4 | open | | | |
| R3 | H3 | open | | | |
| R4 | H5 | open | | | |
| R5 | M1 | open | | | |
| R6 | M2 | open | | | |
| R7 | M4 | open | | | |
| R8 | M3 | open | | | |
| R9 | H6, M5 | open | | | |
| R10 | M6 | open | | | |
| R11 | H3, H4, H5, M1, M2, M4, M11 (documents) | open | | | |

## 2. Additional work (D35)

| # | Item | Status | Implementation | Tests | Evidence |
|---|---|---|---|---|---|
| A1 | Network bounds (M7 part): queued replies, fragments, unfinished upgrades, closing peers; local-only default | open | | | |
| A2 | Exposure requirements document (M7, M8, review 14) | open | | | |
| A3 | Valgrind on a real bot session | open | | | |
| A4 | Required-input suite reports executed and skipped tests (M12) | open | | | |
| A5 | `csrs-fs-stdio` corrections (L1, unsafe entry, working-directory warning) | open | | | |

## 3. Every other finding

| Finding | Disposition | Status |
|---|---|---|
| M7 (rest: password, `Origin`, message limit) | Documented as mandatory before exposure (A2) | open |
| M8 crafted map memory | Documented as mandatory before accepting maps from strangers (A2) | open |
| M9 cached CZ objects | Owner action O2 (cloud) | owner |
| M10 content-based release audit | Before a public release (review 12.3) | deferred |
| M11 "nothing uploaded" | R11 | open |
| M12 silent skips | A4 | open |
| L1 | A5 | open |
| L2-L11 | When the code is touched in S5 (review 14) unless fixed on the way | deferred |
| O1 manual session | Owner | owner |
| O2, O3 cloud actions | Owner | owner |

## 4. Intentional departures from the C reference

Each is a place where the Rust engine deliberately does not reproduce the inherited C behaviour. Parity does not
require reproducing a denial of service (D35).

| # | C behaviour | Rust behaviour | Why | Where |
|---|---|---|---|---|
| D1 | `SV_UserinfoChanged` (`sv_client.c`, the duplicate-name `while( 1 )`) retries a name that `Info_SetValueForKey` refuses (`..`, `\\`, `"`, or too long) for ever | When the numbered name is refused, the base name is made storable once (no `\\` or `"`, `..` collapsed to `.`, at most 120 bytes, `unnamed` if empty) and numbering continues. A name C accepts is numbered exactly as in C | A client could hang the server (H1) | `csrs-engine/src/signon.rs` |

## 5. Evidence log

**E1 (R1), 2026-12-16** [ran]
- `scripts/cargo.sh test -p csrs-game-synth --test client_safety` on the corrected code: 2 passed in 1.5 s (debug
  build). The slowest of the frames that signed on 32 clients, one after another, all named `noob..`, was under 10 ms.
  Final names: `noob..`, `noob. (1)` ... `noob. (31)`.
- The same test file against the `bf56316` engine (`git stash push crates/csrs-engine`, `timeout -s KILL 90` inside
  the container): the consistency test **panicked**; the names test **ran until it was killed at 90 s**.
- `scripts/cargo.sh test --workspace`: 470 passed, 0 failed, 1 ignored (462 before S4-R, plus 8 new tests of R1 and
  A1). `scripts/clippy.sh`: clean.

## 6. Proposed departures from the review's acceptance criteria

Reported to the owner before being taken as final (D35).

| # | Criterion | Proposal | Why |
|---|---|---|---|
| P1 | R1(a): 64 clients with the same name join | 32 clients, the protocol maximum | `MAX_CLIENTS` is 32 (`common/xash3d_types.h:21`); the client refuses a server announcing more (`csrs-signon/src/client.rs:334-336`, from `cl_parse.c`), so 64 cannot join. The test joins them one at a time, because the duplicate check only looks at spawned players (as in C) |
