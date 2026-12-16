# S4-R: the final remediation report

Branch `s4/r`, 2026-12-16 (sessions 33 and 34). This report answers the independent S4 completion review
(`docs/s4-independent-completion-review.md`, reviewed commit `bf56316`) and the owner's decisions D35, D36 and D37
(`BUILD-PLAN.md`). The detail for every finding is in the matrix, `docs/s4r-remediation.md`: the correction, the
tests and the evidence (E1 to E16). This report summarises it and lists what is still open.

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
| R3 lag-compensation rewind | H3 | **provisionally accepted** (P4, D36). The rewind is bit for bit equal to C's own functions on 20,000 scenes, fault-tested (verified). Moving-target combat against C: section 3 | E12, E16 |
| R4 strict call-log comparison | H5 | **done**, verified with injected faults for every compared key type | E5 |
| R5 the FFI usercmd buffer | M1 | **done**, verified (every byte written; under Miri) | E3 |
| R6 navigation-mesh hashes | M2 | **done**, verified. The library reads only pinned bytes; an unpinned mesh is refused, with no silent fallback | E4 |
| R7 deterministic atan2f | M4 | **done**, verified against glibc i386's result, with cross-target tests | E6 |
| R8 respawn animation | M3 | **open, narrowed**. Time-boxed step done: the rewind hypothesis is refuted. The first difference is how long the victim keeps the spawn yaw after its spawn (section 3) | E15 |
| R9 native interfaces | H6, M5 | **accepted** (D36). The grenade spike and the bot-command contract | E13 |
| R10 recording integrity | M6 | **done**, verified. Pinned recordings, an SSE2 session, strict replay | E10 |
| R11 documents | H3-H5, M1, M2, M4, M11 | **done**. Corrected in place, old text struck through; waiting for the owner's check | (documents) |
| A1 network bounds, local-only default | M7 part | **done**, verified. Departures D2-D5 | E2 |
| A2 exposure requirements | M7, M8 | **done**. `docs/network-exposure.md` E1-E15 are mandatory before untrusted clients | E2 |
| A3 Valgrind on a real bot session | | **done**, verified. Every error is upstream | E11 |
| A4 executed and skipped tests apart | M12 | **done**, verified | E8 |
| A5 `csrs-fs-stdio` safety corrections | L1 | **done**, verified | E7 |
| O1 PT phase 2 manual session | | **done** (D37): 15 of 15 items passed. Outstanding: the intermittent movement anomaly (section 3) | E14 |
| O2, O3 cloud actions | M9 | **owner** | |

Intentional departures from the C reference, D1 to D6, are in matrix section 4. Each one refuses a denial of service
or a fault that C allows; none changes play.

## 2. Verification on the final head

On the final head, 2026-12-16 [verified]:
- `GAME_DATA=… scripts/test-all.sh`: exit 0.
  - Step 1 (the workspace without private inputs): 486 executed and passed, 5 skipped for missing inputs (listed by
    name), 0 failed, 2 ignored.
  - Step 2a (the synthetic game on real maps, and the delta oracle, with inputs required): 9 passed.
  - Step 2b (`gamedll-m1.sh`, the real library on i686, both fills): 89 passed.
- `scripts/clippy.sh`: clean on the host target, the i686 crates and the fuzz targets.
- The workspace tests in their own run: 491 passed, 0 failed, 2 ignored.
- The S4-R evidence runs, the PT phase 2 replay (0 differing steps over 138,775 frames), and the comparison
  sessions of E14 to E16.

Found and fixed on the way: R1's local-only default had broken three e2e scripts (`combat.sh`, `rounds.sh`,
`library-probe.sh`), which no automated suite runs. They now pass `--listen 0.0.0.0:27016` behind their private
proxy (E15).

## 3. Open items

### R3: moving-target combat against C (required by D36)

- **Done [verified]:** three C/Rust pairs on de_dust2 (E16), with the victim walking a repeating cycle (moving 75% of
  the time). The shooter aims and fires an M4A1, body then head, and every probe asks for lag compensation.
  - Each pair gives the same shots, hits, hits while moving, damage and headshot deaths. The one difference is a
    single body hit (10 against 13 damage), and C's own runs differ in that same hit.
  - A fourth pair with `sv_unlag 0` agrees as well, within C's own range.
- **Limits:**
  - C gives the same counts with the rewind off as on, so this session confirms hit registration on moving targets
    but does not test the rewind. The probe aims at the latest position it received, without interpolation delay
    [inferred]. The rewind's equality with C rests on E12, C's own functions used as an oracle.
  - 100 ms of added latency against C is not covered: the capture proxy cannot add delay.
  - Each run fires 30 shots, not the 50 per window the criterion asks for.
- **Proposal:** close R3 on E12 plus E16, recording these limits. Alternatively, ask for a delay option in the capture
  proxy and a probe that aims with the client's interpolation delay, so the comparison exercises the rewind. The
  decision is the owner's (D36).

### R8: the respawn animation (time-boxed; narrowed)

- The planned test was run. Its hypothesis was that the missing rewind explained the difference. **Refuted:** with
  `sv_unlag 0`, C still sends `blending[0]` 134 or 137, then 255. With the rewind in, Rust still sends 116, then 4 or
  11 [verified].
- `blending[0]` is 255 minus the view yaw measured against the gait yaw (`player.cpp:9095-9149`). `Spawn` resets the
  gait yaw and the gait origin (`player.cpp:5770-5775`).
- After the spawn, C's victim entity keeps the spawn yaw (255°) for two updates. Rust's keeps it for one update or
  none, then takes the 180° that the victim's commands carry. The victim's commands turn at the same moment after
  connecting on both servers (3.080 s and 3.063 s), and both servers send the same `svc_setangle` [verified].
- So either C holds the client's angles out (`fixangle`) for longer after the spawn, or the spawn falls at a
  different moment relative to the commands [undetermined].
- The `fixangle` handling, the order of the frame's phases and the command's angle copy were read in both engines,
  and they match [read].
- **Next step, for the owner to schedule:** trace, on both servers, the victim's `fixangle` and `angles` from its `Spawn`
  to the second update afterwards, and when its message goes out. The effect is not only visual. The server builds hitboxes from the blended pose
  (`animation.cpp:1038` reads `blending[0]`). In the head-aim sessions, C registers head hits on the standing victim
  at the 20 s and 26 s facings, and Rust registers none until 38 s, with and without R3 [verified]. This is the
  original M3 symptom.

### PT phase 2: the intermittent movement anomaly

`docs/pt2-movement-anomaly.md`. The recording rules out several server-side causes [verified]:
- server stalls (the worst frame gap in the affected seconds is normal);
- commands run in bursts, dropped or repeated;
- the clock gate (0 refusals);
- a rewind left in place (every rewound player was put back).

It does show single-command view jumps of 45 to 75 degrees, once every 43 and 64 s of play. They come from the
clients' own commands. Their likely cause is false pointer-lock movement values in Chromium [inferred]. The forward
teleport does not appear in the server's data. The diagnostic mode and the three comparison sessions (Rust with lag
compensation on and off, and C) are ready (`docs/playtest-pt2.md`). They need the owner at the browser.

### Others

- P3: the community-map round for R2 needs a map from the owner.
- M10 (a content-based release audit) waits for a public release. L2 to L11 are fixed when S5 touches the code
  (review section 14).
- O2 and O3 are cloud actions for the owner.

## 4. What is verified and what is not

**Verified:**
- the corrections and their regression tests;
- the evidence runs E1 to E16;
- the interactive session's server-side data, including the replay with 0 differing steps.

**Not verified by me:**
- what the browsers showed: radio, blood, the feel of play. The owner checked these by hand (D37).
- the client-side cause of the view jumps [inferred].
- the forward teleport [open].
- how the improved hostages and bots behave beyond the compared sessions (S4 task 9).
