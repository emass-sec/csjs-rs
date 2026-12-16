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
| R1 | H1, H2 | open | | | |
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

## 5. Evidence log

Entries are added as each item is completed.
