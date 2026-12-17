# STATUS (resume point)

Updated: 2026-12-17, session 36 (**S4 closed (D41); `s4/r` integrated into `stage/s4`; disk-usage audit next; S5 not begun**).
Work on branch `stage/s4` (fast-forwarded from `s4/r`). Nothing pushed; nothing deployed; no Cloudflare change.
**The matrix is `docs/s4r-remediation.md`**: every finding of the review, its correction, tests and evidence (E1-E20).

**D41 (2026-12-17, session 36): S4-R accepted and S4 closed.** The targeted review (`docs/s4r-independent-review.md`,
reviewed `d143759`) is committed as written. R1-R11 closed; R2's community-map round not performed, carried to S5.5.
C1 (`docs/game-interface.md` 17.5 and 18.2 superseded by D35) and C2 (`BUILD-PLAN.md` S5, "Prerequisites and scheduled
findings (D41)") are made; N5 and N6 are E16 and E17 in `docs/network-exposure.md`. No further premium review before S5.
- **Next, before S5:** the disk-usage and retention audit, `docs/disk-usage-and-retention-audit.md`. Analysis only:
  nothing is deleted, pruned or compacted until the owner approves. Then the owner reviews it; S5 starts only after that.
- **First in S5.1:** N7 (recording integrity) and N8 (comparison tool), then the side-by-side harness with labelled draws.

**D36 (2026-12-16):** P1 and P2 are approved; P3 stays outstanding; P4 is provisionally accepted, and direct comparison
of moving-target combat against C stays required. R9 is accepted; R8 stays open. **The interactive PT phase 2 session
is prepared:** `scripts/play-pt2.sh`, runbook `docs/playtest-pt2.md`. It waits for the owner.

**D37 (2026-12-16, session 34):** PT phase 2 was completed manually: all 15 items passed, in session
`20261216-020626-rust-local`. Outstanding: an intermittent movement anomaly, a forward teleport or a sudden speed-up
in turning about every one or two minutes. The recording shows single-command view jumps of 45 to 75 degrees from the
client's own commands. There is no sign of server timing, a burst or a rewind fault. ~~The likely cause is browser
pointer-lock spikes [inferred].~~ *(Withdrawn, D38: no attribution without comparative evidence.)* The teleport is not visible to the server. See `docs/pt2-movement-anomaly.md`. Tools:
the move log, the capture move log, `e2e/s4r/browser-diag.js`, and `play-pt2.sh` with `SERVER=c`, `UNLAG` and
`CAPTURE=1`. The C and lag-compensation comparison sessions wait for the owner.
- **R3 (E16):** three C/Rust moving-target pairs, plus one with `sv_unlag 0`: the same shots, hits, damage and
  headshots, within C's own variation. The session does not discriminate the rewind (C counts the same without it),
  so closing R3 on E12 plus E16 is the owner's decision.
- **R8 (E15):** the rewind hypothesis is refuted (C with `sv_unlag 0` still sends 255; Rust with R3 still 4 or 11).
  The first difference: C's victim keeps the spawn yaw for two updates after the spawn, Rust's for one or none. The
  head-aim hits still differ, because hitboxes use the blended pose. Open; next step, a trace of `fixangle` and
  `angles` around the spawn on both servers.
- R1's local-only default had broken `e2e/s4/combat.sh`, `rounds.sh` and `library-probe.sh`; they now pass
  `--listen 0.0.0.0:27016`.
- **The final S4-R report: `docs/s4r-final-report.md`.**

**D38 (2026-12-16, session 35):** the PT phase 2 sign-off is accepted. R3 stays open. Latency in the capture proxy and an
interpolating test client are approved. R8 tracing goes ahead. The browser comparison sessions are to be prepared.
- **R3 (E17):** 16 runs, C and Rust, round trips 0, 50, 100 and 200 ms, `sv_unlag` 1 and 0, 63 to 146 shots at a
  strafing teammate per case. Rust's hit rate is within C's in every case. Turning the rewind off lowers it by 0.60
  to 0.73 on both (the negative control). Damage per hit is 12.80 against 12.73; hitgroups do not differ
  significantly. Every Rust put-back is bit-exact (19,124). Proposal: close on E12 and E17 (owner).
- **R8 (E18):** the first divergent update is the victim's first command after the round-restart spawn. C still has
  `fixangle` set (its frame comes one server frame later); Rust has already written the frame. Cause: C writes a
  client's frame to the WebSocket at the next frame's packet read, Rust at once. With the probe's commands following
  the frames, this shifts the round restart by a frame. Options (a) match C's deferred write, (b) departure, or
  (c) test with `TCP_NODELAY` first: the owner's decision.
- **Fixed:** the probe answers WebSocket pings (the C listener closed sessions at 310 s); the e2e proxy binary is
  really built. **Smoke:** `e2e/s4r/docker-net-smoke.sh` in `scripts/test-all.sh` step 3 (E19).
- **Movement anomaly:** turning acceleration and forward displacement are separated; no cause attributed without
  the comparison sessions (`docs/pt2-movement-anomaly.md`). F8 and F9 marks in the browser probe. The three sessions
  wait for the owner (`docs/playtest-pt2.md`).

**D39 (2026-12-16, session 35):** R3 is complete. The oracle, the statistical comparisons, the negative controls and
the exact restoration checks replace the shot-for-shot criterion. Its limits go into S5.3 and S6. R8: option (c) first.
- **R8 (E20):** 33 head-aim runs (C, Rust and an experimental C-like deferred-write Rust, each with Nagle-held and
  `TCP_NODELAY` probes) and 6 browser sessions.
  - With `TCP_NODELAY` probes, both servers give `fixangle` 1 after the restart in 5 of 8 runs, and identical head hits.
  - With the browser, both outcomes occur on both servers (3 of 9 on C, 3 of 6 on Rust).
  - The same pose path gives the same head hitbox.
  - The M3 difference needs the probe's Nagle buffering plus C's deferred write; Rust's deferred mode reproduces it.
  - Proposal: keep immediate writes, departure D7, a phase-robust head-aim test, close R8. Open for the owner.

**D40 (2026-12-17, session 35):** R8 is closed on E20.
- **Transmission:** immediate transmission is permanent. It is departure D7 (matrix section 4), with its latency
  (pong median 1.2 against C's 6.5 ms) and its timing-dependent difference from C.
- **Removed:** `CSRS_EXPERIMENT_DEFER_SEND` (`9be95df`). Its code stays in `0569f15` and its results in E20.
- **Head-aim:** probes use `TCP_NODELAY` by default; repeated runs come from `e2e/s4r/r8-matrix.sh`. The bone and
  timing diagnostics stay.
- **Sample sizes:** documented, with no equivalence claimed.
- **Movement anomaly:** stays a separate investigation.
- **For the targeted review:** `docs/s4r-final-report.md` section 5 has the implementation commit (`9be95df`), the
  code areas by finding and the outstanding-items inventory. Final suite: `scripts/test-all.sh` exit 0 on `9be95df` (491 executed and passed, 5 skipped for missing inputs, 0 failed; i686 library 90 passed; Docker smoke 7 clients, 0 failures); Clippy clean.

Session 33 (S4-R, D35):
- **Done:** R1, R4-R7, R10, A1-A5. R9 and R11 are done, pending your check.
- **Partial:** R2 (P3: the community-map round needs a map from you) and R3 (P4: the oracle plus the synthetic end-to-end
  test take the place of the live per-shot comparison until a replay harness exists).
- **Open:** R8, blocked by the host memory guard (free commit under 8,000 MB at two attempts; not overridden). The
  tools are committed and checked on the existing captures. The four Rust sessions and the C `sv_unlag 0` sessions
  remain.
- **Proposed departures, for your decision:** P1 (32 clients, the protocol maximum, not 64), P2 (the 10 ms frame bound
  measured on the optimized build), P3, P4 (matrix section 6).
- **Departures from inherited C bugs (D1-D6):** each is written down with its reason.
- **R9 result:** a mixed world fails earlier than the review predicted. A solid native entity crashes ReGameDLL; a
  non-solid one is never damaged and hides later entities from the blast. The bot-command contract is in place
  (`docs/bot-commands.md`).
- **The full suite** (`GAME_DATA=… scripts/test-all.sh`, after R9 and the R8 tools): exit 0.
  - Workspace: 486 executed and passed, 5 skipped for missing inputs, 0 failed, 2 ignored.
  - Inputs required: 9 passed, among them the unlag oracle, 0 skipped.
  - `gamedll-m1`: 89 test-binary runs passed, 0 failed.
  - `scripts/clippy.sh`: clean.
- **Still yours (O1):** the PT phase 2 manual sign-off, browser play against bots, radio playback, blood effects and
  session replay.

S4 before S4-R (kept for the record):
**S4 open (D20, D21, D23, D26-D32): waiting for the independent completion review and the final PT phase 2 session.**
Work on branch `s4/task-6e` (from `stage/s4` at `8e498f8`; **not integrated into `stage/s4`, by D32**).

Session 32, after D33 (`docs/s4-results.md`, task 9; `docs/s4-exit-report.md`):
- **Resources** (9-1): Condition Zero is not installed in either Steam library. The files come from the pinned upstream
  archives, and all 610 match the pinned hashes. They are kept in private profile folders and are not in Git.
  Navigation meshes were generated on the reference server and pinned (`refs/upstream/nav-meshes.tsv`). The upstream
  loader fix is pinned in `regamedll-extra.lock`; its patch is kept privately.
- **zBot and the improved hostages against C** (9-2, 9-3): four C sessions (`dust2-1`, `dust2-2`, `office-hostages-1`,
  `office-bots-1`). Each is replayed call for call, with every fact both logs record compared, and all four are equal.
  The sessions include navigation, purchases, combat, radio, bomb plants and defusals, and hostages rescued by bots.
  Fixed on the way: ~~the usercmd's padding bytes~~ *(corrected, S4-R R11/R5, review M1: only the logged copy was
  fixed then; the buffer given to the game since S4-R R5)*; dropping fake clients at deactivation; the find services starting at
  slot 1, with the sphere search requiring spawned clients; `server.cfg` and the per-map configuration files run from
  the engine's command buffer (9-4).
- **Players against bots over the network** (9-7): headless players and two bots on the Rust server. The bots killed,
  planted and won rounds. The replay has 0 differing steps. **The browser session was refused twice by the host
  memory guard; the guard was not overridden.** The command is in the exit report.
- **The profile manifest** (9-6): built, staged with shared objects, and served locally. ~~**Nothing uploaded.**~~ *Corrected (S4-R R11, review M11):* true when written; later the Condition Zero profile was uploaded to R2 and, because access to the store is not authenticated, deleted again (608 objects and its manifest; D34).
- **Waiting on you:** the independent review of `docs/s4-exit-report.md`; approval of any R2 upload of the bot and
  hostage files; the browser session with bots when the host has the memory; the manual PT phase 2 session (now
  possible with bots: the exit report, section 6).

Session 31, after D32 (`docs/s4-results.md` 6e-13 to 6e-15):
- **Radio-fix manifest on R2** (6e-13): `m/20261215T052114Z.json` and the pointer uploaded (no new objects: all 4,887
  were already there, sizes and ETags checked). Through the asset host, 719 objects of base, global and `de_dust2`
  answer 200 with the right SHA-256. The previous pointer is backed up (`private/backups/r2-latest.json.before-20261215T052114Z`),
  and the previous manifest is still served.
- **zBot and the CZ hostage AI audited** (6e-14, `docs/zbot-audit.md`): zBot is in the reference `cs_server.so`
  (`BUILD_BOTS` is YaPB's). The bundled code is upstream `2195b47` without the hardened nav loader `2b31a76`. The two
  upstream archives are pinned (`refs/upstream/`), complete for the code, and absent from the private data. Neither
  has navigation meshes. **Your decision:** the source of these Condition Zero files (audit section 7). Test profiles
  are in `configs/` (the reference is unchanged); `configs/zbot` works on the reference. S4 task 9 and the S5
  roadmap items are in `BUILD-PLAN.md`.
- **Final PT phase 2 session prepared** (6e-15): `docs/playtest-pt2.md`, `scripts/play-probe.sh`.
- **Waiting on you:** the independent completion review; the final PT phase 2 session (`docs/playtest-pt2.md`); the
  source of the Condition Zero files and the go-ahead for task 9; later, integrating `s4/task-6e` into `stage/s4`.

Session 31 (your M3 acceptance, D31; `docs/s4-results.md` 6e):
- **M3 accepted and integrated** (6e-1): `stage/s4` fast-forwarded from `5a50f66` to `8e498f8` (ancestry checked, the 12
  commits unchanged).
- **R2** (6e-2): the bucket already held all 4,887 objects of `m/20261214T015458Z.json` (sizes and ETag MD5s equal to
  the staged objects, whose SHA-256s equal the manifest); manifest uploaded, then the pointer; the base and `de_dust2`
  sets (239 objects) checked through the asset host by SHA-256. The previous pointer is kept for rollback.
- **Radio** (6e-3): the Rust server's radio traffic equals C's (one `SendAudio` per call, no stop, no duplicate, the
  same sounds and channels). Measured in a headless browser's audio output: delivered radio clips play whole on both
  servers; 36 of the 42 radio files were not in the delivered sets, so most calls were silent on both. Fixed by a rule
  (`cstrike/sound/radio/*.wav`); staged locally as `m/20261215T052114Z.json`. A cut-short voice was not reproduced.
- **Defusing** (6e-4): `tests/objectives.rs` has a fourth round, a defusal without a kit (10 s) after one with a kit
  (5 s); both fills pass.
- **Level changes with players** (6e-5): `ChangeLevel`, `IsMapValid`, `Info_RemoveKey`, `Cvar_DirectSet`; the queued
  change, the `reconnect` twice, `Netchan_Clear`. In process (`tests/map_change.rs`: the time limit, a map cycle, both
  clients on the next map) and over the network against C (`stufftext.sh mapchange`: the same cycle, the same
  stufftexts and sign-on messages). Found on the way: eight engine variables the game reads by name were unregistered
  (`mapcyclefile`, `motdfile`, `violence_*` among them: hits drew no blood), and the map's `cd loop` was never sent.
- **Hostages** (6e-6): `csrs-fs-stdio`, the `filesystem_stdio.so` the game opens (its `FileExists` answered from the
  engine's files), `TraceMonsterHull`, `GetApproxWavePlayLen`. `tests/hostages.rs` on cs_office: a hostage used,
  following, rescued, and another killed; `stufftext.sh office` against C. Found unreachable on the stock data: the
  Condition Zero hostages (their models are absent), `MoveToOrigin`, and the four map-entity slots (no stock map has
  the entities). ReGameDLL's bots need `bot_enable`, a console command, a bot profile and navigation files the data
  lacks; slots 103/104 left fail-stop (the engine's fake clients exist since 6a) and written up.
- **Head aim by facing** (6e-7): in process (`tests/head_aim.rs`), a line 24 units above the origin hits the head only
  at some facings, in both the pistol and the rifle pose; the 6d-6 misses are where the duel aims. 6d-5's head hits
  were on a pistol-pose victim (corrected). Against C: 6e-10.
- **Coverage table** (6e-8, task 8): `docs/s4-coverage.md`, generated from the suite's slot tables
  (`scripts/coverage.py`): 105 of 159 implemented, 89 called by the suite, the 54 fail-stop slots each with what
  reaches it; none reached by the suite.
- **Head aim against C** (6e-10): run on both servers (9,078 MB free). The differences follow the victim's gait state
  (ReGameDLL's `StudioEstimateGait`, sent as `blending[0]`), not the hitbox code. The gait states part at the first
  command after the round-restart respawn and stay apart (the game's dead zone). This is timing-sensitive on both
  engines: C under the spy gives Rust's results. The trigger was not found. Open S4 compatibility item: a standing
  player's upper-body twist after a respawn can differ from C. New: `csrs-server --trace`, `combat.sh SPY=1`, and the
  probe keeps its view when it has no target.
- **M4** (6e-11): 12 min 22 s of walking, turning and jumping in the unmodified browser on the Rust server with the
  recorder on (`cl_showerror 1`): no prediction error besides the three `--nudge` controls, all detected; teleports
  only at spawns and the two round respawns; S3's verifiers report no mismatch. (`s6e-m4-1` did not count: the
  cvars were missing.)
- **Closing replay** (6e-12, task 8): `scripts/s4-replay.sh`: the world queries (483,034), the movement corpus through
  the adapter (21,346 calls, 21,337 chained), the map-load shape, follow relinks, S3's replay, the M1 suite and the
  session recording, all as recorded.
- **PT phase 2 tooling** (6e-9): `csrs-server --record/--replay/--metrics/--console`; `csrs-host::record` (the inputs
  and a per-step digest of the output); run-time trace filters and marks from the console; CPU, memory, frame and
  traffic figures per second; `scripts/play-report.py`. The `SERVER=rust` play script records every session and writes
  the report at the end. `e2e/s4/replay.sh`: a 75 s session with two probes on de_dust2 (rounds ending by time, the
  next starting) replays to the same output at every step (8,517 frames); a replay with another seed differs. The
  manual two-player round of the *Done when* is yours to play.

- *(Superseded by D32, above.)* At the completion report: the exit criteria against 6e-11/6e-12/6e-8; the accepted
  deviations (`unsafe` also in `csrs-fs-stdio`, game-interface.md 17.4; the open gait divergence, 6e-10; the
  movement clock, D23); the radio-fix manifest (uploaded since, 6e-13); a manual `SERVER=rust` round for PT phase 2.

Session 30 (your second playtest report; `docs/s4-results.md` 6d-21 to 6d-27):
- **The stop** (6d-21): all three sessions ended at `pfnTraceHull`, exit 134, 10 to 20 s after spawning (session 3
  after planting). A knife swing that hits nothing traces a hull (`wpn_knife.cpp:280-296`, `:492`). A missing engine
  function, not a regression: it was an out-parameter stub since M1 and no test swung at the air.
- **`pfnTraceHull`** (6d-22) as C (`pHit` null on a miss). `tests/melee.rs`: swings at the sky, a knife hit, a plant
  then swings, the explosion breaking site B's crates and the next round restoring them. Over the network
  (`stufftext.sh knife`): Rust stopped before, runs after, as C.
- **Audit** (6d-23): every missing slot against the library's call sites; none reachable on de_dust2 with default
  cvars (limits, map changes, bots, hostages and some map entities stay out).
- **Assets** (6d-24): both servers send the same resource list; the missing files were client-side ones the A0.7
  base set never saw. A source scan found them as classes (buy-menu and class images, menu sounds, sprite lists,
  client-played sounds and sprites); `crates/csrs-assets/rules/client-base.txt` lists them with their source lines,
  and `csrs-assets base` takes patterns. Staged locally; checked in a headless browser (art shown, sounds read; zip and
  staged read the same files). R2 not updated.
- **Diagnostics** (6d-25): per-run `private/play-logs/` (server log streamed, exit state kept before removal, asset
  requests); the monitor follows each new server; `scripts/play-browser.sh` keeps the browser console.
- **Waiting on you:** the third playtest (6d-26); the R2 upload of the new manifest if you want `r2` delivery fixed;
  then the M3 decision.

Session 29 (your playtest report; `docs/s4-results.md` 6d-13 to 6d-18):
- **The stop** (6d-13): `BuyZoneIcon_Clear` sends `slot10` with `CLIENT_COMMAND` when the buy signal drops (leaving
  the buy zone, dying) while the server has the buy menu open (`buy`). Exit 139 is the fail-stop's `abort()` under
  PID 1 (the self-sent SIGABRT is ignored, glibc then faults); with `--init` it is 134. Not a memory error.
- **`pfnClientCommand`** (6d-14) as `sv_game.c:2345-2375`: active server, a client's edict, no fake clients,
  256-byte `vsnprintf`, `SV_IsValidCmd`, reliable `svc_stufftext`, C's two console errors. i386 variadic entry point
  as `AlertMessage`'s. The client keeps its own stuffed-command filter.
- **Against C** (6d-15, `e2e/s4/stufftext.sh`): the same commands in every scenario (death: two `slot10` on both;
  walking and surviving a round's expiry alone: none). Regression test `tests/playtest.rs` (expiry, leaving the zone,
  death). The automated tests had never opened the buy menu (they bought with item commands).
- **Bomb and grenades** (6d-16, `tests/objectives.rs`): plant, explosion, defusal with a kit, HE, flashbang, smoke.
  The first run stopped at **`pfnPointContents`**, which the first manual bomb plant would also have hit; implemented
  (the engine's `SV_PointContents`, failures now recorded). Unimplemented slots still reachable, none on de_dust2 with
  default cvars: `mp_timelimit` (`pfnCvar_DirectSet`), map changes, `fov`, bots, hostage maps.
- **Browser** (6d-17): the two library-loading errors appear with C too, at client startup (listen-server library,
  `vgui_support`); harmless. Missing menu hover sounds: `sound/common/launch_*.wav` are in no download set of the
  staged manifest, so `local`/`r2` delivery never fetches them (cause inferred; `zip` mode decides it).
- **Tooling** (6d-18): `play-local.sh` (Rust) runs under `--init` and with `mp_logdetail 3`; the monitor adds ERROR,
  HIT, OBJ, RES (CPU, memory, host memory) and MARK; `scripts/play-mark.sh "note"` marks an anomaly with a log
  snapshot.
- **Waiting on you:** initial manual playtesting (instructions in the session's final message); then the M3 decision.
  Outstanding S4 requirements recorded in `BUILD-PLAN.md` (hostage animation, the pistol-pose headshot, coverage).

Session 28 (D30; `docs/s4-results.md` 6d):
- **`pfnTraceTexture`** (6d-1): the texture name of the brush face a shot crosses, as `SV_TraceTexture`; tested on
  de_dust2 (`-0sand`).
- **The game's bone setup** (6d-2): `Server_GetBlendingInterface` and the four `server_studio_api_t` callbacks as C;
  hitbox traces now use the game's animated bones. Animation files (`Mod_LoadCacheFile`, only `hostage.mdl` needs
  them) fail stop. Unit tests drive the FFI path under Miri with a fake library.
- **World errors stop the server** in `--game library` (6d-3), so a failed trace is never a silent miss.
- **Kills in process** (6d-4): three body hits, then one headshot (DeathMsg headshot 1, extended fields as ReGameDLL).
- **Combat over the network, Rust against C** (6d-5): money, hits (8 × 13, 3 × 43), deaths, friendly-fire messages,
  round end and event delivery identical; verifiers clean.
- **M3** (6d-7): `e2e/s4/browser-duel.sh`, two browsers at 4000 MB each with their watchdogs; the server arranges
  each duel (`csrs-server --duel`: placement and view only, the game is not told). Ten kills, alternately each
  browser's, ten round ends, verifiers clean, no page errors. Repeated with prediction recording.
- **Weapon prediction** (6d-8, 6d-9): `weapon_data` discrete fields identical to C's; a shot-count difference traced
  to the client's command msec (`e2e/s4/shots-check.py` predicts every press of five runs). Prediction corrections
  in the browsers only at a death, as on C (reference runs on both servers).
- **Found and explained, not engine faults:** a head aim that missed a pistol-pose victim (inferred geometry; head
  hits register elsewhere); the bomb given by join order; hits that differ between runs (spread seeded by command
  sequence numbers, C differs from itself too).
- **Playtesting** (6d-10): `SERVER=rust scripts/play-local.sh local`, and `scripts/play-monitor.sh` in a second
  terminal (fail-stops, panics, frame gaps, kills, rounds, players). Smoke-tested; playing in a real browser is yours.
- **Waiting on you:** the M3 decision; a manual playtest if you want one before it.

Session 27 (D29; `docs/s4-results.md` 6c-17):
- **Events and engine messages:** `pfnPlaybackEvent` (precache, flags, invoker, fat PAS, recipients, reliable path,
  64-slot queue, the 31-event limit, packet indexes) and every engine message up to `svc_lastmsg`, tested against
  the decoded client stream.
- **`kill` client command (beyond the approval; for review):** `SV_Kill_f`'s refusals and `pfnClientKill`, needed
  for a round ending by elimination.
- **Rounds against C (three probes, 190 s):** the same messages per round, including the decal reset event and room
  type at each restart; verifiers clean; snapshots all explained. **Firing stops the Rust server
  (`pfnTraceTexture`, M3).**
- **Browser across round transitions:** both servers restart every 65 s; prediction teleports line up with the
  respawns, no prediction error on Rust.
- **Browser memory growth:** 14-29 MB/s in the browser's main process from the spawn, with C and Rust alike; not
  input, console, polling, proxy, flooding protection, viewport, sound or verbose diagnostics; 8000 MB only delays
  it. Cause narrowed, not found (`docs/headless-browser-memory.md`).
- **Harness:** `e2e/lib/guard.sh` (host sampler fails closed, robust cleanup) and `e2e/lib/session-watch.sh`
  (external deadline, stall and progress watchdog with evidence), tested on frozen containers.
- **Inventory tool:** command copies keyed by connection; positive baseline offsets reconstructed. The open spawn
  command case also appears with C: client behaviour.
- **Waiting on you:** the M2 decision; the `kill` addition; whether to pursue the browser growth further.

Session 26 (you accepted part 3 and the encoder clearing, and asked for the items below; `docs/s4-results.md` 6c-15):
- **Proxy test failure: cause found, fixed in the test, assertions unchanged.** The capture's header reaches disk
  only with the writer thread's first batch, so a test that polled before that thread ran read an empty file and
  panicked. Reproduced every time by delaying the writer (temporary); the test now waits on an unreadable file, then
  reads it strictly as before.
- **Performance regression checks, each shown to fail without its fix:**
  - model caching: 8,867 reads for 2 models with the cache disabled;
  - cvar sync: there was only an engine-side test before (my part-3 report overstated this). Now `client_net`
    asserts that every sync has a cause: 8 syncs for 147,170 calls; with the early return removed, 84,640 against a
    bound of 351.
- **The re-encode discrepancies, investigated (your second request; 6c-16):** all explained but one command case, and
  nothing was normalised away.
  - New tools: a JSON inventory (`verify_capture --inventory`) and the server's own unquantised frames
    (`csrs-server --frame-dump`, `--server-frames`).
  - **Entity frames:** all cases, in 9 captures (C included), are redundant float fields of the local player that the
    sender sent because the raw bits changed while the wire value did not. This is C's own rule (`net_encode.c`).
    - Where the server's values were recorded, all 435 such fields moved by less than one wire step.
    - No lost information, no wrong reference or baseline (11,516 references agree).
    - All 8,850,108 field checks over 12,631 frames decode to the quantised authoritative value.
  - **Commands:** one command per browser session, right after the spawn, re-sends yaw with an unchanged wire value.
    Every copy decodes identically.
    - In 5 of 7 sessions the cause is the client's own angle handling: the engine stores the spawn yaw in
      (-180°, 180°], and the client DLL's `anglemod` moves it to [0°, 360°). Mechanism verified, instance inferred.
    - In 2 sessions (yaw +85.6°) that cannot apply, and the cause is open.
  - **Prediction:** no effect, by analysis, and measured with positive controls (`--nudge`). All three controls were
    detected, with 0 other corrections over about 7,700 frames of walking.
  - **Byte-level parity** with C: the same encoding rule and the same discrepancy class in C's and Rust's captures;
    frames are not compared byte for byte across sessions. **Semantic parity:** shown above.
- **Found along the way, not fixed:**
  - **the server stops at the end of a round:** ReGameDLL calls `pfnPlaybackEvent`, unimplemented, and unsupported
    functions stop the process by design (reproduced with the probe);
  - **`svc_roomtype` is dropped** (room acoustics only);
  - **long headless-browser sessions starve and twice closed the page** (inferred: renderer memory).
- **Browser script library mode** (`GAME=library` in `e2e/s4/browser.sh`): the i686 library server, the join by
  the team and class menus' number keys, the three verifiers after the run. Synth mode rerun unchanged.
- **ReGameDLL browser join:** host free commit 18,566 to 19,650 MB before the runs, guard kept and checked.
  - The first run failed to join. Console commands cannot reach the server while the team menu is up: a harness
    error, recorded.
  - The second run, `s6c-lib-browser2`, passes. The player spawns at a counter-terrorist start and walks, the HUD is
    as in C, and netchan, messages (strict) and sign-on (map CRC equal) all report "mismatches: none".
- **Next action:** your review of M2. Its check is met; I recommend not marking it complete until a round can end,
  that is, until `pfnPlaybackEvent` is implemented. Open items:
  - `pfnPlaybackEvent`, then `svc_roomtype` through `MessageBegin` as C allows;
  - the open spawn-yaw command (watch the client's raw view angles);
  - a C browser capture for a message-by-message browser sign-on comparison;
  - then M3 and PT, which need approval.

Session 25 (you accepted 6b-R, approved its integration and task 6c with carried criteria (D27), and asked for the
blocked browser join first; details in `docs/s4-results.md` 6c):
- **Integration:** the untracked copy of the review was byte-identical to the committed one (same blob, same
  SHA-256); moved to a gitignored backup under `private/`; `stage/s4` fast-forwarded to `4be0b05`.
- **Memory after the host reboot (16 GB WSL2):** VM 15,312 MB available of 16,380 MB; Windows free commit 23,034 MB
  of 32,934 MB. Guard kept at 8,000 MB.
- **Browser join rerun (`s6c-pre-join`), passing:** playable at 9.5 s, 591 assets, 2,146 units walked, netchan and
  message verifiers "mismatches: none"; equal to the pre-6b run within timing. **No 6b/6b-R regression.**
- **Found (pre-existing since 5c, not a regression):** the S3 sign-on verifier fails on S4 browser captures (the
  `info` query unanswered, the challenge's bandwidth-test flag, then a cascade). Same eight lines on the pre-6b
  capture. Needed for M2, so it is a 6c item.
- **Task 6c, first part (`docs/s4-results.md` 6c-1 to 6c-5), all verified by runs:**
  - nine engine slots implemented from the C source (`TraceLine`, `ModelFrames`, `FindEntityByString`,
    `GetModelPtr`, `StaticDecal`, `VecToYaw`, `EmitAmbientSound`, `DropToFloor`, `FindClientInPVS`): **71 of 159**;
    native services where engine state is touched; two engine fixes found by the comparison (a sprite's box at
    `SetModel`; `GetGameDescription` only while `hostname` is empty);
  - **level changes against C:** a new C recording (`changelevel` through five distinct maps and back to two);
    `Engine::change_level` in C's order; `tests/level_changes.rs` replays the reference's frames and compares every
    load and frame run: **42,248/42,248 calls, 113,622/113,622 facts**, under both malloc fills;
  - **random draws:** never compared before; they differed because C seeds from the clock. Seeds recovered with
    `rng_oracle` (`seed.txt` beside each log); now every draw matches C;
  - **the 66 pairs:** compared, compared through the main argument or answer, one documented normalisation (Xash's
    cvar bookkeeping bits), or on an enforced list of written exclusions. M1 now 16,075/16,075 facts over 78 pairs;
  - **retention bounded** over the seven loads (asserted by the test): private blocks and files all returned; the
    arena grows only past the largest map; a map loaded again allocates nothing; one studio block per model.
  - **first M2 item, the handshake (6c-6):** the engine now answers `info` as `SV_Info` does and offers and runs
    the bandwidth test as C does (it never offered it before): the two root mismatches of the sign-on verifier.
    Tested in `csrs-game-synth/tests/net.rs`; the browser capture that shows whether the rest of the cascade clears
    is still to run.
- **Checks (6c-7):** `scripts/gamedll-m1.sh` (M1, two maps, level changes; both fills), workspace tests (431
  passed), Clippy, wasm check, three targets equal and identical to `e1786bf`, hygiene, Miri, Valgrind.
- **Task 6c, second part (`docs/s4-results.md` 6c-8, 6c-9), all verified by runs:**
  - the library's client callbacks (`ClientConnect`, `ClientPutInServer`, `ClientCommand` with its tokens,
    `ClientUserInfoChanged`, `ClientDisconnect`, `InconsistentFile`; per command `CmdStart`, `PlayerPreThink`,
    `PM_Move`, `PlayerPostThink`, `CmdEnd`);
  - `PM_Move` through `playermove_t` trampolines into the engine's own movement world;
  - eighteen more engine slots from the C source: **89 of 159**;
  - two engine fixes: `sv.current_client` for `SND_FILTER_CLIENT` sounds, and `Info_SetValueForStarKey`'s copy
    rules (part 1's duplicate helper removed);
  - **`tests/client_move.rs`:** a client joins `de_dust2`, picks a team and class, spawns, and moves. Over 1,050
    commands the library's `PM_Move` and the Rust port give **0 differences with the SSE2 build** (D14's strict
    reference). The x87 build gives 162, its documented rounding, reported as a diagnostic.
- **Task 6c, third part (`docs/s4-results.md` 6c-10 to 6c-14), all verified by runs:**
  - **the snapshot callbacks** (`CreateBaseline`, `SetupVisibility` with `SetFatPVS`/`SetFatPAS`, `AddToFullPack`
    with `CheckVisibility`, `UpdateClientData`, `GetWeaponData`) on the network events, with only the engine's
    read-only query lent; `GetCurrentPlayer`, `ModelIndex`: **94 of 159** slots. `tests/client_net.rs`: S3's client
    joins, picks a team, walks; every frame applied, every entity at the server's origin within the wire's step;
  - **a walking frame took 16.5 ms, now 0.13 ms:** `GetModelPtr` read the model file at every call (a 6c-1 defect),
    and the cvar mirrors were copied before every call into the library; both fixed, with a regression check;
  - **`csrs-server --game library`** and `e2e/s4/library-probe.sh` (WebSocket, through the capture proxy, `SERVER=c`
    for the same session against C). **All three S3 verifiers pass with no mismatches**, on the Rust and the C
    capture, after three probe fixes that make it behave like the real client (the bandwidth test on, an immediate
    resend after it, the consistency answer as fragments);
  - **found against C: this Xash tree never runs the game's delta encoders during play.** `SV_SpawnServer` calls
    `Delta_Init` again and clears what `RegisterEncoders` linked at load. Measured (C frames re-encode with no
    encoder: 16 of 950 differ, with ReGameDLL's 506). **The engine now does the same** (for your review: parity
    with C; reversible, the port stays);
  - `svs.serverinfo` is one info string as in C, so ReGameDLL's `pmove` key reaches `fullserverinfo`;
  - **the sign-on equals C's** message for message, **baselines included** (every entity, every field); the one
    difference is `RoundTime`, the round clock at join (timing). Frames during play are not compared one by one
    (wall-clock driven); every frame is checked strictly on both sides instead.
- **Checks (6c-14):** `gamedll-m1.sh` (now with `client_net`), 436 workspace tests (one race-like failure of
  `csrs-capture`'s proxy test under load, then 3/3 and a clean full rerun; recorded), Clippy, wasm check, three
  targets equal and identical to `2f63129`, hygiene, Miri (x86-64 and i686, both models), Valgrind (`client_net`:
  only the library's 5 known contexts; 28 retained blocks, none per frame).
- **Browser join with ReGameDLL still blocked:** Windows free commit 2,409 MB against the 8,000 MB guard (VM 15,106
  MB available). Not forced. Freeing it (`wsl --shutdown`, or dropping the VM's page cache as root) is your call.
- **Next action:** this is the 6c review checkpoint (M2). Open for review: the encoder unlink (6c-13). Left for M2:
  the browser join with ReGameDLL once host memory allows (needs the browser script's library mode, which mirrors
  `library-probe.sh`), and the browser capture through the sign-on verifier.

Session 24 (you accepted the 6b review, D24 with modifications, UA/D25, and asked for task 6b-R; details in
`docs/s4-results.md` 6b-R, the design in `docs/game-interface.md` section 20):
- **Committed first:** UA in `BUILD-PLAN.md` (`2323c10`), the review unchanged (`b5c90d4`), the decisions D24-D26
  (`b456deb`), the 6b-R design before code (`da147ff`).
- **Remediation, all confirmed by tests or runs** (matrix in 6b-R-1): jointly owned C memory with process lifetime
  under a real library (C1); records cover `entvars_t` only (C2); one hosting per process (C3); a narrow public API
  with `unsafe trait GameLibrary` (H1); the context lent down to nested `OnFreeEntPrivateData` and `SetAbsBox`
  through `csrs_game::LegacyHooks` (H2, M7); a growable, reused string arena, lossless bytes, foreign strings (H3,
  M6, D24); fail-stop stubs (M1); panic poisoning and re-raise (M2); fact comparison against the reference (M3);
  the synthetic scenario on both stores (M5).
- **Real library:** M1 6,271/6,271 calls and **3,160/3,160 facts**; `de_dust2` loaded three times in one hosting
  with no arena growth after the first load, under both fills. A distinct second map stops at unimplemented engine
  slots (`TraceLine`, `ModelFrames`, `FindEntityByString`, `GetModelPtr`): carried to 6c.
- **Valgrind** (real library): every error context is in `cs_server.so` (the uninitialized game-rules members
  behind `ForceCam`); none in the adapter or engine. **Miri:** Stacked and Tree Borrows, strict provenance, clean
  on x86-64 and on **i686**.
- **Found and fixed in the engine:** the state hash used string handles for most string fields (M5); the game's
  time at the pre-map `ResetGlobalState`/`GetGameDescription` was 1 instead of 0 (M3).
- **Checks:** workspace tests, Clippy, wasm check, three targets equal, hygiene. **Not run:** the browser join (host
  free commit 2,620 MB, guard 8,000 MB).
- **Next action: your 6b-R review.** Then 6c, which does not start without approval. `stage/s4` integration: see
  `docs/s4-results.md` 6b-R-6.

Session 23 (you accepted 6a and the S4-CF preliminary results (D23), asked for 6b up to the review stop; details in
`docs/s4-results.md` 6b-1 to 6b-7):
- **`csrs-gamedll`** hosts the real `cs_server.so` (i686) under the Rust engine: `CEdictStore` (C-layout edicts in
  one allocation, `UnsafeCell` records, region checks by address), the string arena in the store (**D24, proposed**),
  C-visible memory for private data, lent files and the library's own segments, `dlopen`/`dlsym`, the census-ordered
  `enginefuncs_t` (62 of 159 implemented, 97 reporting stubs), `catch_unwind` trampolines, nested `SetAbsBox` and
  `OnFreeEntPrivateData` with the context withdrawn, `GameShutdown`.
- **M1 passes** (`tests/map_load.rs`): `de_dust2` loads with 6,271 of 6,271 calls equal to the C reference in order
  and depth through `ServerActivate` and the settle frames; edicts 893/893, arguments 5,955/5,955, answers 817/817;
  clean teardown (89 private blocks freed through the game). Two named differences: C's doubled `ResetGlobalState`,
  and a `ForceCam` message that depends on ReGameDLL reading uninitialized members.
- **Boundary under Miri** (`tests/boundary.rs`, a C-shaped stand-in through the real engine): clean in all four
  modes (Stacked and Tree Borrows, each with and without strict provenance); `experiments/miri/run.sh` now runs it.
  Found: `run.sh` failed under Tree Borrows because that model accepts the kept 5a case; it is now required only
  under Stacked Borrows.
- **Found:** four engine cvars missing from the native engine (`sv_aim`, `sv_clienttrace`, `skill`, `sv_alltalk`;
  ReGameDLL dereferences one unchecked, so M1 crashed until they were added); a wrong reason in the decal comment;
  the stale `synth-run` README.
- **Checks:** 405 tests pass (native, with game data); `csrs-gamedll` tests on i686; Clippy (now with `csrs-gamedll`
  on i686), wasm32 builds of 15 crates, three targets equal, `cmd_replay` equal, hygiene clean. **The browser join
  was not rerun**: its guard needs 8,000 MB of host free commit; 7.8 GB, then 5.9 GB were free. Committed,
  not pushed.
- **S4-CF** (`exp/s4-cf`, `94c482f`): pinned versions, local workerd measurements, the texture file and the naming
  conventions are done and committed there; nothing touched Cloudflare. Deployment waits for your separate approval.
- **Next action: the independent review of 6b**, then 6c (`PlayerMove` through ReGameDLL, connection events,
  baselines and delta encoders through the game, M2).

Session 22 (you accepted task 5c, recorded M0-native, and started task 6; details in `docs/s4-results.md` 6a):
- **The random draws** (6a-1): a traced SSE2 reference engine (`refs/patches/engine-rngtrace.patch`) logs every
  generator call. Three bot sessions and one real-client session replay call for call on `XashRng` (results and
  states). The "11 unexplained draws per bot" were seeds of commands the clock gate refused (50 per bot, from the
  first `SV_CheckCmdTimes`); 5c-4's search had miscounted them. Real clients' commands draw nothing; each real join
  draws its channel's first sequence. The Rust engine now draws the qport at start and has fake clients
  (`bot.rs`); a test checks that its own draws follow C's order with nothing in between.
- **Movement clock** (6a-2): C feeds the stuck check machine uptime as a float; 100 % of 10,100 recorded decisions
  replay with C's clock, 96.5 % with simulation time, and the difference is float rounding of the uptime. The Rust
  engine keeps simulation time.
- **Same-bounds consistency** (6a-3): `studio_bounds` ported; equal bit for bit to the unmodified client's answers
  for 52 models (260 answers in the S3 captures).
- **Plan additions:** the playtesting and live diagnostics milestone (PT) in `BUILD-PLAN.md`.
- **S4-CF** (decision D22) lives on branch `exp/s4-cf` (`e1d8f28`), waiting for your approval before anything touches
  Cloudflare; see that branch's `docs/cloudflare-feasibility.md`. Its synthetic-game spawn fix is not on this branch yet.
- **Checks:** 390 tests pass; three targets equal; `cmd_replay` equal; Clippy, wasm-check, Miri (new tests), hygiene
  clean. The browser join was not rerun (its memory guard refused: 5.4 GB free of 8 GB needed). Committed, not pushed.
- **Next action: review of 6a**, then 6b (the adapter's foundation, M1).

Session 21, S4 task 5c parts 8-14 (you accepted parts 1-7, approved the scheduler correction and the stale-parent
deviation, kept the RNG and move-type limitations open, and asked for the sign-on, snapshots and a browser join
without ReGameDLL; details in `docs/s4-results.md` 5c-8 to 5c-14):
- **Sign-on payload** (`cvar.rs`, `info.rs`, `msg.rs`, `signon.rs`, `consistency.rs`): delta descriptions, movevars,
  user messages, light styles, resource list with generic files and consistency, baselines, voice init, view.
  `signon_compare` against the C captures with a mimic game: 17 differences at first, **0** on both now. `ClientConnect`
  moved to `new`, as in C.
- **Snapshots** (`snapshot.rs`, `wire.rs`): a 64-frame ring per client, delta against the acknowledged frame or a full
  frame when it is out of date, client data and `fixangle`, packet entities through S3's writers, reliable data
  drained in write order, rate limiting and `cl_updaterate`. Authoritative state stays in records; native network
  values are full precision; only `csrs-delta` quantizes.
- **Hosts outside the core**: `csrs-ws` (RFC 6455, SHA-1, base64, no outside crates), `csrs-host` (`csrs-server`,
  directory files with **game-data root and `materials.txt` validation**, also in `pm_adapter_replay`), `csrs-probe`
  (a headless client from S3's client code).
- **Browser**: the unmodified client joins the synthetic game on `de_dust2`, plays at 9.5 s, gets 518 delta frames
  that decode strictly, and walks about 2,100 units by console commands (`e2e/s4/browser.sh`, demo8).
- **Found on the way**:
  - the synthetic game lacked light styles, `fixangle` and most of the movement sounds (fixed);
  - key holds are unreliable in headless Chromium (the walk uses console commands);
  - **a movement-trace bug from task 4 part 2**: box-only physents were skipped by `PM_PlayerTrace`, contrary to
    `pm_trace.c:396-401`, so the player stuck in the synthetic crate. Fixed, with a regression test (`dust2_walk`)
    that fails without the fix. The 4e item 18 claim is withdrawn. `world_parity` (483,034) and the movement corpus
    (21,346; 21,337 chained) are unchanged.
- **Checks**: workspace 373 passed, 1 ignored; i686 225 passed (touched crates); wasm32 builds (14 crates);
  synth-run equal on three targets; Clippy clean (host, i686, fuzz, experiment); fuzz `net_server` 28,500 runs in 682 s, clean;
  hygiene clean (the rule now allows the RFC 5737 documentation addresses). A flaky S3 proxy test was fixed.
- **Waiting on you:** review of 5c, then task 6 (ReGameDLL through `csrs-gamedll`). Open items are in 5c-14.
- **Machine state:** `private/s4/net/` (browser runs, captures), `private/s4/fuzz-net-server-final.log`; the WSL VM
  restarted once during an uncapped four-fork fuzz run. Heavy jobs now run one at a time with a memory cap
  (`FUZZ_MEM`). No containers left running.

Session 20, S4 task 5c (you accepted 5b, approved `csrs-pmove-world` and the split of native engine code from the C
ABI, accepted the Miri fixes and asked to keep the failing case as a regression test, and asked for the engine core):
- **Part 1, PVS/PAS, oracle first** (`docs/s4-results.md`, 5c-1): a new spy mode (`VISRANDOM`, format `CSRSVQ01`)
  records the engine's fat sets, entity leaf states, `CheckVisibility` answers and probe links; `csrs_world::vis`
  ports them; `vis_parity` is **0 differences on five maps** (49,792 fat sets, 1,026 entities, 22,442 visibility
  tests, 1,355 of them through the headnode, 3,000 probe links, 333 past 48 leafs, 500 FOLLOW).
- Engine: `Slot::leafs` (kept across frees and map changes, as C does), PAS built for more than one client slot,
  `Context::fat_set` and `Context::check_visibility`, leaf state in the state hash.
- Legacy defect found: `pfnSetFatPVS(NULL)` crashes the engine (`Mod_FatPVS` calls `Mod_PointInLeaf` first).
- Three targets: `experiments/world-wasm` now also builds for i686; with visibility added, x86_64, i686 and wasm32
  agree on all 150 maps.
- Miri: the 5a aliasing case is kept (`tests/miri_regression.rs`); `experiments/miri/run.sh` requires the UB report.
- Mixed native/C storage written down as an explicit task 6 and S5 requirement (`docs/game-interface.md` 18.2).
- **Part 2, time and the server frame** (5c-2): `Host_FilterTime` and the dedicated `Host_Autosleep` ported as a
  `HostTimer` the host feeds from its own clock. The call logs show 1/101 s frames (1,727 of 1,827 steps within 1.5 µs,
  none early), so the timestep stays variable as in C, and the 5a plan's fixed 100 Hz tick is corrected.
  `Engine::server_frame` runs the C frame order (`sv_fps` accumulator, `SV_CheckCmdTimes`, `SV_PrepWorldFrame`).
  Wall clock, host time and simulation time are separate. The game's clock is rounded to float as in C.
- **Part 3, client commands** (5c-3): `SV_ParseClientMove`, `SV_EstablishTimeBase` and `SV_RunCmd`'s gate and
  halving are ported as pure functions plus `Engine::client_move`. The new oracle `cmd_replay` puts the S3
  captures' client packets through them: **22,044 of 22,044 commands the C server ran are reproduced in order,
  byte for byte**.
- **RNG investigation** (5c-4): `rng_oracle --pm --where`. The single hidden draws are the movement code's own
  draws (now placed, so all values reproduce), and the 17 at start fit salts plus qport. 11 draws per joining fake
  player are still unexplained; six candidate sites are eliminated in the source. *(Resolved in 6a-1.)*
- **Part 5, transport and connection slots** (5c-5): a datagram `Transport` trait and an in-memory backend; MD5
  challenges over 16 salts drawn at map load; S3's admission and sign-on machines; a netchan per slot with its first
  sequence drawn from the engine's generator; `clc_move` into `client_move`; `SV_CheckTimeouts`. A scripted client
  made only of S3's client code connects, signs on (`new`, `sendres`, `spawn`, `begin`) and its moves run in order.
  The S3 crates now forbid `unsafe` code, so the engine's whole dependency tree does.
  Fuzz target `net_server`: 104,212 runs, clean.
- **Part 6, the remaining move types** (5c-6): `FOLLOW`, `COMPOUND`, `STEP`, `PUSHSTEP` ported whole. FOLLOW against
  the C engine: 5,270 of 5,270 logged weapon relinks at their player's origin, bit for bit (`follow_oracle`). The others
  are tested against the C rules; no recording contains them (task 6 compares hostages). The synthetic game now uses
  all three, and x86_64, i686 and wasm32 still agree on every tick. Found: a hull whose head is the last clip node
  is empty to the engine.
- **Part 7, toward continuous movement** (5c-7): `pm_adapter_replay --chain` keeps an edict per player that is never
  restored after the first command; Rust's result goes through the engine's `SV_FinishPMove` and `SV_SetupPMove`
  rules (now public as `pmove::finish_to_record`/`setup_from_record`). The strict corpus: 21,337 of 21,337 chained
  commands exact. Human sessions: only 5.7 % and 2.1 % of commands need an edit from outside movement (deaths,
  recoil, knockback, respawns, weapon speed, spectating).
- **Next:** the sign-on payload and per-frame snapshot (the browser client cannot join yet); the engine running the
  chained commands itself with game edits as events (needs task 6's game).

Session 19, S4 task 5b (you accepted 5a, approved G1-G8, approved Miri and a pinned nightly in a container, and asked
for the first native slice with seven added requirements):
- **New crates** (all `#![forbid(unsafe_code)]`): `csrs-game` (handles, `Record`/`EntityStore`, the native record,
  `Context`, `Game`, `XashRng`), a minimal `csrs-engine` (slots, load path, activation, physics for
  `NONE`/`NOCLIP`/`TOSS` family/`PUSH`, player commands, call log, state hash), `csrs-pmove-world` (G5 as its own
  crate, so `csrs-engine` never depends on `csrs-abi`), `csrs-game-synth` (the test game).
  `csrs-world` now reads entity fields through an `Entities` view.
- **The seven requirements** are answered in `docs/game-interface.md` section 17: F1 (field writes, abs box, area
  link, cache), timing of hook data, notifications and `globals->time`, stale handles across reuse and map changes,
  the C boundary (Miri), S5 coexistence (second store), the acyclic layering, deterministic RNG and lifecycle.
- **Checks against C:** `world_parity` 483,034 equal / 0 deferred; movement corpus through the adapter 21,346/21,346
  exact; ReGameDLL's map-load decisions replayed, slot/serial and creates equal on both logged maps; `XashRng`
  reproduces all 11,061 and 8,044 logged draws once seeded from the capture's clock.
- **Three targets:** the `de_nuke` scenario gives equal per-tick hashes on x86_64, i686 and wasm32 (3,001 ticks).
- **Miri** (nightly-2026-12-08, container `csrs-miri`): the spike plus 4 boundary tests pass in three modes. Miri found
  undefined behaviour in the 5a adapter's store pointer, now fixed; the lesson is a rule for `csrs-gamedll`.
- **Checks:** workspace 320 tests pass; Clippy clean (host, i686, fuzz, experiments); fuzz `world_query` 120 s clean;
  hygiene clean. Committed, not pushed.
- **Next action: 5c** (engine core for M1 and M2: scheduler, transport, client slots, the remaining move types,
  PVS/PAS oracle first), after your review of 5b.
- **Machine state:** new images `csrs-miri`; `experiments/synth-run/{target,out}` and the spike's `target/miri`
  (gitignored); no containers left running.

Session 18, S4 task 5a (you accepted task 4 with the warm-cache limitation, kept the shield case open, and asked for
the native game interface as a design document, then a stop for review):
- **`docs/game-interface.md`**, the native game interface derived from measurement:
  - inputs: census plus call logs (77 of 159 engine slots ever called), a nesting analysis (only `SetAbsBox` and
    `OnFreeEntPrivateData` are re-entered, and neither calls the engine), the entity lifecycle, frame order and
    globals from the engine source;
  - ownership table; `EntityId { index, serial }` and stale handles;
  - no re-entry into a native game (hook data and notifications); typed services and events;
  - the `csrs-gamedll` translation table; the `csrs-game-synth` plan; the changes to existing crates;
  - refined steps 5b, 5c and 6, with the `csrs_pmove::World` adapter (in `csrs-engine`, 5b) and PVS/PAS (in
    `csrs-world`, oracle first, 5c) placed.
- **Spike** `experiments/game-interface-spike` (throwaway, std only): one generic engine core drives a native game and a
  C-style game (raw pointers, `extern "C"` re-entry) to the same state and call structure. 6/6 tests on x86_64 and
  i686, Clippy clean, builds for wasm32.
- **Fuzz:** the full 600 s `world_query` run on the final task 4 code: 2,824,274 inputs, clean
  (`private/s4/world/fuzz-world_query-final600.txt`).
- **Waiting on you:** review of `docs/game-interface.md`, above all decisions G1-G8 (section 15). G5 moves the
  `csrs_pmove::World` adapter from `csrs-world` to `csrs-engine` in the crate table; G8 would need the network to add
  Miri to a container toolchain.
- **Next action after review: 5b** (`csrs-game` and `csrs-game-synth`, first slice; `csrs-world` reads entity fields
  through a view; the `World` adapter checked with `pm-replay`).
- **Machine state:** the spike's `target/` (gitignored); fuzz log added in `private/s4/world/`; no containers left running.

Session 17, S4 task 4 part 2 (studio hitboxes; task 4 is done):
- **Bones from the game through a trait** (`csrs_world::studio::Bones`): ReGameDLL's bone setup reads private player
  state, so it stays game logic. `csrs-world` ports `Mod_HullForStudio` with the engine's planes, hitgroups and cache as
  one shared state, `SV_HullForStudioModel` (client blend, `sv_clienttrace`), the client sphere test and the hitbox loops
  of the server and movement traces. `.mdl` subset parser with every table checked.
- **Oracle:** the spy wraps ReGameDLL's `SV_StudioSetupBones` (`ffi_blend.rs`) and records every bone setup during the
  random queries (`STUDIO_BONES`, `wqr.rs`). New recordings `wq-{dust2,nuke,oilrig,aztec,airstrip}-s1-bones`; older
  folders kept.
- **Strict parity, five maps, session replay** (`world_parity --session`): 483,034 queries, **0 differences, 0 deferred**
  (the 9,740 deferred in part 1 included); 1,789 studio hits, 960 with a hitgroup. The engine's bone calls match ours in
  order; one extra call of ours on `de_airstrip` comes from the engine's cache being warm before the session.
- **Found:**
  - the shield rule drops the last of CS's 21 player hitboxes for every player without a shield (20 hulls), measured;
  - the sphere test is skipped for slide boxes, and its "radius squared" is a sum of maxima;
  - ~~a part 1 bug the oracle could not see (a physent without any model must be skipped by `PM_PlayerTrace`), fixed~~
    (withdrawn in session 21: a misreading; C traces it as a box, see `s4-results.md` 5c-12);
  - four more engine defects (4f, 5-8).
- **Checks:** 37 crate tests (11 new on a synthetic studio model, 4 new unit tests); fuzz target extended (studio models, bones, clients,
  movement queries); native and wasm32 equal on all 150 maps with studio entities (21,453 hitgroup answers); workspace
  301 passed, 1 ignored; Clippy clean (host, i686, fuzz); hygiene clean.
- **Next action: task 5, the engine core** (5a first: `docs/game-interface.md`, the native game interface from
  measurement). It also takes the `csrs_pmove::World` adapter to `csrs-world`, and PVS/PAS.
- **Machine state:** the five `-bones` recordings with `world-parity.md`; `private/s4/world/` (fuzz logs);
  `fuzz/corpus/world_query` (gitignored); the spy rebuilt with `ffi_blend.rs`; no containers left running.

Session 16, S4 task 4 part 1 (you accepted task 3 and asked for `csrs-world` in Rust, oracle first, studio hitboxes last):
- **`crates/csrs-world`** (no `unsafe`, no I/O, no C types): hull walks, box hulls, movement callbacks, surface walk, entity
  transforms, the area tree, `SV_Move` and the five `pfn*` world queries. Results in `docs/s4-results.md`, task 4.
- **Strict parity, five maps:** 473,289 movement and game-library queries, **0 differences** (floats and whole trace records
  by bits); the area tree equal node by node and list by list. 9,740 queries deferred, all studio hitbox traces.
- **Oracle extended:** the `de_aztec` run showed that link order decides ties, so `sv-random.bin` now carries the engine's
  area links (`AREA_LINKS`, `wqr.rs`). New recordings `wq-{dust2,nuke,oilrig,aztec,airstrip}-s1-area`; the `-s1` folders
  are kept. `de_airstrip` was added for its rotating brush entity (89 rotated hits, all equal).
- **Found:**
  - a NaN in a move hangs the engine's backup loop forever (fuzz finding); `csrs-world` refuses it;
  - four Half-Life maps share clip nodes between paths, so walks get a measured visit budget rather than "one visit per
    node". The deepest real path is 199 nodes, against a cap of 1,024;
  - nine odd-but-required behaviours, now tested (`s4-results.md` 4e), and the engine defects listed apart (4f).
- **Checks:** 22 crate tests (14 on a synthetic map); fuzz target `world_query` (one finding, the NaN hang, fixed; then 3.85 M inputs in 600 s, clean); native and wasm32 answers
  equal on all 150 maps (`experiments/world-wasm`, 3,000,000 answers); workspace 286 passed, 1 ignored; Clippy clean
  (host, i686, fuzz); hygiene clean.
- **Next action: task 4 part 2, studio hitboxes.** ReGameDLL's bone setup reads private player state, so bones come from
  the game through a trait; `csrs-world` keeps `Mod_HullForStudio`, its cache and the hitbox loops. The oracle records the
  game's bone matrices per call (spy wrapper of `Server_GetBlendingInterface`). The engine's `studio.h` has an extended
  sequence layout: measure it before parsing `.mdl`.
- **Machine state:** the five `-area` recordings with `world-parity.md`; `private/s4/world/` (fuzz log);
  `fuzz/corpus/world_query` and one timeout artifact (gitignored); the spy rebuilt; no containers left running.

Session 15, D21 and S4 task 3 (you accepted 2b and 2d, approved a native Rust game interface during S4 with ReGameDLL
kept behind an isolated C ABI adapter, and asked for task 3 with oracle-first parity):
- **D21 written into `BUILD-PLAN.md`:**
  - new crates `csrs-text`, `csrs-game` (native traits, no `unsafe`) and `csrs-game-synth` (a small synthetic game,
    native and wasm32);
  - `csrs-gamedll` becomes the compatibility adapter on top of `csrs-game`, and `csrs-engine` sees games only through
    `csrs-game`;
  - task 3 refined into 3a-3d and task 5 into 5a-5c (design from measurement, synthetic game, engine core);
  - two exit criteria and one riskiest assumption added (one interface for a C-memory game and a typed native game).
- **Task 3a, the oracle:** spy mode `BSPDUMP=1` dumps every brush model the SSE2 engine loaded (`models.bin`, format
  `CSRSMD01`), reached through the engine's physics interface. The layouts were measured by `experiments/model-layout`.
  Recorded on `de_dust2`, `de_nuke`, `as_oilrig` and `de_aztec`, 0 anomalies each.
- **Task 3b, `csrs-text`:** the engine's tokenizer and number parsers, shared by `csrs-signon` and `csrs-bsp`. 0
  differences against the engine's `crtlib.c` on 935,670 texts (25.2 M tokens). S3 still verifies.
- **Task 3c, `csrs-bsp`:** the load-time derivation of `mod_bmodel.c`, quirks kept, refusals where the engine would read
  or write out of bounds, and an id promise (`Bsp::check_ids`). No `unsafe`, no I/O.
- **Task 3d, strict parity:**
  - **0 differences** against the engine's dump on the four maps (653,069 comparisons, floats by bits);
  - the 2d facts reproduced through `csrs-bsp`;
  - all 150 maps read with no panic, ids checked;
  - `goldsrc-rs` agrees on all 150;
  - built for `wasm32-unknown-unknown`, and in wasm under Node the result equals the native one on all 150 maps;
  - fuzz target `bsp_load`: three findings, all fixed, then 22.1 M inputs in 600 s with no crash; the corpus
    replays clean on the final code.
- **Bugs found by the checks:**
  - my own crouch-hull constant (18 instead of ReGameDLL's 32), found by the parity run;
  - three fuzz findings (one over-strict check, two missing refusals, one of them a panic);
  - three spots of overflow-prone arithmetic, found in review;
  - a latent bug in the dump reader (an empty file was accepted), found by its own test.
- **Checks:** workspace 264 passed, 1 ignored; Clippy clean (host, i686, fuzz); hygiene clean. Commits on `stage/s4`:
  `0a40883` (D21), `de183f5` (task 3). Nothing pushed.
- **Next action: task 4, `csrs-world`**: plain traces against `sse2full-cov-*` and the 2c random queries, bit for bit, on
  top of `csrs-bsp`; then entities, then studio hitboxes.
- **Machine state:**
  - `e2e/s05/out/mdump-*` (four dumps with `bsp-parity.md`; `mdump-dust2-try1` superseded, kept);
  - `map-facts-3d.md` beside the 2d reports;
  - `private/s4/text-parity/` (corpus and answers);
  - `private/s4/bsp/` (sweep and fuzz logs);
  - `fuzz/corpus/bsp_load` (gitignored);
  - the spy rebuilt; no containers left running.

Session 14, S4 tasks 2b and 2d (you approved 2b with the proposed scope, then 2d; instrumentation limited to what M1
and M2 need, studio hitboxes left to task 4):
- **Task 2b done: the engine-call log.** Format `csrs-calllog` 1, `docs/calllog-format.md`; results in
  `docs/s4-results.md`.
  - `csrs-spy` writes every call across the engine/game boundary in order, with nesting, frame lines, typed
    arguments, results, output parameters and the state changed. Entities, strings and files are written as stable
    references (`index.serial:classname`, text, name with SHA-256), never pointers.
  - Every one of the 159 engine slots has a class: 82 typed, 7 index conversions counted only, 8 message writes in
    the `MessageEnd` line, 1 summarized, 61 untyped (name only). All 55 game functions are typed.
  - Recorded on the SSE2 engine with the original ReGameDLL, in two short fake-player scenarios: `de_dust2` (walk,
    jump, duck, drop and pick up a weapon) twice, and `as_oilrig` (the elevator). **The log and the census agree on
    every slot in all three runs**, the nesting is valid, and the two `de_dust2` map loads are identical once
    time, random numbers and seeds are masked.
  - **Confirmed by fake players:** map load and entity spawn order, precache and user-message order, player commands,
    the weapon drop, a moving brush entity, session end.
  - **Not exercised:** 10 engine slots the browser sessions use (`ModelIndex`, `TraceTexture`, `PlaybackEvent`,
    the PVS and per-client functions, ...). The engine skips the per-client path for fake clients. Those are typed
    and wait for M2 and M3: fake players do not replace browser tests.
  - **Found on the way** (verified in source and by measurement):
    - hibernation ignores bots, so fake-player-only sessions ran at about 20 Hz until `+sv_hibernate_when_empty 0`
      (new `SERVER_ARGS=` in `scenario.sh`);
    - the engine's random generator is seeded from the clock;
    - fake clients lose 0.5 s of commands once, because their `connecttime` is set late;
    - entity classes are found through `dlsym`.
- **Task 2d done: BSP facts.** `crates/csrs-spy/examples/map_facts.rs` checks the map file against oracles that
  already existed:
  - the S3 map CRC code;
  - the call log's key/values and hull bounds;
  - the S3 captures' resource lists and `svc_serverdata`, through a new `--resources` option of `csrs-msg`'s
    verifier;
  - A0's WAD usage.

  **All checks pass** on `de_dust2` and `as_oilrig`:
  - map CRC equal to the engine's and to every `svc_serverdata`;
  - 101 of 101 entities equal to the file after the engine's documented rewrites (`wad` dropped, `classname` first,
    `angle` to `angles`);
  - inline model bounds widened by exactly one unit;
  - model 1 is the map and `*n` is at n + 1;
  - every resource-list entry at the call log's index or explained (the map, its inline models, the 2 WADs it uses);
  - hull sizes equal to `svc_serverdata`.
- **Checks:** workspace 232 passed, 1 ignored; Clippy clean (host, i686, fuzz); hygiene clean. Commit on
  `stage/s4`: `8b95aff`. Nothing pushed.
- **Next action: task 3, `csrs-bsp`** (evaluate `goldsrc-rs` against our reader; synthetic BSPs in tests; real
  maps checked privately against 2d's six facts).
- **Machine state:**
  - `e2e/s05/out/calllog-*` (final set `-v3`, about 37 MB; earlier development runs kept);
  - `private/s3/cap1/resources.tsv` and `cap2/resources.tsv`;
  - the spy rebuilt;
  - no containers running.

Session 14, S4 start (D20: proceed to S4 with the rules in `BUILD-PLAN.md`, stage S4):
- **`stage/s4`** branches from `main` at `13ef58e`.
- **`BUILD-PLAN.md`, stage S4, refined:** the D20 rules; four crates (`csrs-bsp`, `csrs-world`, `csrs-engine` with no
  `unsafe`, and `csrs-gamedll`, the only FFI crate); oracles before code (task 2: SSE2 world queries already
  recorded, an engine-call log, random queries through the SSE2 engine, BSP facts); milestones M1-M4 against the
  unmodified client; two exit criteria added (bit-for-bit world queries, `unsafe` confined); riskiest assumptions.
- **Task 1 done (licensing and provenance)**, `docs/licensing.md` section 5:
  - all 43 engine files S4 follows are GPL-3.0-or-later; `zone.c` and `filesystem_engine.c` also name id Software,
    DarkPlaces and Mathieu Olivier;
  - `studio.h` and `r_studioint.h` carry Valve's 1996-2002 notice and come under NOTICE's SDK paragraph once
    mirrored;
  - ReGameDLL is hosted unmodified and not distributed, so its `git blame` review stays with S5;
  - **gap fixed:** NOTICE now names the S3 protocol crates (and the coming S4 crates) as derived from Xash3D's
    GPL-3.0-or-later code.
- **Task 2a done (inventory of the existing SSE2 collision oracle)**, `docs/s4-results.md`:
  - `crates/csrs-spy/examples/wq_inventory.rs` counted the world queries in `sse2full-cov-*`: about 67,000 player
    traces, 21,000 position tests and 49,000 point-contents queries over four maps;
  - gaps found: none of the game library's own `SV_Move` traces (`pfnTraceLine` etc.); no large hull or studio
    hitboxes; only 522 point-hull traces;
  - correction made on the way: pmove's `usehull` is not the clip-hull number (`pm_trace.c:148-158`).
- **Task 2c done (random queries through the SSE2 engine)**, `docs/s4-results.md`:
  - new spy mode `WQRANDOM=<n>[,<seed>]`: at the end of a fake-player scenario, the running engine answers generated
    questions;
  - `sv-random.bin` (new format `CSRSWQ01`, `wqr.rs`) holds the game library's engine functions with an entity
    snapshot; `pmove-random.bin` holds the pmove callbacks, as a v2 stream with synthetic calls (entry 2);
  - four maps (`de_dust2`, `de_nuke`, `as_oilrig`, `de_aztec`), seed 1: about 169,000 engine-API and 80,000 pmove
    queries. Every hull, near-surface cases, players, doors, walls, breakables and water are covered;
  - reproducible: a second `de_dust2` process gave identical questions and answers;
  - found on the way: the world edict's `mins`/`maxs` are zero (`sv_game.c:5131-5135`), so the bounds come from
    `PM_GetModelBounds`;
  - limit: pmove queries see only the physents near the players, so pmove's water answers stay with the
    `sse2full-cov-*` recordings.
- **Checks:** workspace 228 passed, 1 ignored; Clippy clean (host, i686, fuzz); hygiene clean. Commits on
  `stage/s4`: `2c3c88f` (plan, task 1), `7cf5665` (2a), `70ceb3f` (2c). Nothing pushed.
- **Next action: task 2b (the engine-call log), then 2d (BSP facts).**
  - 2b, proposal: typed logging hooks in `csrs-spy` for the census functions whose arguments and results matter to
    M1 and M2 (precache, model and entity lifecycle, strings, cvars, traces, sounds, light styles, entity
    searches), plus the order of the engine's `DLL_FUNCTIONS` calls per frame. The 285,000 cheap index
    conversions are counted only. Recorded on the SSE2 engine with the original ReGameDLL, in a short
    fake-player scenario.
  - 2d: map CRC (done in `experiments/bsp-map-crc`), entity key/values in order (from 2b), model indices and
    submodel bounds (S3 captures).
- **Machine state:**
  - `e2e/s05/out/wq-{dust2,nuke,oilrig,aztec}-s1` and `wq-dust2-s1-repeat`, about 21 MB of oracle files plus logs,
    gitignored;
  - the spy rebuilt in `target/i686-unknown-linux-gnu/release`;
  - no containers running.

Session 14, S3 closure (you accepted S3 with its four documented limitations and approved the merge, D20):
- `docs/s3-results.md`: status closed; the `svc_packetentities` criterion is now described as **partially
  verified** (codec equal to the engine's C on random cases, every captured frame round-trips; the engine's C decoder
  was not run on the captured frames); a "Closure (D20)" section lists the accepted limitations.
- Checks before the merge, on `stage/s3` at `c24f23c`: `main` (`70803ff`) is its ancestor, so the merge is a
  fast-forward; workspace 225 passed and 1 ignored; Clippy clean (host, i686, fuzz); hygiene clean (332 files).
- Fuzzing kept: `fuzz/`, the regression tests and the local corpus (109 MB). The `csrs-fuzz` image is kept too:
  the disk has room, and it can be rebuilt from `fuzz/Dockerfile` (base pinned by digest, `nightly-2026-12-08`,
  `cargo-fuzz 0.13.2`).

Session 13, task 7 (you accepted task 6, approved the pinned nightly and `cargo-fuzz` in the container, then
approved the three first fixes and asked for `encode` to refuse unsendable datagrams in every build):
- **`fuzz/`: 9 `cargo-fuzz` targets, in a workspace of their own.**
  - Pinned: `nightly-2026-12-08` (rustc 1.102.0-nightly 0d885462f), `cargo-fuzz 0.13.2`, `libfuzzer-sys 0.4.13`.
  - They run in the image `csrs-fuzz` (`fuzz/Dockerfile`, on the stable base pinned by digest), through
    `scripts/fuzz.sh`. The workspace stays on stable, and nothing is installed on the host.
  - Seeds are synthetic, from `fuzz/common`. Corpora, artifacts and coverage data are gitignored.
  - Included: the stateful sign-on (`signon_state`: both machines with faults, and they must sign on again
    afterwards) and the whole receive path (`combined`).
- **Final pass, on the committed code:** every target ran 600 s with no panic, hang or excess allocation; 31.5
  million executions in all. Line coverage of the intended files, measured with `fuzz/coverage.sh`:
  - `csrs-msg` reading 92-96 %;
  - `csrs-signon` `client`, `oob`, `cmd` and `map_crc` 81-99 %, `server.rs` 54-73 %;
  - `csrs-lzss` 95 %, `csrs-netchan` packet and split 67-70 %;
  - details in `docs/s3-results.md`, task 7.
- **Defects found in our code**, all fixed, each with a regression test:
  1. `csrs-netchan`: an overflow panic on a two-stream fragment header;
  2. `csrs-signon`: a slice panic on a bare `testpacket`;
  3. `ClientOob::encode` could write a defective `connect` (a `"`, a trailing `\`, or over 256 bytes);
  4. `ServerOob::encode` could do the same with `client_connect`;
  5. `csrs-bitio`: a panic writing a signed 1-bit value.

  For 3 and 4, both writers now return `Result` and refuse unsendable datagrams in every build
  (`Connect::sendable`, `ServerOob::sendable`). The parsers keep what the engines read.
- **Deliberate safety deviations:**
  - `packet::validate` also checks each fragment where it is cut;
  - `write_sbits` writes a 1-bit signed value as its sign alone.

  No honest packet and no real table is affected.
- **Possible engine defects, from reading the source only:**
  - the unchecked stream-1 offset in `Netchan_Process` (it could read and write before the buffer);
  - `MSG_WriteSBitLong` with 1 bit (undefined behaviour).

  Not investigated further, as you asked.
- **Closing replay** (`scripts/s3-replay.sh`): every capture verifier on `cap2` and `cap1`, and the delta oracle,
  with no mismatches. **All five S3 exit criteria are met.** The packet-entities criterion is met against the
  engine's C codec, as stated in task 7.
- **Checks:** workspace 225 passed and 1 ignored (on stable); Clippy clean, including the fuzz crates; hygiene
  clean.
- **Next action:** your review of S3, then the merge of `stage/s3` into `main` and S4 when you decide. Nothing has
  started on S4.
- **Machine state:**
  - image `csrs-fuzz` (about 3 GB with the nightly);
  - gitignored: `fuzz/corpus` (109 MB), `fuzz/target` and `target/fuzz` (build output),
    `target/delta-oracle/`;
  - `private/s3/cap1` and `cap2`;
  - no containers running.

Session 13, task 6 (you accepted task 5, the 17 remaining command discrepancies and the synthetic-only message
coverage, and asked for `csrs-signon`):
- **`crates/csrs-signon`**: the protocol 49 sign-on, from `getchallenge` to `begin`, as typed state machines:
  - `client::Client` (`cls.state`, `cls.signon`);
  - `server::admit` (the `connect` checks in the engine's order), `server::on_oob`, and `server::Slot` (`cs_*`)
    with `Shape` for each reply;
  - `oob`: the handshake datagrams, read and written as the engines do;
  - `map_crc`: `CRC32_MapFile`; `cmd`: the engine's tokenizer.
  - No transport, clock or engine state: typed messages in, typed answers out. It depends only on `csrs-msg`
    and `csrs-netchan`.
- **Against both captures, no mismatches:** `crates/csrs-signon/examples/verify_capture.rs` runs both machines on
  the traffic. Every observed step is the predicted one, and nothing predicted is missing.
  - 3 sign-ons in `cap2` (including the level change, with the client reconnecting on the same WebSocket, and the
    CT client's kick) and 2 in `cap1`.
  - Covered: challenge, bandwidth test (size and CRC), `connect` and `client_connect` byte for byte with the
    cookie, the netchan set up with the negotiated cookie, `new`, `sendres`, `clc_fileconsistency` + `spawn`,
    `begin`, reply shapes, and the map CRC against `de_dust2.bsp`.
- **Correction to task 5:** its verifier did not read the client's fragment buffers. They hold
  `clc_fileconsistency` + `spawn`: 3 in `cap2`, 2 in `cap1`. Client commands are now 11,465 and 5,900, all bit for
  bit, and task 5's tables are corrected in place. Its conclusions stand.
- **Possible defects, kept and listed apart in `docs/s3-results.md`, task 6:**
  - `sendres` is ignored after a level change for a client that stays connected;
  - the bandwidth test's fallback is unreachable, hidden by the server's no-test challenge at 508 bytes;
  - a late duplicate `client_connect` restarts the sign-on;
  - plus dead code in `SV_New_f`.
  The machines reproduce these reactions but never produce a defective message.
- **Tests:** 22 in the crate (8 unit, 14 synthetic). Workspace: 223 passed, 1 ignored. Clippy clean.
- **Next action: task 7**, fuzzing each decoder with `cargo-fuzz` (needs `cargo-fuzz` and a nightly toolchain in the
  container: ask before installing), then the replay test. Then the end of S3: stop and ask.
- **Machine state:** `target/delta-oracle/` (built, gitignored), `private/s3/cap1`, `cap2`. No containers or
  networks.

Session 13, task 5 (you accepted task 4 and asked for `csrs-msg`):
- **`crates/csrs-msg`.** It reads protocol 49 messages in order, as the receiving engine does, and writes them
  back bit for bit.
  - `client::ClientState` (`CL_ParseServerMessage`) and `server::ServerState` (`SV_ExecuteClientMessage`).
  - `svc` and `clc`: one type per message, every `svc_*` 0-59 and `clc_*` 0-10.
  - `user`: messages registered at run time, by name; their bodies stay bytes.
  - Context comes from earlier messages: delta tables, registrations, `svc_serverdata`, the last `svc_time`,
    the spectator flag, frame state, and the server's resource flags for consistency replies.
  - No netchan state inside: the caller passes a message's bits and the incoming sequence.
  - A command the engine would refuse stops the read with an explicit error (id, bit, reason); nothing is
    skipped.
- **Task 4's searches are replaced** by this in-order read: `crates/csrs-delta/examples/verify_capture.rs` is
  removed, and `crates/csrs-msg/examples/verify_capture.rs` keeps its measured comparisons.
- **Against the captures, no mismatches:** every message of both directions reads to the end and re-encodes
  bit for bit.
  - `cap2`: 28,028 server and 11,459 client commands. `cap1`: 14,913 and 5,896 (client counts corrected in task 6).
  - Reliable and unreliable data mixed in one message: 282 and 168 server messages.
  - Every `clc_move` checksum recomputes the server's way.
- **The ~700 unmatched spy commands, rerun:** full parsing adds no commands, because every client message held
  only `clc_delta`, `clc_move` and `clc_stringcmd`. The server explains them: `SV_RunCmd` halves long commands
  *recursively*, and task 4 looked one level deep.
  - With the halving followed to the end, 484 of 493 (`cap2`) and 200 of 208 (`cap1`) match a decoded command
    except in `msec` [match verified; piece-by-piece inferred].
  - Left: 1 backup command, and 8 + 8 that differ in `lightlevel`, not investigated.
- **Classified in `docs/s3-results.md`, task 5:** protocol behaviour, plus possible defects kept for parity,
  listed apart. In these, the receiver reads fewer bytes than were sent and desyncs: oversized user messages,
  `svc_voicedata`, `clc_fileconsistency`, `clc_resourcelist`, `clc_voicedata`. Also a latent alignment
  dependency in the `clc_move` checksum (never occurred).
- **Tests:** 13 synthetic in the crate. Workspace: 201 passed, 1 ignored. Clippy clean.
- **Next action: task 6, `csrs-signon`** (the `getchallenge`-to-`begin` sequence as a state machine, with the
  map CRC from `experiments/bsp-map-crc`).
- **Machine state:** `target/delta-oracle/` (built, gitignored), `private/s3/cap1`, `cap2`. No containers or
  networks.

Session 13, task 4 (you accepted task 3 and asked for `csrs-delta`):
- **`crates/csrs-delta`.** Layers: `layout` (byte images in the engine's layout), `script` and `table`
  (`delta.lst`, `svc_deltatable`, client tables), `num` and `field` (one field), `codec` (structures and
  framing), `encoders` (ReGameDLL's three, ported), `snapshot` (frames, baselines, baseline choice). Bit I/O,
  compression, the netchan and message dispatch stay in their own crates.
- **Against the engine's own C** (`experiments/delta-oracle`: a driver of ours linked with the unmodified
  `net_encode.c`, `net_buffer.c` and `crtlib.c`):
  - 7,631 random cases with the real `delta.lst` and 7,613 with the synthetic fixture match the SSE2 build
    exactly, byte and bit for bit;
  - x87 differences are reported as diagnostics.
- **Against the captures** (`examples/verify_capture.rs`), `cap2` and `cap1`, **no mismatches**:
  - delta tables, movevars, baselines, 97,974 usercmds, 12,671 `svc_clientdata` messages and as many
    packet-entities frames decode and re-encode bit for bit;
  - the captured movevars equal the server's own (spy) encoded from zeros;
  - the server's decoded commands (spy) are byte-identical to ours wherever a counterpart exists, apart from
    commands the server splits after decoding.
- **Classified in `docs/s3-results.md`, task 4:** protocol behaviour, kept accidents, possible defects
  (stale weapon slots on the client; signed integers with a multiplier, which applies to `weapon_data_t.iuser1`),
  and two deliberate deviations (bad bit counts and too many fields are refused).
- **Sequence gaps:** checked in passing only. `newcmds` = gap + 1 in 5,701 of 5,704 `clc_move` (`cap2`),
  which fits held-back commands [inferred]. Kept open, not a defect.
- **Tests:** 29 in the crate (21 synthetic, 4 oracle, 4 unit). Workspace: 188 passed, 1 ignored.
  Clippy clean.
- **Next action: task 5, `csrs-msg`** (`svc_*` and `clc_*` parsing, user messages by registered name). The
  task 4 verifier's frame search becomes a real walk there, and `svc_event` can use `codec::read_event`.
- **Machine state:** `target/delta-oracle/` (built, gitignored), `private/s3/cap1`, `cap2`. No containers or
  networks.

Session 13, after your decision D19 (the cookie; `BUILD-PLAN.md` section 12):
- **`crates/csrs-netchan` (task 3), with `NET_EXT_NETCHAN_COOKIE`**, structured as you asked:
  - `packet` (stateless header codec), `split`, `cookie` (negotiation, both sides), `chan` (stateful), and
    `random` (the engine's `ran1` behind an injectable trait);
  - protocol 49 only;
  - 21 synthetic tests: valid, invalid, missing, truncated and previous-session cookies, duplicates,
    wraparound, fragment reassembly (including the engine's list-head quirk), splits.
- **Captures:** `examples/verify_capture.rs` checks `cap2` and `cap1` with **no mismatches**:
  - every netchan packet (14,530 and 7,484) parses, re-encodes byte for byte at the header level, and is
    accepted;
  - every handshake reply is rebuilt byte for byte;
  - **all 15 LZSS buffers decompress and recompress byte for byte.**
- **Findings:**
  - the client generates the cookie, the server echoes it;
  - WebSocket peers never get split datagrams;
  - a 2-in-2^32 classification hazard from the cookie's low dword;
  - about 28 % of client packets follow a sequence gap. The cause is not found and it is harmless (open).
  - Details: `docs/s3-results.md`, task 3.
- **`csrs-bitio`** gained `MSG_WriteBits`, `MSG_ReadBits` and `MSG_ExciseBits`; they pass the engine's own
  self-test vectors.
- Clippy clean. Workspace tests: 159 passed, 1 ignored (the exhaustive math test).
- **Next action: task 4, `csrs-delta`.**
  - `delta.lst` from the game folder at runtime;
  - `entity_state_t`, `clientdata_t`, `weapon_data_t`, `usercmd_t`, `event_t`, `movevars_t`.
  - The messages inside the netchan payloads are the next oracle: `svc_deltatable` comes first in the
    sign-on buffers that now decompress.
- **Machine state:** `private/s3/cap1`, `private/s3/cap2` (gitignored). No containers or networks.

Session 13 (2026-12-09), resuming D18 after another crash:
- **Recovery.** Session 12's attempt crashed during the first reference capture (`cap1`): the WSL VM restarted at
  22:05. Found afterwards:
  - `crates/csrs-bitio` written but uncommitted (now reviewed and tested);
  - the `csrs-s3` Docker network (removed);
  - a `cap1` capture cut off by a lost page.
- **Root cause of the VM restarts, found** [verified, Windows event log]: the Windows **host** ran out of commit.
  - Event 2004 at 22:05:22 and at 21:43:27 matches this crash and the session 12 one.
  - The host has a fixed 256 MB pagefile. A Windows desktop application unrelated to this project grows to
    6-20 GB. The VM-side watchdog cannot see host commit.
  - Details: `docs/headless-browser-memory.md`, session 13 addendum.
  - **Owner's choice, not changed by me:** a larger or system-managed pagefile, or closing that application before
    browser runs.
- **Harness.** `e2e/s3/capture.sh` now has a host free-commit watchdog (floor 3000 MB) and a start check (10000
  MB). Logs are `sync`ed.
  - The host side runs `powershell.exe` through WSL interop and reads only `Win32_OperatingSystem` memory
    counters.
  - `HOST_WATCH=0` turns it off (your request). The off branch was tested with a stub `powershell.exe`: it is
    never called.
- **`csrs-capture --prefix`** salvages truncated captures. The reader rejects zero-filled heads. 13 tests.
- **`cap1` salvaged:** 7,520 records, about 140 s, both clients, up to firing and reload. No kills, round end or
  level change.
- **`crates/csrs-bitio` (S3 task 2a):**
  - 12 tests;
  - clippy clean;
  - its claims about engine spill and pad bits checked against `net_buffer.c`/`.h`
    (`docs/s3-results.md`).
- **`cap2`, the first complete reference capture**, with no VM restart:
  - lowest host free commit 10,008 MB, and the watchdog never fired;
  - T ran the whole scenario, including the level change;
  - CT was kicked as idle at 192 s, because T's script was stalled by the browser slowdown after firing.
    `mp_autokick 0` has been added for future runs;
  - the spy saw 61 distinct user messages, including a kill (`DeathMsg`, CT kills T), `Damage`, round end and
    restart, and chat.
- **First decodes by hand:**
  - the netchan **cookie is in use** (the browser client advertises it). Recommendation: implement it. This is
    your decision (question 1 below);
  - server sequences start at random values;
  - 9 LZSS streams were found in fragments.
- **`crates/csrs-lzss` (task 2b):**
  - our own implementation, because the `lzss` crate uses an incompatible Okumura format;
  - a byte-exact compressor mirroring the engine's matcher;
  - 11 tests;
  - not yet checked against the captured streams (that needs fragment reassembly).
- **Next action: task 3, `csrs-netchan`.**
  - Parse the cookie, `w1`/`w2`, qport (client to server only), the fragment headers of both streams, and
    out-of-band `-1`/split `-2` packets.
  - Reassemble fragment buffers.
  - Check against `cap2`: 100 % of netchan packets parse, and every LZSS buffer decompresses and recompresses to
    the captured bytes.
  - Reference for sequence and ack: a server run with `net_showpackets` (log only) if needed.
- **Machine state:** `private/s3/cap1`, `private/s3/cap2` (gitignored). No containers or networks left behind.

Your decisions (session 13): 1. Cookie: answered by D19 (implement it). Still open:
2. **Host memory** (your machine, not changed by me): a system-managed or larger Windows pagefile, or closing the
   growing desktop application before browser runs, would remove the cause of the VM restarts.

Session 12 (2026-12-08), after your decisions (D18, `BUILD-PLAN.md` section 12):
- **Recovery.** The previous attempt at this session crashed: the whole WSL VM restarted at about 21:45 during a live
  smoke run (`e2e/s1/out/d18-smoke`, output empty). Left behind and found: the clippy fixes uncommitted on `stage/s1`, clippy
  already added to the `csrs-rust-i686` image, `scripts/clippy.sh`, and the `csrs-s1` Docker network (removed).
  Details in `docs/headless-browser-memory.md` (addendum, session 12).
- **Clippy (D18, decision 4).**
  - `clippy` 0.1.100 for the pinned Rust 1.100.0 in `csrs-rust-i686`; `build-image.Dockerfile` installs it.
  - `scripts/clippy.sh`: the workspace for the host target and the i686 crates, `-D warnings`: **clean**.
  - Checked that the `clippy.toml` bans in `csrs-math` and `csrs-pmove` fire: a throwaway probe using `f32::sin` and
    `f32::mul_add` was rejected in both crates, then deleted.
  - `test-math.sh` and `test-pmove.sh` leave the lints to `clippy.sh`. Tests unchanged after the fixes: workspace on
    x86_64 and i686, `test-pmove.sh` and `test-math.sh` (x86_64, i686, wasm32), and `s2-parity.sh` (21,346 of 21,346
    strict calls exact, only the 6 known x87 divergences, wasm identical).
  - The fixes in `csrs-game-thin` are type-level: the `VisSet` newtype for the engine's visibility-set pointer, and
    `is_none_or`. A live re-run of the library after them was not repeated, because that run is the one that
    coincided with the VM restart. The behaviour is unchanged by reading and by the unit tests [inferred for the live path].
- **S1 and S2 closed (decision 1).** `docs/s1-results.md`, `docs/s2-results.md` and `BUILD-PLAN.md` now state:
  - prediction consistency was measured (0 corrections), and is not a visual confirmation of no rubber-banding;
  - `TeamInfo` and `ScoreInfo` differ in one context, the `MSG_ONE` at HUD init (`CT` / team 2 where ReGameDLL sends
    `UNASSIGNED` / team 0). The other 4 of their 6 occurrences, and every occurrence of the other six messages, are
    byte-identical.
- **Hygiene.** `.gitignore` now covers `csrs-a0-stage/` (403 MB) and `csrs-a0-stage-removed/` (1.9 MB) in the repo
  root: staged assets, which is game data. `csrs-a0-stage/` is the only staged tree on this machine and the browser
  harnesses' `STAGE`, so it stays. `play-local.sh` defaults to `~/csrs-a0-stage`, which does not exist.
- **S3 started** on `stage/s3` (from `main` at `70803ff`). Task 1 committed (`5624ee7`): `crates/csrs-capture`
  (byte-transparent capture proxy, 12 tests) and `e2e/s3/capture.sh` (two browsers on the original ReGameDLL through
  the proxy, with a memory watchdog). **Next action:** the first reference capture,
  `GAME_DATA=~/code/csjs/website/public/game-data STAGE=~/code/csjs-rs/csrs-a0-stage VALVE_ZIP=~/code/csjs/website/public/valve.zip e2e/s3/capture.sh cap1`.
  If the session dies during it, check `uptime`, remove the `csrs-s3` network and containers, and read
  `private/s3/cap1/mem.log`.

Answered by D18 (the session 11 questions): S1 reviewed and accepted with its limits; merge approved, no push; next is
S3 without extending S1; clippy approved.

Session 11 (2026-12-08), after your decisions (D17, `BUILD-PLAN.md` section 12):
- **Before S1.**
  - Sessions 9 and 10 were committed as `df6b123` after tests, hygiene and a diff review. The D17 docs were committed as
    `af46da1`: `BUILD-PLAN.md` (S2 status, S1 tasks amended, git rule 7), `docs/world-query.md` (as built),
    `docs/pmove-format.md` (hidden-counter audit), `docs/licensing.md` section 4 and `NOTICE`.
- **S1** (`docs/s1-results.md`):
  - **`crates/csrs-abi`** (D1): ABI types and tables, 711 generated layout assertions (i386 = wasm32), 51 constant checks.
    `csrs-pmove` and `csrs-spy` use it. S2 parity was re-run after the move and is unchanged: 21,346 of 21,346 strict-reference
    calls exact, wasm identical.
  - **`crates/csrs-game-thin`**: all 50 `DLL_FUNCTIONS`, `csrs-pmove` with live cvars, stamina rejected, process-lifetime
    movement state, `catch_unwind` at every entry point, validated edicts and counts. `unsafe` code is in `lib.rs` and `engine.rs` only.
  - **Live** (unmodified engine and browser client, de_dust2):
    - joins in 7 s; health HUD; `status` lists the player;
    - **300 s of movement: 0 prediction errors, 0 teleports** (18,043 frames). The ReGameDLL session with the same input
      also had 0 errors. A positive control (the engine lifting the player by 10 and 100 units) is seen in every run;
    - golden messages: 6 of 8 byte-identical in every occurrence; `TeamInfo`/`ScoreInfo` differ contextually at HUD init (wording refined in session 12);
    - the client copes without the game's delta encoders.
  - **Fixed after the comparison**: the CS rules' movement cvars (`sv_accelerate 5`, `sv_friction 4`, `sv_stopspeed 75`;
    `sv_gravity 800`, `sv_maxspeed 900`, `sv_stepsize 18`). The engine defaults had made walking accelerate twice as fast.
  - **Map change**: works and replays exactly across the change (`docs/pmove-format.md` check 5b). The headless browser
    is killed for memory 12-30 s after any level change, with either library (`docs/headless-browser-memory.md`,
    addendum), so the second map was checked for about 10 s.
  - **Tools**: `scripts/build-game-thin.sh`, `e2e/s1/run.sh`, `e2e/s1/golden-check.py`, `e2e/s1/pm-segments.py`. The
    prediction recorder, screenshots and debug verbs were added to `e2e/a0/drive.mjs`.
  - **Docs**: `docs/s1-results.md` (new), `BUILD-PLAN.md` (S1 and S2 status), `docs/pmove-format.md`,
    `docs/headless-browser-memory.md`, `docs/licensing.md` (`csrs-game-thin`), `NOTICE`, `docs/sources.md`.

Your decisions (end of stage S1), answered by D18 in session 12:
1. **Review S1** (`docs/s1-results.md`). Accept the two limits as reported: the map change was checked for about 10 s,
   and rubber-banding was judged from the corrections, not by eye?
2. **Merge** (git rule 7): `stage/s2` into `main` now that its live criterion has passed, then `stage/s1`? And push?
   (Nothing is pushed.)
3. **Next** (the plan's question): S3 (protocol crates), or first extend S1 (weapons, a second player, entity ownership)?
4. Optional: install `clippy` in the build images (a network download inside a container) so lints run routinely.

Open: the headless browser's memory growth (harness, not the server); the client's prediction-only paths and cumulative
drift (S4); `atan2f`, `acosf`, `powf` (when needed); `docs/pmove-format.md` checks 1, 3, 4, 5a and 5c.

Session 10 (2026-12-08), after your approval of `csrs-math` (D16):
- **`crates/csrs-math`.** The Arm port, finished as approved. Golden-value regression tests (55 edge inputs, a 2^20
  stride, and the exhaustive 2^32 test, ignored by default) pass on x86_64, i686 and wasm32 (`scripts/test-math.sh`).
  `experiments/math-parity` tests the crate.
- **`crates/csrs-pmove`.** The translation of ReGameDLL's `pm_shared.cpp`: a `#[repr(C)]` `playermove_t`, the `World`
  trait, `PmState`, `GameInputs`. **`crates/csrs-pmove-dll`** puts it behind `GetEntityAPI` and exports `rgStuckLast`.
- **Parity** (`scripts/s2-parity.sh`, `docs/s2-results.md`):
  - SSE2 reference: 21,346 of 21,346 calls exact, natively and in wasm32.
  - x87 recordings: only the 6 known path divergences.
  - Per-call reports identical to the SSE2 C library's on every recording.
  - The library imports no math functions.
- **Unexercised paths** checked against the C by reading. One fix came from it: the stuck-offset index is now computed
  as `size_t`, which matters only after 2^31 retries.
- **Tests.** `scripts/test-pmove.sh`: a source scan, and a synthetic two-plane course whose pinned digest is equal on
  x86_64, i686 and wasm32.
- **Tools.** pm-replay feature `rust-pmove` (the Rust library linked in for Emscripten), `scripts/build-pmove-wasm.sh`,
  `RUST=1 scripts/pm-replay-wasm.sh`.
- **Docs.** `docs/s2-results.md` (new), `BUILD-PLAN.md` (S2 status, D16, layout), `docs/math-functions.md` (approved),
  `NOTICE` (derived code: `csrs-pmove` from ReGameDLL, `csrs-math` from Arm), `licenses/regamedll/LICENSE` (new, MIT
  text), `experiments/math-parity/README.md`, `docs/sources.md`.

Open (not blockers for S2, D16): the client's prediction-only paths and cumulative drift (S4); `atan2f`, `acosf`, `powf`
(when needed); S2 criterion 3 (met in S1, session 11).

Session 9 (2026-12-07):
- **Commit** of the 31 session 8 files (your decision 1): `2ca37fd`, hygiene clean.
- **Primary strict reference (your decision 4).** C1-C4 recorded with the SSE2 library **and** the SSE2 engine
  (`e2e/s05/out/sse2full-cov-*`, label `sse2-lib+sse2-engine`). Streams valid, v1 = v2 in all 21,342 `PM_Move` calls, and the
  SSE2 library replays them bit for bit (21,346 of 21,346 calls). The x87 library on them: 4 path differences, all with the
  duck-completion signature of session 8 (query 3: `PM_TestPlayerPosition` in the SSE2 run; seq 1715, 5019, 7920 in C1,
  1309 in C2). The x87 goldens are untouched: 17 of 17 hashes match.
- **Math functions** (`experiments/math-parity/`, `docs/math-functions.md`):
  - movement calls only `sincosf` (130,050 calls, counted by an LD_PRELOAD shim);
  - glibc 2.36's `sinf`/`cosf`/`sincosf` (i386, the server's) equal Arm optimized-routines upstream and a throwaway Rust port
    of it on all 2^32 inputs;
  - 64-bit glibc differs on 12/22 inputs on this CPU (its FMA variant);
  - the Rust `libm` crate and the client's musl differ on about 0.7% of inputs.
  - wasm: the port and Arm's C give the same digests on wasm32 as on i686. Emscripten's musl and the deployed
    `xash.wasm` exports equal the Rust `libm` crate on every input. `powf`: Arm = glibc = deployed on 2^28 samples.
- **Client parity** (`experiments/client-parity/`, your decision 3: Emscripten 4.0.23 pinned by digest):
  - the client's movement code computes exactly what the SSE2 server computes, apart from the libm. Native SSE2: 21,343
    exact plus 3 texture-name buffer byte cases. Wasm: 113 numeric calls, all from musl's `sinf`/`cosf`, no path differences;
  - wasm and native-with-musl reports are byte-identical, call by call;
  - the client build was reproduced byte for byte (`__DATE__` pinned), and its movement objects are the ones replayed.
- **Tools**: pm-replay builds for `wasm32-unknown-emscripten` (static library, varargs callbacks); `fpenv` handles wasm;
  `scripts/pm-replay.sh` takes `PM_REPLAY_DOCKER`; `scripts/pm-replay-wasm.sh`.
- **Docs**: `docs/math-functions.md` (new: findings and proposal), `docs/float-determinism.md` (Math library, Client),
  `refs/README.md`, `BUILD-PLAN.md` (S2 status, D15), `docs/sources.md`, `NOTICE` and
  `licenses/arm-optimized-routines/LICENSE`.

Open then: your approval of `csrs-math` (given 2026-12-08, D16); free-run drift, the client's `server == 0` paths and
the live prediction check (S4); `atan2f`, `acosf`, `powf` (deferred, D16).

Session 8 (2026-12-07): S2 references built (D14), committed in `2ca37fd`: x87 and SSE2 reference builds, instruction
census, pm-replay, re-ask of world queries, `experiments/libm-parity/`, `docs/float-determinism.md` rewritten.

Session 7 (2026-12-07): **A0 signed off by you (2026-12-07). Stage S0.5 (spy shim) closed**, including D12 (every
world query in `PM_Move`, format v2) and D13 (movement coverage before closing): `docs/s05-results.md`, `docs/golden-messages.md`,
`docs/pmove-format.md`, `docs/world-query.md`, `docs/movement-coverage.md`, `docs/float-determinism.md`; the headless-browser
issue stays open as its own item in `docs/headless-browser-memory.md`. Not yet committed, branch `stage/a0`.
Decisions this session: D12, D13. A0: every exit criterion met, locally and on R2 (`docs/a0-results.md`).
Decisions in session 6: D8 (local first), D9 (R2 with the `cf` CLI), D10 (keep gzip), D11 (Rust version's page on `<site-origin>`).

Session 5 (2026-11-29, superseded by D8 and D9): **A0.5 prepared; plan amended 2026-11-29 (section 4b: CORS through the shared cache, 7e checks use GET and test it), and scripted:
`scripts/a0-hosting.sh` (plan section 0; tested offline against a mock API only). Owner actions not yet run.**
The study (sessions 1-2) is complete on `main`: `1655192`, `0fe2aa7`, plus your `bc68c7f` (BUILD-PLAN.md).

## Stage S0.5 progress (`BUILD-PLAN.md`, stage S0.5)
| Task | State |
|---|---|
| Layout | `crates/csrs-spy/layout/run.sh` measures the i386 `playermove_t` offsets the recorder reads (clang to LLVM IR against the engine headers, as `experiments/abi-layout`): size 325,072, `cmd` at 283,736, `numtouch` 283,788, `physinfo` 324,592, `movevars` pointer 324,848, `movevars_t` 160 B, `pmtrace_t` 68 B |
| Spy library | `crates/csrs-spy` (i686 cdylib, built by `scripts/build-spy.sh` in a local `csrs-rust-i686` image). Exports `GiveFnptrsToDll`, `GetEntityAPI2`, `GetEntityAPI`; links a placeholder `cs_server.so` so ReGameDLL is a `DT_NEEDED` dependency (rpath `/csjs`), which lets the engine's class-name `dlsym` (`sv_game.c:1064`) and `Server_GetPhysicsInterface`/`GetNewDLLFunctions` lookups fall through to it. 159 counting trampolines (generated assembly, PC-relative, no text relocations); typed hooks for `MessageBegin/End`, the 8 `Write*` and `RegUserMsg`; `PM_Move`, `StartFrame`, `ServerDeactivate` wrapped. 6 host tests |
| Load test | unmodified engine, `-dll` the spy, `de_dust2`, no clients: loads, wraps the table, 43 of 159 slots used during map load |
| Scripted session | `e2e/s05/run.sh`: two headless clients (T, CT) on the A0 harness. Four runs; run 4 meets the plan (join, buy, walk, jump, duck, shoot, reload, three rounds ended by time). Runs 1-3 found three driver bugs (console commands dropped while the console is closed; buys before the restart or outside the buy zone; `_` in cvar names). Logs in `private/s05/session4/` |
| Exit: census | 75 of 159 slots used, 1.1 M calls; table and the 84 unused slots in `docs/s05-results.md` |
| Exit: golden payloads | the eight slice messages with ids, sizes, framing, field layouts (paraphrased) and wire bytes in `docs/golden-messages.md` |
| Exit: PM_Move | 11,849 records of 1,772 B (state before/after, `usercmd_t`, move vars, physinfo, hulls; no physents, no trace results) |
| Report | `spy-report` (bin in the crate): census, golden payloads with wire bytes (encoding from `sv_game.c:2717-2830`, `net_buffer.c:441`), `pmove.bin` summary |
| World queries (D12) | format v2 `pmove-v2.bin` (`src/pmq.rs`, `src/ffi_pm.rs`, `docs/pmove-format.md`): all 30 `playermove_t` callbacks hooked for each `PM_Init`/`PM_Move` (console callbacks via assembly stubs, `*Ex` filters wrapped), entity lists, `rgStuckLast` before every call, client commands. Run 5: 12,427 calls, 78,098 queries, stream valid, identical to v1 in every call, all 53,293 trace entity indices valid. Ladders and stuck handling, not exercised by run 5, are covered by C1-C4 below |
| Design | `docs/world-query.md`: one interface, three backends (C engine through FFI, recorded replay, native Rust); replay deferred to S2 and not a substitute for map-based tests |
| Coverage director (D13) | `crates/csrs-spy/src/director.rs` + `ffi_director.rs`: scenario files (`e2e/s05/scenarios/*.scn`) drive fake players created with `pfnCreateFakeClient`, joined through the game's own path, moved by `pfnRunPlayerMove` (the `SV_RunCmd` path of a network client) in 10 ms commands; teleport, push, base velocity, `use`, `kill`, segment marks (new chunk `MARK` 0x41). Runner `e2e/s05/scenario.sh`: no browser, no network, about a minute of server time per session at most |
| Coverage sessions | C1 `de_dust2` (12,036 calls), C2 `de_nuke` ladders (2,118), C3 `as_oilrig` deep water and elevator (3,170), C4 `de_aztec` shallow water (3,919). Every stream valid, v1 = v2 in every call, every trace entity index valid |
| Coverage matrix | `spy-report --coverage-only` (rules in `src/coverage.rs`) and `docs/movement-coverage.md`: all `PM_PlayerMove` branches except water jump, dead player, train driving and the `NONE`/`TOSS`/`BOUNCE` movetypes; 19 of the 20 callbacks ReGameDLL references called (the 20th, `PM_Particle`, is unreachable); the other 10 are never referenced. Gaps listed with reasons, confirmed vs assumed |
| Hidden counters | `experiments/s05-hidden-counters/`: the model for `rgStuckCheckTime` and `iSkipStep` predicts every recorded use (1,283 stuck checks, 16 wading steps); the time must be rounded to `float`. S2 verification plan in `docs/pmove-format.md` |
| Floating point | `docs/float-determinism.md`: ReGameDLL and the engine compute on x87 (verified with the build flags in GCC 12.2); differences to Rust listed; strict comparison kept, an SSE reference build and a diagnostic mode planned for S2 |
| Git hygiene | the 42 changed or new files are source, docs and scenarios only (largest 36 KB); `scripts/hygiene.sh` clean on them (checked through a temporary index) and on all tracked files; `private/`, `e2e/s05/out/`, `e2e/a0/{out,work}/`, `target/`, experiment outputs confirmed ignored |
| Observation | headless browsers slow down after firing and are OOM-killed (or hang) after 2-3 minutes; server unaffected. `docs/headless-browser-memory.md`. Harness hardened (driver deadline, named containers) |

## Stage A0 progress (`BUILD-PLAN.md` section 7, results in `docs/a0-results.md`)
| Task | State | Commit |
|---|---|---|
| A0.0 sign-on timeout probe | done: the server's `sv_connect_timeout` (60 s) drops a held sign-on 61 s after the WebSocket opens; with 180 s, a 120 s hold works | `3c65737` |
| A0.1 `csrs-assets scan` | done: 12 tests on synthetic data; real data gives 5,095 files and 761,972,562 B, identical to `valve.zip` | `a85c247` |
| A0.2 `deps <map>` | done: identical to the experiment on `de_dust2`/`cs_office`; all 150 maps parse with every texture resolved; `goldsrc-rs` evaluated (agrees on 150/150 maps, not adopted) | `4ed6528` |
| `sv_connect_timeout 180` (your decision) | patch in `patches/csjs/`, verified by mounting it in the probe (120 s hold playable). **Applied by you** in the fork: `0a99082` on `main` (only `server.cfg`, same change as the patch file); `csjs-public-server:latest` rebuilt (`5c40287b958b`), its `/csjs/cstrike/server.cfg` checked identical to the committed file | patch file `4ed6528`; fork `0a99082` |
| A0.3 `trace`, `sets`, `plan-upload` | done: 25 CS maps traced; `global` 499 files / 47.2 MB and the `de_dust2`/`cs_office` sets identical to the study; upload plan 4,887 objects, 54.2 % stored size with gzip; 35 tests | `629bc36` |
| CDN compression check | done: Cloudflare compresses none of our types by default; your default applies (gzip compressible types, MP3 as is); keys without extension may need a Cache Rule (A0.5) | `792e8e0` |
| A0.4 manifest format 1 | done: `schema/manifest-v1.schema.json`, `build` field, `stored`/`stored_size` optional; 42 tests; checked with Python `jsonschema` | `792e8e0` |
| A0.5 hosting, R2 (D9) | **done**: bucket, custom domain, CORS, cache and header rules; 4,889 objects uploaded and checked; browser visits from R2 pass (see Cloudflare section and `a0-results.md`). The session 5 curl script stays parked | `b560e32`, this session |
| A0.5 local hosting (D8) | `csrs-assets serve`: serves the staged `a/` and `m/` keys with the R2 plan's headers plus CORS, logs each request with bytes sent; 52 tests (45 + 7: serve over loopback, `apply_base`) | `95af123` |
| A0.6 loader | fork clone `private/csjs-fork`, branch `a0-loader`: `asset-store.ts` (IndexedDB by SHA-256, LRU that never evicts base/global), `manifest-assets.ts`, `server-info.ts` (`info` query to prefetch the server's map), wiring in `client.ts`/`persistence.ts`, website asset URL setting. Mixed-case font name bug found in the browser run and fixed; client tests 63/63; `persist()` asserted, timing flake fixed. **`run.sh visits` passes**: first visit 59.3 MB / 14.0 s vs `valve.zip` 421.9 MB / 28.1 s; second visit 0 B; `changelevel cs_office` 40 files / 8.9 MB, exactly as predicted; corrupted entry re-fetched | fork clone `f6672d2`, `bffad43`, `ca57f7b`, `e313ee7` |
| A0.7 base set | `csrs-assets` `base` step (`sets.rs`: folds a recorded client-only list into `sets.base`); harness `e2e/a0/` written. First `run.sh trace` crashed the session (see below); **re-run with a 5 GiB browser cap passed**: playable at 28.1 s on `de_dust2`, 639 files / 117,207,295 B read. **Base set: 124 files, 6.5 MB, then 130 / 6.6 MB with the six shell-casing sounds** (map WADs the engine only indexes excluded; `a0-results.md`) | `95af123`, `e2ebc5c` |
| A0.8 fallbacks | **done**: map-set removal recovered by the server-precache fallback; whole-manifest removal recovered by the engine's `dlfile` over WebSocket (first test of that path); asset server down falls back to `valve.zip` | this session |

## Session 6, Cloudflare (D9; your approval 2026-12-07; all with `cf` 1.0.0-rc.7)
Read first: the project zone had only its e-mail lock-down TXT records and no zone rulesets; the account had two buckets,
one holding the existing site's `valve.zip` (left untouched) and an empty misspelled `csrs-assests` from session 5.
Done, in order:
1. Deleted the empty `csrs-assests` (your approval).
2. Bucket `csrs-assets` (Standard, location chosen by Cloudflare). Public `r2.dev` access stays off.
3. Custom domain `<assets-host>` on the bucket, min TLS 1.2: ownership and SSL active after about 4 minutes.
4. Bucket CORS: GET and HEAD from `<site-origin>` and `http://localhost:8080` (the e2e page), expose `Content-Length`, `ETag`.
5. Zone cache rules (new `http_request_cache_settings` entrypoint): `/a/` and `/m/<build>.json` cached at the edge for 1 year
   (Edge TTL overrides origin, Browser TTL respects origin); `/m/latest.json` never cached at the edge.
6. Zone response header rules (new `http_response_headers_transform` entrypoint): per allowed origin, when the request's
   `Origin` equals it, set `Access-Control-Allow-Origin` to it and `Vary: Origin`; set `Cache-Control` to
   `public, max-age=31536000, immutable, no-transform` (objects), `public, max-age=31536000, immutable` (build manifests),
   `public, max-age=60` (`latest.json`). Needed because `cf r2 objects put` cannot set `Cache-Control` metadata.
   Both rulesets were checked first with `--validate-only` (a deliberately broken rule was refused, nothing persisted).
   The request bodies are in `private/cf/`.
7. One test object: the key keeps literal slashes even though the dry run printed `%2F`; content type as sent; bytes
   through `<assets-host>` identical to the staged file. Edge cache `HIT` after a few requests. **Plan 4b verified:** after a
   request without `Origin` warmed the cache, cache hits still carry the right `Access-Control-Allow-Origin` for each allowed
   origin, and a foreign origin gets none.
8. Bulk upload of the staged tree (`private/manifest.base.json`, build `20261207T111002Z`): 4,888 uploads plus the test object
   in 23 min 51 s with `cf r2 objects put` (3 workers, under the API rate limit), objects first, `m/latest.json` last. 2
   transient errors (HTTP 522, 503), both fine on retry; 0 failures. **Checked:** all 4,889 keys and sizes in the bucket
   equal the staged tree; through `<assets-host>`, the pointer (`max-age=60`, not edge-cached), the manifest (1,071,865 B,
   immutable) and 62 sampled objects (56 gzip, incl. the font and `de_dust2.bsp`) match their SHA-256 and size, with no
   `Content-Encoding`. Not yet done: a browser session against `<assets-host>`.

## Waiting on you
1. Your review of S0.5 (including the coverage work) and the go-ahead to commit it.
2. For S2, when we get there: approval to build an **SSE reference build** of ReGameDLL (same source, `-mfpmath=sse -msse2`; a
   second image built in this repo, the fork untouched), so strict comparisons can separate logic errors from x87 precision
   (`docs/float-determinism.md`).

## Session 6 (2026-12-07)
- Progress review, then **D8** (see Decisions). `BUILD-PLAN.md`: D8 added to section 12, S6b struck, A0.5 rewritten as local.
- Committed session 5 as `d699182`. Everything after that is uncommitted: `BUILD-PLAN.md`, `crates/csrs-assets` (`serve.rs`,
  `sets.rs` base step, `main.rs`, tests), `e2e/a0/` (harness), and the fork clone's `a0-loader` working tree.
- `e2e/a0/`: `prepare.sh` copies the built client into gitignored `work/` and adds a test-only hook to the copy;
  `run.sh <trace|visits|fallback-zip>` runs the unmodified `csjs-public-server`, `csrs-assets serve` and headless Chromium
  (Playwright image) on an `--internal` Docker network; `drive.mjs`, `page.html`, `serve.mjs`. Output in gitignored `out/`.
- **Crash:** the session ended during the first `run.sh trace` (archive path, `valve.zip` loaded in the browser). Output files
  were empty and the `csrs-a0-e2e` network was left behind (the cleanup trap never ran). Cause not verified; likely memory
  (about 400 MB of browser blob storage for `valve.zip`). Recovered from the transcript in a new session; Rust 52/52 and client
  62/62 re-run and passing after recovery.
- **Trace re-run (after recovery):** `run.sh` now caps the browser container (`BROWSER_MEM`, default 5g, swap equal, `--shm-size 1g`
  instead of `--ipc=host`). Result: `valve.zip` served once (421,881,826 B), playable at 28.1 s, visit ended cleanly at 59.4 s,
  browser peak about 1.9 GiB, host stayed above 9 GB available, containers and network removed. The hook saw 5,101 opens, but
  about 4,460 are the archive being written into `/rodir` (0 bytes read); **639 files were actually read** (514 `cstrike`,
  123 `valve`, 2 root `.so`; by type 299 wav, 142 mdl, 76 spr, 40 txt, 38 tga, 31 wad, 4 so, 2 gam, 2 ttf, 1 bsp, ...).
  The base list must use files with bytes read > 0 (or the hook must record read-mode opens only).

## Decisions recorded in session 9
- D15 (2026-12-07): commit the S2 work; SSE2 library + SSE2 engine recordings are the primary strict reference, x87
  recordings preserved; strict comparison, no x87 emulation, no blanket tolerance; the `sinf`/`cosf` choice waits for client
  parity, one shared implementation preferred, a port only from permissive upstream Arm with notices; Emscripten image
  approved, pinned (`BUILD-PLAN.md` section 12).

## Decisions recorded in session 8
- D14 (2026-12-07): IEEE floating point for `csrs-pmove`, three references (x87 original, SSE2, wasm client), strict bit-for-bit
  against SSE2, no x87 emulation without a demonstrated need (`BUILD-PLAN.md` section 12, `docs/float-determinism.md`).

## Decisions recorded in session 7
- D12 (2026-12-07): S0.5 records every world query in a versioned format; replay later, in S2, alongside map-based tests (`BUILD-PLAN.md` section 12).
- D13 (2026-12-07): record-and-replay architecture and the three world-query backends approved; movement coverage gaps closed
  before S0.5 ends, replay and any Rust movement or collision code stay in S2 (`BUILD-PLAN.md` section 12).

## Decisions recorded in session 6
- **D10 (2026-12-07, your decision):** keep `stored: gzip` (answers A0's "ask before continuing"): 59.3 MB instead of 97 MB on
  a first `de_dust2` visit, and the CDN does not compress these types by default.
- **D11 (2026-12-07, your decision):** the game page for the **Rust version** will be hosted on `<site-origin>` in the project
  zone. Nothing is hosted there yet; the CORS and header rules already allow it.
- **D9 (2026-12-07, your decision; amends D8):** R2 hosting for A0.5 is back. Cloudflare work is allowed with your consent
  (project CLAUDE.md), done with the `cf` CLI directly (not Terraform: Terraform cannot use the `cf` OAuth login), in the
  zone you created for this project only. Names in the repo stay placeholders: `<assets-host>` (the bucket's custom
  domain) and `<site-origin>` (the game page); the real names, account and zone IDs are only in gitignored `private/`.
  The other D8 points stand (local play first, S6b and `do-tick-jitter` dropped).
- **D8 (2026-12-07, your decision):** no internet web services for now; running stably on the local machine is the goal. S6b
  (Durable Objects) dropped; A0.5 uses a local static server instead of R2/Cloudflare (plan and script parked); the
  production-tunnel timeout check and the `do-tick-jitter` deploy are dropped. S6 (local wasm build) stays.

Earlier (session 5 and before):
- **History rewritten (2026-11-28, your decision):** the production hostname was in `BUILD-PLAN.md` in five local commits.
  - `git filter-branch --index-filter` on `main` and `stage/a0` only. It rewrote that one blob, using sed rules from a gitignored
    file, so the hostname never appeared on a command line. Commit messages and author fields had no hits, so there was no message filter.
  - Old -> new: `362868d`->`bc68c7f`, `c4cfb5b`->`a85c247`, `5c048eb`->`3c65737`, `876b741`->`4ed6528`, `20e12b1`->`629bc36`,
    `806f2a5`->`792e8e0`. `1655192` and `0fe2aa7` are unchanged.
  - Each new commit differs from the old one only in `BUILD-PLAN.md`; messages, authors and dates are unchanged, and the final
    tree is identical. Then: `refs/original/` deleted, reflog expired, `gc --prune=now`.
  - Verified clean: `git log --all -S` (with and without `-i`), every blob of every commit, every object in the store, and
    `hygiene.sh --all`. The backup bundle (kept outside the repo) and the sed rules were deleted after verification.
  - No remote, nothing pushed.
- **Timeout config for browser tests (your decision):** A0.6-A0.8 browser runs use the production setting, 180 s, which
  `csjs-public-server:latest` now ships (fork `0a99082`), so no mount is needed. The key checks (prefetch path, first visit to
  `de_dust2`) also run once with **60 s**, because the patch is a safety net, not a requirement. Since the rebuild that means
  mounting the original two-line `server.cfg` (without `sv_connect_timeout`) over the image's, or using your
  `csjs-public-server:before-timeout` image. Both results are recorded in `a0-results.md`.

- **D6 confirmed (2026-11-28, your decision):** the A0.6 loader keeps the existing `valve.zip` path as a fallback for **at least
  one release** (`BUILD-PLAN.md` section 12, D6). The on-demand manifest path is the default, and the `.zip` path stays working
  for when the manifest or CDN path fails. It is removed only in a later release, once the on-demand path has proven itself.

## Tools added this stage
- `scripts/cargo.sh`: cargo in `rust:1-bookworm` as your user, offline unless `NET=1`.
- `scripts/a0-hosting.sh`: A0.5 Cloudflare/R2 setup, staging, upload and checks; you run it, with an env file outside the repo.
- `csrs-assets serve` (D8): local stand-in for R2 + CDN. `e2e/a0/`: the local end-to-end harness (session 6).
- `scripts/build-spy.sh` (S0.5): builds `crates/csrs-spy` for i686 in a local image `csrs-rust-i686` (rust:1-bookworm plus
  `gcc-multilib` and the i686 target), offline, as your user. `e2e/s05/run.sh`: the scripted spy session.
- `scripts/hygiene.sh`: checks staged changes. Private patterns go in the gitignored `private/hygiene-patterns.txt`, created
  locally with your hostname.

## Machine state created by this study and stage
- Docker images: `csrs-rust-i686` (S0.5 build image, local only, built from `crates/csrs-spy/build-image.Dockerfile`; remove
  with `docker rmi csrs-rust-i686`), `rust:1-bookworm` (2.24 GB, kept), `python:3.12-slim` (179 MB, pulled for the A0.4 schema check; you will remove it), **`mcr.microsoft.com/playwright:v1.65.1-noble` (3.67 GB, pulled for A0.0;
  keep for A0.6-A0.8 browser checks, or remove with `docker rmi`)**. No containers, volumes or networks left
  (`csrs-a0-probe` was removed after each run).
- Gitignored folders:
  - `target/`: build output and `target/.cargo-home` crate cache.
  - `private/`: `manifest.scan.json` from real data (names, sizes and hashes) and `hygiene-patterns.txt`; from A0.3
    `traces/` (25 raw traces, paths only), `traces.log`, `manifest.stored.json`, `manifest.sets.json`, `upload-plan.tsv`; from
    A0.4 `manifest.scan.json`, `manifest.sets.json` and `manifest.json` regenerated as format 1, `sets.log`.
  - `experiments/a0-signon-timeout/work/`: a client copy and the Playwright driver, about 37 MB.
  - `experiments/a0-signon-timeout/out/`: probe logs.
  - `private/s05/session4/`: the S0.5 corpus of run 4 (golden messages, v1 records; 21 MB). `private/s05/session5/`: run 5 with
    the v2 world-query stream (65 MB). Both contain game data (texture names, `materials.txt` lines): never commit.
  - `e2e/s05/out/` (S0.5 runs: spy output, server and client logs, Chromium profiles with cached game data: never commit).
    Coverage sessions `cov-basics`, `cov-ladders`, `cov-oilrig`, `cov-shallow-water` (about 170 MB together; game data inside:
    never commit). Their coverage reports (counts only) are in `target/cov/`.
  - `private/s05/maps/`: per-map counts and boxes of ladders, water and movers, read from the local map files (game data).
  - `e2e/a0/work/` (client copy, zip.js, Playwright, about 37 MB) and `e2e/a0/out/` (run logs and the Chromium profile, which
    caches game data: never commit; delete with `rm -rf e2e/a0/out`).
  - `private/csjs-fork/`: a clone of the fork, branch `a0-loader` (the A0.6 loader work). `~/code/csjs` itself is untouched.
  - `experiments/map-deps/{out,target}/`, `experiments/goldsrc-rs-eval/{out,target}/`.
  - `private/deps/`: `deps` output from real data (names and sizes). `private/cfg/server.cfg`: the patched config used by the probe.
  - `experiments/rust-gamedll-stub/run.log`.
- Not created by this work, left alone: `csjs-public-server`, `csjs-launcher` and all other images and containers. A0.3's
  `trace` ran `csjs-public-server` (then the pre-timeout build, `965fa9b2f29f`) in `--rm` containers; none are left.
  You rebuilt `csjs-public-server:latest` from fork `0a99082` (`5c40287b958b`), and the old build is tagged
  `csjs-public-server:before-timeout` (`965fa9b2f29f`).
- `~/code/csjs`: at your request a branch `a0-connect-timeout` (`919ef31`, the timeout patch) and image `csjs-public-server:a0`
  were created; both were later removed outside this session. You then committed the timeout patch on the fork's `main` as
  `0a99082` (parent `16f4dbc`). The fork is a clean `main` at `0a99082`. This repo still only reads it.

## Next
1. Commit S0.5 when you ask.
2. Optional, your action: bring the `a0-loader` branch into `~/code/csjs` (see "Handing over the loader").
3. Then S1.

## Handing over the loader
The loader is on branch `a0-loader` of the clone `private/csjs-fork` (your fork's `main` plus 4 commits; `~/code/csjs` is not
modified). To adopt it: `git -C ~/code/csjs fetch ~/code/csjs-rs/private/csjs-fork a0-loader:a0-loader`, review with
`git -C ~/code/csjs diff main...a0-loader`, then merge. Without `NEXT_PUBLIC_CSJS_ASSET_URL` set, the site falls back to
`valve.zip` (one console error); with it set to `https://<assets-host>/`, also add the site's origin to the R2 CORS and header rules.
