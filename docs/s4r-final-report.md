# S4-R: the final remediation report

Branch `s4/r`, 2026-12-16 (sessions 33 to 35). This report answers the independent S4 completion review
(`docs/s4-independent-completion-review.md`, reviewed commit `bf56316`) and the owner's decisions D35 to D39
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
| R8 respawn animation | M3 | **open** (D39, option (c) done; the decision is the owner's). Not a game, animation or hitbox difference: the outcome after a round restart depends on the phase between a client's commands and its frames. Under browser-like transport both servers give the same mix of outcomes (section 3) | E15, E18, E20 |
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

Intentional departures from the C reference, D1 to D6, are in matrix section 4. Each one refuses a denial of service
or a fault that C allows; none changes play.

## 2. Verification on the final head

On the final head (code as of `294fa47`), 2026-12-16 [verified]:
- `GAME_DATA=… scripts/test-all.sh`: exit 0.
  - Step 1 (the workspace without private inputs): 490 executed and passed, 5 skipped for missing inputs (listed by
    name), 0 failed, 2 ignored.
  - Step 2a (the synthetic game on real maps, and the delta oracle, with inputs required): 9 passed.
  - Step 2b (`gamedll-m1.sh`, the real library on i686, both fills): 90 passed.
  - Step 3 (new, D38: the Docker-network smoke): 7 clients in the game, 0 failures.
- `scripts/clippy.sh` was last run clean on `294fa47` (host, i686 crates, fuzz targets); no Rust code changed after it.
- The S4-R evidence runs, the PT phase 2 replay (0 differing steps over 138,775 frames), and the comparison
  sessions of E14 to E18 (E17: 16 latency runs; E18: four traces).

Found and fixed on the way: R1's local-only default had broken three e2e scripts (`combat.sh`, `rounds.sh`,
`library-probe.sh`), which no automated suite runs. They now pass `--listen 0.0.0.0:27016` behind their private
proxy (E15).

## 3. Open items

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

### R8: the respawn animation (option (c) done, D39; open for the owner's decision)

E18 found the first divergent update: the victim's first command after the round-restart spawn sees `fixangle` 1 on C
and 0 on Rust. E20 tested option (c). It compared C, Rust, and Rust with an experimental C-like deferred write. Each
was run with Nagle-held and with `TCP_NODELAY` probes, and against the unmodified browser.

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
- **Proposal:**
  - Keep immediate transmission. Matching C would add about a frame of latency only to reproduce a test-client
    artefact.
  - Record the scheduling difference as departure D7.
  - Run the head-aim comparison with `--nodelay` and compare distributions.
  - Close R8, then remove the experimental deferred mode.
  - Limits: 3 to 8 runs per setup and 15 browser restarts, enough to show that both outcomes occur on both servers
    but not to estimate small rate differences.

### PT phase 2: the intermittent movement anomaly

`docs/pt2-movement-anomaly.md`. The two symptoms are now treated separately (D38), and no cause is attributed without
comparative evidence.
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
