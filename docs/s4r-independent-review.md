# S4-R independent completion review

Reviewed 2026-12-17. Reviewer: an independent review session (Claude), not the development agent. Branch `s4/r`,
review target `06b1582`, implementation `2cef655`, baseline `c0d23e0`.

No implementation code, test, branch, remote, server or cloud resource was changed. Probes ran in scratch clones
outside the repository. This file is the only file written here, and it is not committed.

| Mark | Meaning |
|---|---|
| **[ran]** | I ran it in this review |
| **[recomputed]** | I ran my own or the project's analysis on recorded data; I did not repeat the session that made the data |
| **[read]** | I read it in the source |
| **[recorded]** | Stated by the project's evidence; not repeated here |
| **[inferred]** | My reasoning from the above |

---

## 1. Executive assessment

**Decision: approve with required corrections.** There are two, and both are edits to planning documents (section 7).
**No engine code has to change before S5 starts.**

The remediation is real. The old engine panics and hangs on the new R1 tests, and the new engine passes them [ran].
The full suite gives the reported counts from a fresh clone [ran]. The recorded browser-and-bots session replays with 0
differing steps on a server I built [ran]. All eleven corrections can close; R2 closes with one test still not performed.

What this review adds:

1. **The lag compensation is right, but the tests would not notice if part of it broke.** I measured the rewind's age
   directly and it is exact. Four deliberate faults in the engine-side inputs pass every existing test (N3).
2. **The rewind is needlessly expensive.** At 32 clients it more than doubles the frame cost, past the 10 ms tick
   (N4).
3. **One connection can still stall the listener and grow its memory without bound**, at high send rates (N5). This
   does not matter for trusted local use. The exposure list does not cover it.
4. **The S5 plan omits work its own exit checks need**, and the interface document still requires the mixed
   Rust/C++ world that D35 rejected (N1, N2). These are the two required corrections.

---

## 2. Independent verification results

### 2.1 Range and suite

| Check | Result |
|---|---|
| `2cef655..06b1582` | Documentation only: `BUILD-PLAN.md`, `STATUS.md`, `s4r-final-report.md`, `s4r-remediation.md` [ran] |
| `c0d23e0..2cef655` | 27 commits, 134 files [ran] |
| `test-all.sh` step 1, fresh clone | 491 executed and passed, 5 skipped for missing inputs, 0 failed, 2 ignored [ran]. Same as the report |
| Step 2a, inputs required | 9 passed [ran]. Same |
| Step 2b, real library, i686, both fills | 90 passed [ran]. Same |
| Step 3, Docker smoke | **Failed first, then passed** [ran]. Two scripts' own 8,000 MB guard refused at about 7,000 MB free. I did not override it. After I released page cache (18,374 MB free) the smoke gave 7 clients, 0 failures. See N11 |
| `clippy.sh` | Clean for the host and i686 crates [ran]. Fuzz targets not checked: their offline crates were not in my clone |

### 2.2 Probes

| Probe | Result |
|---|---|
| R1 tests on the `c0d23e0` engine | Panic, "the len is 55 but the index is 355"; the name test still running after 60 s [ran] |
| R1 tests on the head | Both pass, 1.5 s in a debug build [ran] |
| R5 test under Miri on the old code | Fails: uninitialised memory at byte 3 [ran] |
| R5 test under Miri on the head | Passes on x86-64 and i686, under Stacked and Tree Borrows [ran] |
| R7 exhaustive math tests | Pass on x86-64, i686 and wasm32 (Emscripten, Node) [ran] |
| Synthetic game, 3,001 ticks | Equal hashes on x86-64, i686 and wasm32 [ran] |
| wasm32 build of engine, game interface and synthetic game | Builds [ran] |
| Replay of `r4` (8,517 frames) | 0 differing steps [ran] |
| Replay of the PT phase 2 session (138,775 frames) | 0 differing steps [ran] |
| Replay with another cvar value; a recording with one bit changed | Both refused [ran] |
| Recording pins | The real recording passes; a changed copy fails [ran] |
| Grenade spike, three variants | Baseline 33 searches; solid native entity SIGSEGV; non-solid one stops the search at call 27 and keeps 100 health [ran]. As recorded |
| Rewind age against latency plus interpolation | Position error 0.00 units in 11 of 12 cases; the 12th had no usable samples [ran] |
| Valgrind bot session (E11) | 13 contexts; faulting frame and origin in `cs_server.so` in all 13 [recomputed] |
| Valgrind, real library, two clients with lag compensation on | Test passes; 5 contexts, all upstream, no invalid reads or writes [ran] |
| R3 and R8 statistics | Reproduced from the recorded runs [recomputed] |

---

## 3. R1-R11 acceptance matrix

| # | Implementation | Regression tests | Independent evidence | Remaining limits | Close? |
|---|---|---|---|---|---|
| **R1** hang and panic | Correct. Numbering ends because the base name is made storable once; the consistency check stops at the first index not on the list, as C does [read] | Adequate: both fail on the old engine | [ran], old and new | 32 clients, not 64 (P1, approved). The 10 ms bound is still measured in debug builds (N10) | **Yes** |
| **R2** `TraceModel`, `NumberOfEntities` | Match `sv_game.c:2170-2210`, `:3837-3848` [read] | Adequate: two C recordings, call for call | Both sessions pass in my suite run [ran] | **The community-map round was not performed** | **Yes, for S5.** Carry the round to S5.5 (section 6) |
| **R3** lag compensation | Correct [read], [ran] | Good for the walk and the restore; **a gap in the inputs** (N3) | Age measurement; mutation tests; recomputed statistics | Section 4.1 | **Yes** |
| **R4** strict comparison | Correct. Justified keys are explicit per function | Adequate. One justification is too wide (N8) | Extra faults injected [ran] | A missing state on a live entity's `Spawn` passes; a wrong one is caught | **Yes** |
| **R5** usercmd buffer | Correct: all 52 bytes written, 4-aligned; the log records the same bytes | Adequate: fails on the old code | Miri, both widths, both models [ran] | None | **Yes** |
| **R6** mesh pins | Correct: path, size and SHA-256 checked on the exact bytes lent | Adequate, with the real library | Tests pass [ran]; the bot and shared code opens files only through `LOAD_FILE_FOR_ME` [read] | A rare panic on odd file names (N9) | **Yes** |
| **R7** `atan2f` | Correct; no platform trigonometry left on the game path [read] | Adequate: 10 million pairs plus edges | Three targets [ran] | `pow` and `acos` are still missing, and S5.3 needs them (N2) | **Yes** |
| **R8** respawn pose | No code defect found | The tools are kept | Recomputed from all recorded runs | Small samples; rates not shown equal | **Yes** |
| **R9** S5 architecture | Decision and contract sound | One bot only in the contract test | Spike repeated [ran] | The documents disagree (N1); the plan has gaps (N2) | **Yes, with the two corrections** |
| **R10** recordings | Pins correct; header mismatch refused | Adequate | Replays, cuts and changed bytes [ran] | A cut exactly between two events is not seen; `play-replay.sh` does not guard against a stale binary (N7) | **Yes** |
| **R11** documents | The cited statements are corrected in place | - | Spot-checked in five documents [read] | `game-interface.md` missed (N1) | **Yes, with N1** |

**Additional work.** A1's bounds are implemented as described, with two gaps (N5, N6). A3's classification holds. A4's
executed and skipped counts are accurate. A5 is correct: an exclusive 0700 folder and an `unsafe` entry point with its
contract [read]. A6's smoke test works, but reports a guard refusal badly (N11).

---

## 4. Assessment of R3, R8 and R9

### 4.1 R3: lag compensation

**The code is right.**
- `rewind` follows `sv_pmove.c:680-834`: the latency caps, the interpolation bounds, the choice of two frames, the
  teleport and no-interpolation rules, and the 1 s limit [read].
- `restore` runs on every return path of the command, including a player removed mid-command. It leaves a player the
  game itself moved [read].
- The moving client collides with players where they really are [read].

**What each piece of evidence shows.**

| Evidence | Shows | Does not show |
|---|---|---|
| 20,000-scene oracle (compiles the unmodified C) | The walk and the put-back equal C bit for bit | That the engine feeds them the right values |
| Synthetic session | A rewind happens, has a plausible size, and is undone exactly | The right **time** |
| E17, C against Rust | No large difference in play | Equality |
| `sv_unlag 0` control | A missing rewind is obvious: hit rate falls by 0.60 to 0.73 on both servers [recomputed] | Small timing errors |

**Mutation tests** [ran]. I changed the engine-side code and ran the oracle and the session test:

| Fault | Existing tests | My age measurement |
|---|---|---|
| Rewind computed but not applied | caught | caught |
| Player never put back, or put back without relinking | caught | not its purpose |
| Starts one frame past the newest | caught | caught |
| **Latency taken as 0** | **missed** | caught |
| **Interpolation time ignored** | **missed** | caught |
| **Newest frame skipped** | **missed** | caught |
| **Update interval taken as 0** | **missed** | caught |
| **Rewound player not relinked** | **missed** | missed; correct by reading only |

The age measurement moves a target at a known speed, and compares the rewound position with where the target was at
`now - latency - max(interpolation, update interval)`. It ran with 0, 50, 100 and 200 ms of added one-way delay and
interpolation of 0, 50 and 100 ms.

**Statistics** [recomputed]. With the rewind on, C hit 241 of 271 and Rust 237 of 264.
- Pooled difference (C minus Rust): -0.008, 95% interval -0.061 to +0.045.
- The widest single case is 200 ms: -0.077, interval -0.204 to +0.055.
- Hitgroup shares: p = 0.18. This is absence of evidence for a difference, not evidence of equality.
- The intervals treat shots as independent. Shots in a burst are not, so the real uncertainty is larger [inferred].
- Seeing a drop from 0.9 to 0.8 reliably takes about 200 shots per server and case. The runs have 63 to 76.

**Is it enough for S5?** Yes. The oracle plus the age measurement settle correctness better than a shot-for-shot run
could. The sessions only need to rule out gross errors, and they do. **Exact gameplay equivalence is not established
and should not be claimed.** The open limits (inferred hitgroups, one run per case, no armoured enemy, no jitter or
loss) are in `BUILD-PLAN.md` S5.3 and S6 [read].

### 4.2 R8: the pose after a respawn

**The chain of evidence holds.** I recomputed all 34 recorded head-aim runs [recomputed]:

| Setup | `fixangle` still set at the first command |
|---|---|
| C, buffered probe | 3 of 8 |
| Rust, buffered probe | 0 of 3 |
| Rust with C-like deferred sending, buffered probe | 3 of 3 |
| C, `TCP_NODELAY` | 5 of 8 |
| Rust, `TCP_NODELAY` | 5 of 8 |

- Buffered probes send 0.1 ms after a server packet; `TCP_NODELAY` probes send about 10 ms after one. So buffering
  ties the client's phase to the server's.
- All 16 `TCP_NODELAY` runs have head hits in the same two windows, whichever way `fixangle` fell.
- The extra early head hits appear only with buffering **and** `fixangle` set, on C and on deferred Rust.
- That the same pose path gives the same hitbox to 0.1 unit, and the browser counts (3 of 9 and 3 of 6), are
  [recorded].

**Limits.** 5 of 8 against 5 of 8 allows a true difference of up to about 0.40 either way. The browser counts allow
-0.55 to +0.28. The data show that both outcomes occur on both servers, not that the rates are equal. The documents
say so.

**Immediate transmission is sound.** C's delay is a side effect of when its listener is serviced, not a protocol
rule. Rust changes neither which frames are built nor what is in them. The deferred mode is gone from the code
[read]. **No engine correctness problem is demonstrated by R8.**

### 4.3 R9: the S5 architecture

**The decision is right.** A solid native entity crashes the C++ game as soon as a player looks at it, and a
non-solid one cuts the blast's search short. Both repeated [ran]. Side by side is the only approach that needs no
C++ object layouts.

**Bot ordering is not a significant risk** [read], [inferred].
- In both designs the commands run one after another, so kills are still sequential and the lower slot keeps its
  advantage.
- The difference is what a later bot **sees**: earlier bots one command old. ReGameDLL's command interval is 1/30 s
  (`game_shared/bot/bot.h`), so that is about 8 units at 250 units/s.
- A full decision is made only every 0.1 s in C, so most decisions already use older data.
- The second difference affects only `trigger_setorigin` copying a bot's position: one frame late. The documents left
  this unchecked; I read `dlls/addons/trigger_setorigin.cpp`.
- If S5.8 finds a difference, asking `bot_commands` once per bot is a small change. The existing test has one bot, so
  S5.8 should add one with several.

---

## 5. Deliberate departures from C

| # | Departure | Assessment |
|---|---|---|
| D1 | Unstorable names are cleaned once | **Accept.** Names C accepts are unchanged |
| D2 | Fragments limited to one message per stream | **Accept.** An honest client never reaches it |
| D3 | Unread pongs close the connection at 512 KiB | **Accept.** It bounds output only; input is N5 |
| D4 | Limits on pending and closing connections | **Accept.** See N6 for the peer count |
| D5 | Oversized frames refused at their length | **Accept** |
| D6 | Every rewound player is put back exactly | **Accept.** C can leave a player displaced |
| D7 | Frames sent when built | **Accept** (4.2). It shifts phase-dependent outcomes, so S6 compares distributions |
| P1 | 32 clients in the R1 test | **Accept.** It is the protocol maximum |
| - | Bot commands decided together, then run | **Accept** (4.3) |

---

## 6. New findings

No critical or high findings.

### Medium

**N1. The interface document still requires the rejected mixed world.** `docs/game-interface.md` 18.2 is tagged
`[requirement]` and says S5 must show native and ReGameDLL classes coexisting in one map. Section 17.5 says the S5
store is the C-layout one, with both kinds side by side. Neither mentions D35 [read]. **Required correction C1.**

**N2. The S5 plan omits work its exit checks depend on.** [read]
- **The comparison harness.** Every milestone is judged by "equal to C", but no milestone builds the tool that runs
  both games on the same scripted input. `--replay` cannot do it: it refuses a recording made with another game, by
  design.
- **Labelled random draws.** The plan says draws are labelled by caller. `random_long` and `random_float` take no
  label, and the engine's call log keeps no values.
- **Player bones.** Hit detection uses bones posed by ReGameDLL's own code, which reads private player state: pitch,
  yaw, gait sequence and gait yaw (`dlls/animation.cpp:983`). No Rust version exists. The design promised an `anim`
  block in the record and a read view of the store; the `Bones` trait has neither. Without this, S5.3 cannot produce
  a correct hitgroup.
- **Math.** Damage falloff uses `pow` (`dlls/cbase.cpp:1432`), and blending bones uses `acos`. `csrs-math` has
  neither.
- **No unsafe code at S5.6.** `csrs-pmove` still contains the unsafe C-callback world, so it has to be split out.

**Required correction C2.**

**N3. The rewind's inputs have no regression test.** Section 4.1. The code is correct today. S5.3 depends on it for
every moving-target comparison, and a later change could shift the rewind without any test failing. **Before S5.3.**

**N4. The rewind converts the client's whole frame history for every command.** `unlag.rs` `setup` decodes all 64
stored frames; C stops at the frame it needs. Mean frame time, optimized build, synthetic game, every client moving
and sending 100 commands/s [ran]:

| Clients | Rewind off | Rewind on | On, 16 frames converted |
|---|---|---|---|
| 8 | 0.59 ms | 1.04 ms | 0.54 ms |
| 16 | 1.55 ms | 3.05 ms | 1.52 ms |
| 32 | 4.37 ms | **10.4 ms** | 5.45 ms |

The last column is an experiment that confirms the cause, not a proposed fix; decoding on demand is. Bots cost nothing
here. **Before the 32-player run (E15).**

**N5. One connection can hold the listener in its read loop.** `ws.rs` `service` reads a socket until it is empty,
and collects the parsed frames before any limit applies. With 4-byte messages from one connection [ran]:

| Send rate | Longest poll | Memory |
|---|---|---|
| 12.5 MB/s (100 Mbit/s) | 3.0 ms | 3 MB |
| 50 MB/s | 27 ms | 13 MB |
| 100 MB/s requested | did not return in 3.2 s | 1.2 GB |
| Unlimited, first attempt | did not return | 13.8 GB before I stopped it |

While this lasts, the server runs no frames. Local trusted play is not affected. E5 limits datagrams per peer, which
acts after this loop and would not stop it. **Before any untrusted client:** limit the bytes read per connection per
poll, and add it to `docs/network-exposure.md`.

### Low

| # | Finding | When |
|---|---|---|
| N6 | The 64-peer limit is checked at accept only. With 63 peers and 64 pending upgrades, **127** were connected [ran] | Before exposure |
| N7 | A recording cut exactly between two events replays as complete: one of my nine cuts gave 4,747 of 8,517 frames with `truncated: false` [ran]. `play-replay.sh` neither builds nor checks the server binary [read]. Pins cover the reference recordings | When convenient |
| N8 | `("dll.Spawn", "r.st.*")` is justified for every `Spawn`, though only 12 of 55 remove their entity. Missing state on a live entity passes [ran] | Before S5.1's comparisons, if this tool is reused |
| N9 | `is_nav` panics on some non-ASCII names with no normal extension [ran]. Such names come from the operator's files, not clients | When convenient |
| N10 | P2 was approved but not done: the R1 test still applies 10 ms in debug builds. It passed here, and failed intermittently in the project's own runs [recorded] | Early in S5 |
| N11 | The smoke test discards the guard's message and reports "never got into the game" [ran] | When convenient |
| N12 | `wasm-check.sh` covers three crates by default, not the engine or the game interface. They do build today [ran] | Early in S5 |

### Open items from before

**PT phase 2.** The owner passed all 15 items by hand (D37) [recorded]. I did not repeat them. I verified the replay.

**Movement anomalies. They can proceed separately from S5.** My own pass over the 64,134 recorded packets [recomputed]:
- no command was refused;
- 506,612 rewinds were all put back exactly;
- the ten position jumps and the one fast packet all end exactly on a spawn point of the map.

So no server defect is shown in this data. The turning jumps arrive inside the client's own commands. The forward jump is **not
explained**, and one candidate is a prediction correction, which would involve the server. S5.1's exit check is ten
minutes "without a prediction error", so the prepared comparison against C should be done before S5.1 **closes**, not
before it starts.

**R2's community map. Not performed, and not essential for S5.** The probe map reaches both functions through the real
entities, 79 to 87 and 8 times per recording, with equal answers [recorded]; those comparisons pass here [ran]. S5
replaces the C++ entities anyway, so the round belongs to S5.5, where community maps are already the check.

---

## 7. Mandatory corrections before S5

Both are documents. Neither needs engine code.

**C1. Mark the mixed-world text in `docs/game-interface.md` (17.5 and 18.2) as superseded by D35.**
- *Consequence if left:* the document S5 is designed from states a binding requirement that contradicts the approved
  architecture, and points to a store chosen for that architecture.
- *Why now:* S5.1's first decisions are the store and how entities are owned. Undoing them later means rewriting the
  base of `csrs-rules`.

**C2. Add the missing work to `BUILD-PLAN.md` S5.**
- S5.1: the side-by-side harness, with labelled random draws, shown to fail on an injected difference.
- Before S5.3: the player bone setup with its state in the record and a read view for `Bones`; deterministic `pow` and
  `acos`; a rewind-age test (N3).
- S5.6: the unsafe part of `csrs-pmove` split off.
- *Consequence if left:* S5.1 can pass with no judge for what follows, and S5.3 finds its largest dependency only when
  hit detection is wrong.
- *Why now:* labels on random draws and animation state in the record affect how every rule is written. Adding them
  first is cheap; adding them after several weapons means revisiting each.

The work itself belongs to those milestones, not before S5.

---

## 8. Accepted or deferred limitations

| Limitation | Disposition |
|---|---|
| Hit equality is statistical; small differences would not show | Accepted; S5.3 |
| Hitgroups inferred from damage; no armoured enemy | Deferred to S5.3 |
| No jitter or packet loss | Deferred to S6 |
| R8 rates not shown equal | Accepted; S6 compares distributions |
| Community-map round (P3) | **Not performed**; deferred to S5.5 |
| Movement anomalies | Open; compare with C before S5.1 closes |
| Rewind cost, N4 | Deferred to E15 |
| Listener input, N5 and N6 | Deferred to exposure |
| Valgrind and the rewind | E11 predates R3. I ran the two-client combat test with lag compensation on: 5 contexts, all inside `cs_server.so` (`CHalfLifeMultiplay::Think`), no invalid access [ran]. Its players mostly stand still, so whether a player was actually moved there is not shown; leaks were not classified |
| Cloud actions O2 (cache purge), O3 (store access) | Owner. No cloud call was made in this review |

### Security and deployment boundaries

| Stage | Required |
|---|---|
| **Trusted local S5** | Nothing further. Keep the loopback default, operator-chosen maps and pinned meshes |
| **Before internet-facing use** | E1-E9, E11, E12 and E15, plus **N5 and N6**. E10 and E13 are done. E14 only if those files can come from strangers |
| **Before public source distribution** | Independent of the above: the content-based audit of history and artifacts (M10), the upstream licence audit (UA.6), and import tools instead of assets (`BUILD-PLAN.md` section 8) |

All existing deployment restrictions should stay. The asset store's URL-only access, the cached profile objects and the
release audit are real obligations, but S5 does not depend on them, so they should not delay it.

---

## 9. S5 architectural readiness

| Question | Assessment |
|---|---|
| Engine separate from game | **Ready.** The engine has no C types and no unsafe code, and never names a game [read] |
| Permanent against temporary | **Ready.** Legacy hooks sit in two modules with few call sites, and a native game is refused the re-entrant services [read] |
| Entity ownership and lifecycle | **Ready.** Handles carry serials, the engine reports frees, and the borrow rules prevent re-entry |
| Services for rounds, money, objectives, map entities | **Ready** [read] |
| Weapons | **Not yet.** Bones and math are missing (N2). Both are additions, not redesigns |
| Model data (sequences, events) | **Partial.** A game can read the file itself; the typed view in the design is not built |
| Bots | **Ready**, with a multi-bot test in S5.8 |
| Determinism | **Ready.** Equal hashes on three targets [ran] |
| Per-feature comparison with C | **Parts exist; the harness does not** (N2) |

**Expensive to fix later:** the entity store choice (C1), labelled draws and animation state (C2). Nothing else found
would be costly to change after S5 begins.

---

## 10. Final decision

**APPROVE WITH REQUIRED CORRECTIONS.**

- R1-R11 can close. R2 closes with its community-map round recorded as not performed.
- S5 may begin once **C1** and **C2** are written. Neither needs another review.
- N3 is due before S5.3, N4 before the 32-player run, and N5 and N6 before any untrusted client.

### What this review did not check

- No browser was run. Browser results and the PT phase 2 checks are the owner's and the project's evidence.
- The C servers were not run again. C results come from the recordings.
- `s3-replay.sh`, the fuzz targets and the other parts of `s4-replay.sh` were not run.
- Frame costs were measured on one machine with the synthetic game, not with ReGameDLL at 32 players.
- The flood was measured on loopback, against the listener alone.
- No cloud resource was read or changed.
