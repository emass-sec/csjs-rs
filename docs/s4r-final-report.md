# S4-R: the final remediation report

Branch `s4/r`, 2026-12-16 and 17 (sessions 33 to 35). This report answers the independent S4 completion review
(`docs/s4-independent-completion-review.md`, reviewed commit `c0d23e0`) and the owner's decisions D35 to D40
(`BUILD-PLAN.md`). The detail for every finding is in the matrix, `docs/s4r-remediation.md`: the correction, the
tests and the evidence (E1 to E20). This report summarises it and lists what is still open.

Nothing has been merged into `stage/s4`, pushed, deployed or uploaded, and no Cloudflare resource has changed. S5
gameplay work has not started.

**Tags.**
- **verified**: measured or run in this milestone. The matrix gives the command for each.
- **read**: checked against the source, not run.
- **inferred**: reasoning only.
- **owner**: waits for the owner.

## 1. Outcome

| Item | Finding(s) | Status | Evidence |
|---|---|---|---|
| R1 client-triggered hang and panic | H1, H2 | **done**, verified. The old engine panicked and hung on the same tests. 32 clients, not 64 (P1, approved) | E1 |
| R2 TraceModel, NumberOfEntities | H4 | **partial**. Equal to C in two probe sessions (verified). The community-map round waits for a map from the owner (P3, outstanding) | E9 |
| R3 lag-compensation rewind | H3 | **done** (D39; P4 approved).  ~~provisionally accepted (P4, D36), kept open (D38).~~ Bit for bit equal to C's own functions on 20,000 scenes (verified). Moving-target combat with 0 to 200 ms of simulated latency, rewind on and off, matches C within the counts; the negative control discriminates; every put-back bit-exact (verified). Section 3 | E12, E16, E17 |
| R4 strict call-log comparison | H5 | **done**, verified with injected faults for every compared key type | E5 |
| R5 the FFI usercmd buffer | M1 | **done**, verified (every byte written; under Miri) | E3 |
| R6 navigation-mesh hashes | M2 | **done**, verified. The library reads only pinned bytes; an unpinned mesh is refused, with no silent fallback | E4 |
| R7 deterministic atan2f | M4 | **done**, verified against glibc i386's result, with cross-target tests | E6 |
| R8 respawn animation | M3 | **done** (D40). Not a game, animation or hitbox difference: the outcome after a round restart depends on the phase between a client's commands and its frames, which C's deferred write and Rust's immediate write set differently. Immediate transmission kept (departure D7). Section 3 | E15, E18, E20 |
| R9 native interfaces | H6, M5 | **accepted** (D36). The grenade spike and the bot-command contract | E13 |
| R10 recording integrity | M6 | **done**, verified. Pinned recordings, an SSE2 session, strict replay | E10 |
| R11 documents | H3-H5, M1, M2, M4, M11 | **done**. Corrected in place, old text struck through; waiting for the owner's check | (documents) |
| A1 network bounds, local-only default | M7 part | **done**, verified. Departures D2-D5 | E2 |
| A2 exposure requirements | M7, M8 | **done**. `docs/network-exposure.md` E1-E15 are mandatory before untrusted clients | E2 |
| A3 Valgrind on a real bot session | | **done**, verified. Every error is upstream | E11 |
| A4 executed and skipped tests apart | M12 | **done**, verified | E8 |
| A5 `csrs-fs-stdio` safety corrections | L1 | **done**, verified | E7 |
| A6 the e2e scripts behind the proxy | (D37, D38) | **done**, verified. Smoke coverage in `scripts/test-all.sh`; the probe answers WebSocket pings; the proxy binary is really built | E19 |
| O1 PT phase 2 manual session | | **done** (D37): 15 of 15 items passed. Outstanding: the intermittent movement anomaly (section 3) | E14 |
| O2, O3 cloud actions | M9 | **owner** | |

Intentional departures from the C reference, D1 to D7, are in matrix section 4. D1 to D6 each refuse a denial of
service or a fault that C allows; none changes play. D7 sends each frame when it is built, not at the next frame as C
does: lower latency, and a different command-to-update phase for the same client timing (R8).

## 2. Verification on the final head

On the implementation commit `2cef655`, 2026-12-17 [verified]:
- `GAME_DATA=… scripts/test-all.sh`: exit 0.
  - Step 1 (the workspace without private inputs): 491 executed and passed, 5 skipped for missing inputs (listed by
    name), 0 failed, 2 ignored. One fewer than before: the experimental deferred-send test was removed with its mode.
  - Step 2a (the synthetic game on real maps, and the delta oracle, with inputs required): 9 passed.
  - Step 2b (`gamedll-m1.sh`, the real library on i686, both fills): 90 passed.
  - Step 3 (the Docker-network smoke): 7 clients in the game, 0 failures.
- `scripts/clippy.sh` clean on `2cef655` (host, i686 crates, fuzz targets).
- The head-aim default after the switch: one Rust run with no `PROBE_ARGS` (`r8-d40-rust-1`) recorded `--nodelay`.
  Its commands arrived a median 10.0 ms after a server packet (10% within 2 ms), and it gave the `TCP_NODELAY`
  pattern of E20 (`fixangle` 1, PostThink 255/137 then 180/244, head hits at 38 and 44 s).
- The S4-R evidence runs, the PT phase 2 replay (0 differing steps over 138,775 frames), and the comparison
  sessions of E14 to E20 (E17: 16 latency runs; E18: four traces; E20: 33 head-aim runs and 6 browser sessions).

Found and fixed on the way: R1's local-only default had broken three e2e scripts (`combat.sh`, `rounds.sh`,
`library-probe.sh`), which no automated suite runs. They now pass `--listen 0.0.0.0:27016` behind their private
proxy (E15).

## 3. R3, R8 and the open items

### R3: moving-target combat against C (accepted, D39)

Accepted as complete (D39). The combination below replaces the shot-for-shot criterion. The limits are carried
into S5.3 (weapons) and S6 (network) as requirements: hitgroups read rather than inferred, several runs per case,
simulated jitter and packet loss.


- **Done [verified], E17:**
  - The capture proxy now delays each direction (`--delay-ms <up>,<down>`). The round trip is their sum: "100 ms" is
    50 ms each way, and the server measured 113 ms (the extra 13 ms is the frame and update interval).
  - The shooter aims where an interpolating client draws the target, 100 ms behind (`--interp 100`, `lerp_msec
    100`). The victim strafes across its view, so the rewind decides the hit.
  - 16 runs: 0, 50, 100 and 200 ms; `sv_unlag` 1 and 0; C and Rust; 63 to 146 shots at the live victim per case.
- **Result:**
  - Rust's hit rate is within C's in every case (the largest difference 0.08, inside the interval).
  - Turning the rewind off lowers the hit rate by 0.60 to 0.73 on both servers. This is the negative control: the
    test sees a missing rewind.
  - Damage per hit: 12.80 (C) against 12.73 (Rust). Hitgroup shares do not differ significantly (p about 0.17).
    Rust tends toward more stomach and fewer leg hits; that is worth watching in S5.3.
  - Every Rust put-back is bit-exact (19,124), and an injected inexact restore is caught.
- **Limits:** statistical, not shot for shot (the sessions are not deterministic); one run per case; hitgroups
  inferred from damage; no jitter or loss; C's restore checked only through E12.
- **Found and fixed on the way:**
  - The probe did not answer WebSocket pings, and the C listener closes a connection 310 s after it opened without
    the answer.
  - The e2e scripts' proxy binary was stale.
- **Kept for S5.3 and S6** (D38; `BUILD-PLAN.md`): the delay, the interpolating and strafing probe, `lag-matrix.sh`,
  `lag-hits.py`.
- ~~**Proposal:** close R3 on E12 and E17. The decision is the owner's.~~ Decided: closed (D39).

### R8: the respawn animation (closed, D40)

E18 found the first divergent update: the victim's first command after the round-restart spawn sees `fixangle` 1 on C
and 0 on Rust. E20 compared C, Rust, and Rust with a temporary C-like deferred write. Each was run with Nagle-held and
with `TCP_NODELAY` probes, and against the unmodified browser.

- **TCP buffering:** the probe's commands are held by Nagle until the server's next packet (0.1 ms after it in
  90-100% of cases). With `TCP_NODELAY` they arrive at any phase, and the browser's do too.
- **Engine scheduling:** C services its WebSocket once a frame. Pong times under `TCP_NODELAY`, median and 90th
  percentile: C 6.5 and 11.0 ms; Rust 1.2 and 2.2 ms; Rust deferred 5.5 and 9.8 ms.
- **Outcome after the restart** (`fixangle` 1 at the first command):
  - Nagle probes: C 3 of 8 runs (2 of 2 without pings); Rust 0 of 5; Rust deferred 3 of 3.
  - `TCP_NODELAY`: C 5 of 8; Rust 5 of 8.
  - Browser: C 3 of 9 restarts; Rust 3 of 6.
- **Headshots:** identical on both servers in all 16 `TCP_NODELAY` runs (38 and 44 s). The 20 s head hit of M3 needs
  Nagle plus C's deferred write.
- **Hitboxes:** the same pose path gives the same head hitbox on both servers, to 0.1 unit.
- **Decision (D40):**
  - Immediate transmission stays: departure D7, with the latency figures above.
  - The head-aim comparison runs with `TCP_NODELAY` probes (`e2e/s4/head-aim.sh`'s default now), compared over
    repeated runs (`e2e/s4r/r8-matrix.sh`). The bone diagnostics and the timing tools stay.
  - The experimental deferred mode was removed (`2cef655`); its code and results stay in `d0156bd` and E20.
- **Limits:** 3 to 8 runs per setup and 15 browser restarts show that both outcomes occur on both servers. They do
  not establish that the rates are equal: no equivalence test was made, and a small rate difference would not show.
  Carried into S6 (`BUILD-PLAN.md`): phase-dependent outcomes are compared as distributions over repeated runs.

### PT phase 2: the intermittent movement anomaly

`docs/pt2-movement-anomaly.md`. Separate from R8 (D40). The two symptoms are treated separately (D38), and no cause is
attributed without comparative evidence.
- **Turning acceleration [verified as a fact, cause open]:** single commands turn the view by 45 to 75 degrees in the
  middle of a smooth turn, once every 43 and 64 s of play. The angles come from the clients' own commands, so the jump
  is made on the client side; the server cannot change them. Hypotheses (the browser's pointer-lock input, the browser
  client's mouse handling, the two-browser setup) are listed with the comparison that would test each. The earlier
  "likely Chromium" wording is withdrawn: it was a hypothesis without comparative evidence.
- **Forward displacement [open]:** not in the server's data (no fast packet, no position jump but respawns). The
  candidates are a client prediction correction (shown only on the client's screen), a rendering stall while moving,
  or the view jump felt as a lurch.
- Ruled out on the server side [verified]: stalls, commands run in bursts, dropped or repeated, the clock gate, a
  rewind left in place.
- Ready for the owner: three comparison sessions (Rust with lag compensation on and off, and C), with the same
  browser, the unmodified client and a fixed routine (`docs/playtest-pt2.md`). The passive browser probe now also
  takes marks with the browser's exact time (F8 forward, F9 turn), and the report lists what lies near each mark, by
  kind.

### Others

- P3: the community-map round for R2 needs a map from the owner.
- M10 (a content-based release audit) waits for a public release. L2 to L11 are fixed when S5 touches the code
  (review section 14).
- O2 and O3 are cloud actions for the owner.

## 4. What is verified and what is not

**Verified:**
- the corrections and their regression tests;
- the evidence runs E1 to E20;
- the interactive session's server-side data, including the replay with 0 differing steps.

**Not verified by me:**
- what the browsers showed: radio, blood, the feel of play. The owner checked these by hand (D37).
- the client-side cause of the view jumps [inferred].
- the forward teleport [open].
- how the improved hostages and bots behave beyond the compared sessions (S4 task 9).

## 5. For the targeted review

**Commits.**
- Final implementation commit: `2cef655` (branch `s4/r`). Later commits change documents only.
- Reviewed commit: `c0d23e0`. The range `c0d23e0..2cef655` holds 27 commits.
- Not merged into `stage/s4`; not pushed.

**Where the code changed** (the range, by finding):

| Area | Files | Findings |
|---|---|---|
| Client-triggered hang and panic; name storage | `csrs-engine/src/signon.rs`, `csrs-game-synth/tests/client_safety.rs` | R1, D1 |
| Lag-compensation rewind and exact restore | `csrs-engine/src/unlag.rs`, `pmove.rs`, `snapshot.rs`; `tests/unlag_oracle.rs`; `csrs-game-synth/tests/unlag.rs` | R3, D6 |
| Network bounds | `csrs-host/src/ws.rs`, `csrs-netchan/src/chan.rs`, `csrs-ws/src/parse.rs` | A1, D2-D5 |
| Transmission timing (unchanged since the review; the experimental switch added in `d0156bd` and removed in `2cef655`) | `csrs-host/src/ws.rs` `send`, `flush`, `csrs-host/src/server.rs` | R8, D7 |
| FFI usercmd buffer, engine functions, nav pins, private library folder | `csrs-gamedll/src/game.rs`, `engfuncs.rs`, `navpin.rs`, `fs.rs` | R5, R2, R6, A5 |
| Deterministic `atan2f` | `csrs-math/src/atan2f.rs`, `tests/atan2f.rs` | R7 |
| Strict call-log comparison | `csrs-gamedll/tests/calllog/mod.rs`, `calllog_faults.rs` | R4 |
| Test clients and diagnostics (not the server) | `csrs-host/src/bin/csrs-probe.rs` (`--interp`, `--strafe`, `--nodelay`, `--ping`, pongs), `csrs-capture` (`--delay-ms`), `csrs-spy` and `csrs-gamedll/src/animtrace.rs` (view, animation and bones), `e2e/s4r/*` | R3, R8, A6 |

**Outstanding items.**

| Item | State | Waits for | Where |
|---|---|---|---|
| R2: the community-map round (P3) | partial; P3 outstanding | the owner: a map, and the P3 decision | matrix R2, section 6 |
| R11: corrected documents | done, check pending | the owner's check | matrix R11 |
| PT phase 2 movement anomaly: turning acceleration (client-side, cause open) and forward displacement (open) | open, separate from R8 (D40) | the owner: three browser comparison sessions, prepared with F8 and F9 marks | `docs/pt2-movement-anomaly.md`, `docs/playtest-pt2.md` |
| O2, O3 cloud actions (M9) | owner | the owner | matrix section 3 |
| M7 (rest), M8: exposure requirements E1-E15 | documented, not implemented | before any untrusted client or map | `docs/network-exposure.md` |
| M10: content-based release audit | deferred | a public release | matrix section 3 |
| L2-L11 | deferred | S5, when the code is touched | review section 14 |
| R3 limits: hitgroups inferred from damage, one run per case, no armoured enemy target, no jitter or packet loss | carried as requirements | S5.3 and S6 | `BUILD-PLAN.md` |
| R8 limits: 3 to 8 runs per setup, 15 browser restarts, no equivalence test; outcomes that depend on D7's phase | carried as a requirement | S6 (distributions over repeated runs) | `BUILD-PLAN.md`, matrix E20 |
| R9: mixed native and Rust entities | accepted (D36); the grenade spike shows a mixed world fails | S5 design | matrix R9, `docs/bot-commands.md` |
| P1: 32 clients, not 64 | approved (D36) | nothing | section 6 |
| Headless-browser memory growth in the browser sessions | known test-harness limit; the session watchdog stops the browser at its 4,000 MB limit (once in E20) | nothing; it limits session length | E20 |
