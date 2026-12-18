# S4-R remediation matrix

Milestone S4-R (`BUILD-PLAN.md`, D35) answers `docs/s4-independent-completion-review.md` (reviewed commit `c0d23e0`).
Branch `s4/r`. This file maps every finding of the review to its correction, its regression tests and the evidence.

**Status words:** **done** (implemented, tested, evidence below), **partial** (some criteria met; the rest named),
**open** (not started), **owner** (needs the owner), **deferred** (allowed by the review to wait; the reason given).

**Evidence marks:** **[ran]** run in this milestone, with the command; **[read]** read in the source; **[inferred]**
reasoning only; **[untested]** behaviour that no test exercises.

**Closed (D41, 2026-12-17).** The targeted review `docs/s4r-independent-review.md` approved R1-R11 with corrections C1
and C2, both made. R2's community-map round (P3) was **not performed**; it is carried to S5.5. The review's new
findings N1-N12 are scheduled in `BUILD-PLAN.md` S5, "Prerequisites and scheduled findings (D41)". The rows below are
kept as they stood at the review.

## 1. Required corrections (review section 13)

| # | Finding(s) | Status | Implementation | Regression tests | Evidence |
|---|---|---|---|---|---|
| R1 | H1, H2 | **done** (32 clients, not 64: P1, approved, D36) | H1: `csrs-engine/src/signon.rs` `userinfo_changed`, `storable_name` (departure D1). H2: `csrs-engine/src/consistency.rs` `consistency_response` stops at an index that is not a checked resource of the current map, as C does (`sv_custom.c:99-106`); not a departure | `csrs-game-synth/tests/client_safety.rs` (both), `signon::tests::storable_names_are_accepted_with_any_suffix` | E1 |
| R2 | H4 | **partial** (two criteria met; the community-map round needs you: P3, section 6) | `csrs-game` `Query::number_of_entities` and `Context::trace_model`, implemented in `csrs-engine/src/cx.rs` (slots in use; `csrs-world` `sv::trace_model`, which `world_parity` already compares with C's `pfnTraceModel`). Adapter (`csrs-gamedll/src/engfuncs.rs`): slot 35 writes the game's trace result and clears `trace_flags` only when there is a result (C's `SV_ConvertTrace`; no copy to the globals, unlike `TraceHull`), leaves everything untouched for an invalid edict; slot 105. Both log the facts the spy writes (spy hook for 105 added, `csrs-spy/src/ffi_calllog.rs`). Probe profile: `e2e/s4r/probe-map.py` (de_dust2 plus a `game_zone_player` on the buy-zone brush fired every second, and a map-placed `weapon_hegrenade` on every spawn point) | `scripts/gamedll-m1.sh` sessions `probe-dust2-1`, `probe-dust2-2` (C recordings of the probe map, 60 s, compared call for call, both fills); `engfuncs` unit test updated (slot 32 is now the out-parameter stub example). The comparison's host-clock inference (`zbot_ref.rs` `host_clock_start`, an unlogged C quantity) gained a rule from C's own log: a bot C admitted after a candidate clock check and before a refusal run must be admitted in that run too, or the check is not the one; `probe-dust2-1` otherwise got a check too early (E9) | E9 |
| R3 | H3 | **done** (D39): accepted on the bit-exact rewind oracle (E12), the statistical moving-target comparisons against C with simulated latency (E17: round trips 0 to 200 ms, `sv_unlag` 1 and 0, 63 to 146 shots per case, Rust within C at every case), the negative controls (the rewind's effect 0.60 to 0.73 on both servers; an inexact restore caught) and the exact restoration checks (19,124 put-backs bit-exact), in place of the shot-for-shot criterion (P4 approved). Remaining limits, carried into S5.3 and S6 as requirements (`BUILD-PLAN.md`): hitgroups inferred from damage, one run per case, no jitter or packet loss | `crates/csrs-engine/src/unlag.rs`: `SV_SetupMoveInterpolant` (`rewind`, on a `Scene` the engine fills from the client's sent frames) and `SV_RestoreMoveInterpolant` (`restore`, `put_back`), run around every network client's command (`pmove.rs` `run_cmd`); the client's latency at each message (`SV_CalcClientTime`, `snapshot.rs` `client_message_begin`, with the netchan's outgoing sequence); the moving client's lists use the rewound players' true origins and boxes (`SV_GetTrueOrigin`, `SV_GetTrueMinMax`); cvars `sv_maxunlag`, `sv_unlagpush`. The "would rewind" message is removed. Departure D6. `gamedll-m1.sh` now turns glibc's thread cache off (see E12). E17: `csrs-capture` `--delay-ms` (a one-way delay per direction), `csrs-probe` `--interp`/`lerp_msec` and `--strafe`, a bit-exact restore check (`unlag.rs` `restore`, `mismatch`; move log `lc`), `Engine::inject_unlag_restore_fault` (test only) | `csrs-engine` `unlag_oracle` (C's own functions, both builds) and `a_wrong_rewind_is_caught`; `csrs-game-synth` `unlag` (two clients, 0 and 100 ms, `sv_unlag 0`, exact restore); `experiments/unlag-oracle`; `a_restore_that_is_not_exact_is_detected`; `csrs-capture` `delays_each_direction_and_still_forwards_unchanged`; `csrs-probe` `drawn_interpolates_interp_behind_the_client_clock`; `e2e/s4r/lag-matrix.sh`, `lag-hits.py` | E12, E16, E17 |
| R4 | H5 | **done** | `csrs-gamedll/tests/calllog/mod.rs`: the global `COVERED` list is gone; `main_arg_keys` defines per function the keys the argument column is built from (the same branches as `c_arg`), and `part_of_column` decides per key whether it is part of a column; such a fact counts only when that column was compared on that call (an edict `a.e` only when it equals the edict column); a column recorded only by the reference fails ("not recorded by us" asserted 0); every other reference-only key must be in `JUSTIFIED` or the test fails. The adapter now logs `KeyValue`'s `a.cls`, `SetKeyValue`'s `a.val`, `TraceHull`'s `a.s` and `a.e`, `FreeFile`'s `a.name` (null for a null buffer), and spells `SetClientKeyValue`'s and `SetPhysicsKeyValue`'s `a.val` and `TraceTexture`'s `a.e` as the spy does; `SetPhysicsKeyValue`'s key is its argument column. Two keys justified: `MessageBegin`/`MessageEnd` `a.name`, the spy's own label for the type number | `tests/calllog_faults.rs` (7 tests: the control passes; wrong and missing values for the edict, argument and answer columns and for `a.`, `r.`, `r.st.` and time facts; every column missing; the review's `TraceHull`, `TraceTexture`, `SetPhysicsKeyValue`, `SetKeyValue` and `ModelIndex` cases; sequence faults); M1, the level changes and the four zBot sessions in `scripts/gamedll-m1.sh` | E5 |
| R5 | M1 | **done** | `csrs-gamedll/src/game.rs` `ev_cmd_start`: the buffer is a 4-aligned 52-byte image built by `usercmd_bytes` (every byte written, padding zero); the log records the same bytes | `csrs-gamedll/tests/cmd_buffer.rs` (in `experiments/miri/run.sh` through the crate) | E3 |
| R6 | M2 | **done** | `csrs-gamedll/src/navpin.rs` (pins compiled from `refs/upstream/nav-meshes.tsv`: path, size, SHA-256); `engfuncs.rs` `lend()` checks the exact bytes about to be lent and refuses an unpinned `.nav` (the library reads it as missing; a note and a stderr line name it); `Config::allow_unpinned_nav`, `csrs-server --allow-unpinned-nav` | `navpin::tests` (2: pinned bytes pass; one changed byte, another path or size refused), `tests/nav_pins.rs` (2: stand-in), `tests/nav_pins_real.rs` (real library, required inputs), `tests/bots.rs` (the pinned mesh loads) | E4 |
| R7 | M4 | **done** | `csrs-math/src/atan2f.rs`: fdlibm's double `atan2` (FreeBSD msun, after the Rust `libm` crate's port; notices kept, `NOTICE`, `licenses/rust-libm/`) with IEEE basic operations only, rounded once, which is glibc i386's x87 result. Used by `VecToAngles`, `VecToYaw` (`csrs-gamedll/src/engfuncs.rs`) and `matrix_to_entity` (`csrs-world/src/math.rs`). The synthetic game gains a `MOVETYPE_COMPOUND` hinge on the rotating door (`csrs-game-synth`, `synth_hinge`), so the three-target run turns an entity through `atan2f`. Not changed: two test tools' aiming (`csrs-server`'s place-and-face command, `csrs-probe`), not on the game's path | `csrs-math/tests/atan2f.rs` (i686: element by element against glibc on 38x38 edge pairs and 10,485,760 pairs; every target: digests equal to glibc i386's; IEEE special cases); `experiments/synth-run` (three targets) | E6 |
| R8 | M3 | **done** (D40): closed on E20. The difference is the phase between a client's commands and its client frames, not game, angle, animation or hitbox code. With the probe's Nagle-held commands, C's deferred write and Rust's immediate write fix that phase in opposite ways (an experimental Rust mode deferring writes as C does reproduced C's outcome, 3 of 3). With `TCP_NODELAY` probes both servers gave the same counts (`fixangle` 1 after the restart in 5 of 8 runs each, the same head hits in all 16). With the unmodified browser both outcomes occurred on both (3 of 9 restarts on C, 3 of 6 on Rust). The same pose path gives the same head hitbox on both. Immediate transmission is kept as departure D7; the head-aim comparison uses `TCP_NODELAY` and repeated runs. Limits: 3 to 8 runs per setup and 15 browser restarts show that both outcomes occur on both servers; they do not establish equal rates (no equivalence test) | The tools: `e2e/s4/combat.sh` `C_ARGS`; `e2e/s4r/respawn-blend.py` (the victim's `blending[0]`, `gaitsequence`, origin and now `angles` as the shooter received them around the respawn). Result (E15): C sends `blending[0]` 134 or 137, then 255, with `sv_unlag` 1 and 0 alike; Rust 116, then 4 or 11, with R3 and `sv_unlag` 0 alike. `blending[0]` is 255 minus the view yaw relative to the gait yaw (`player.cpp:9095-9149`); `Spawn` resets the gait yaw and origin (`player.cpp:5770-5775`). C's victim entity carries the spawn yaw (255°) for two updates after the spawn; Rust's for one or none (two of the four R3 runs one, the rest none), then the yaw the victim's commands carry (180°); the victim's commands turn at the same time after its connect on both, and both send it the same `svc_setangle`. Next step (for you to schedule): a trace on both servers of the victim's `fixangle` and `angles` from its `Spawn` to the second update after, and when its message goes out. The head-aim windows still differ as before R3 (C: head hits at the 20 s and 26 s facings; Rust: none until 38 s): the server's hitboxes use the blended pose (`animation.cpp:1038`). E18: `csrs-gamedll` `animtrace` (`CSRS_ANIM_TRACE`, `combat.sh ANIMTRACE=1`), the spy's `an` state, `e2e/s4r/r8-trace.py`. E20: `csrs-probe --nodelay`, `--ping`; `csrs-server` `CSRS_EXPERIMENT_DEFER_SEND` (temporary, removed after D40 in `2cef655`; kept in `d0156bd`); bones logged at each hitbox trace (`blend.SetupBones`, spy and animtrace); `e2e/s4r/r8-matrix.sh`, `r8-timing.py`; `e2e/s4/browser.sh` `TRACE`, `T_PROBE`; D40: `e2e/s4/head-aim.sh` sets `--nodelay` by default | `animtrace::tests::the_state_is_the_spys_an_object`; two traces per server, identical within each server (E18). No defect located in game or angle code; `pong_summary_is_median_p90_and_count` | E15, E18, E20 |
| R9 | H6, M5 | **accepted** (D36) | The spike (`crates/csrs-gamedll/tests/mixed_grenade_spike.rs`, ignored unless run by name, and `Engine::with_native`, a diagnostics entry to the native interface between frames), recorded in `experiments/mixed-grenade-spike/README.md`; no layout layer. `BUILD-PLAN.md` S5: the decision (D35), the milestones S5.0-S5.10 and the spike's result. The bot-command contract: `Game::bot_commands` (`csrs-game/src/game.rs`), run by the engine after `StartFrame` for a native game (`csrs-engine/src/phys.rs`), written up in `docs/bot-commands.md` with its two differences from C | `csrs-game-synth` `bots` `a_native_bot_walks_by_the_bot_command_contract`; the spike, three variants | E13 |
| R10 | M6 | **done** | (1) `refs/recordings.tsv` pins every file of the 25 recordings the comparisons read (`scripts/pin-recordings.sh add`; only added, never rewritten), with the engine and library hashes of each folder's `reference.txt`. The real-library tests read a recording only by its pinned hash (`calllog/mod.rs` `read_pinned`, used for the call log, `seed.txt` and `console.txt`) and assert that the library they load made it (`assert_recorded_with`); `gamedll-m1.sh`, `s3-replay.sh`, `s4-replay.sh` run `pin-recordings.sh check` first. (2) `dust2-sse2-1`: a bot session recorded with the SSE2 library (`GAMELIB=` in `e2e/s4/zbot-ref.sh`, which now names the library in `reference.txt` and in the spy's label), compared with the SSE2 library. (3) `levels-bots-1`: `de_dust2`, `changelevel cs_office` with four bots (`LEVELS=`); `zbot_ref.rs` replays any number of maps (each load and its frames compared apart, split where C splits, at the level change's depth-0 `ServerDeactivate`); the host-clock inference goes on across the change, the last check before the new map found as the first start is (`Engine::set_cmd_times_reset`, C's `static lastreset`), and a run may be covered by a check before it (one bot's window cut by a five-frame gap). (4) `csrs-server --replay` refuses a recording cut short or made with other arguments (`record::replayable`); `s4-replay.sh` builds the server before replaying and stops if the build fails | `calllog_faults` `an_unpinned_or_truncated_recording_is_refused`; `csrs-host` `record` test (cut short, other arguments); `gamedll-m1.sh` sessions `dust2-sse2-1`, `levels-bots-1` | E10 |
| R11 | H3, H4, H5, M1, M2, M4, M11 (documents) | **done** (pending your check) | Corrected in place, old text struck through: H3 `s4-exit-report.md` (lag compensation affects every player); H4 `s4-coverage.md` slots 35 and 105 ("on no stock map" understated); H5 `s4-results.md` (facts uncompared without justification); M1 `s4-results.md` 9-3 item 6 (with R5) and `STATUS.md` ("Fixed on the way: the usercmd's padding bytes"); M2 `s4-exit-report.md` and `zbot-audit.md` (with R6) and the `s4-results.md` note on pinned meshes; M4 `s4-exit-report.md`, `math-functions.md`, `s4-results.md` 9-3 item 1; M11 `s4-exit-report.md` (two rows), `STATUS.md`, `s4-results.md` 9-6, `zbot-audit.md` | (documents) | grep for each statement the review cites |

## 2. Additional work (D35)

| # | Item | Status | Implementation | Tests | Evidence |
|---|---|---|---|---|---|
| A1 | Network bounds (M7 part): queued replies, fragments, unfinished upgrades, closing peers; local-only default | **done** | `csrs-host/src/ws.rs` (queue limit for pongs, 64 pending upgrades and a 10 s handshake deadline, a 5 s closing deadline, frames above `NET_MAX_FRAGMENT` refused at their length); `csrs-ws/src/parse.rs` `Parser::with_max_message`; `csrs-netchan/src/chan.rs` (per-stream fragment cap); `csrs-server` listens on 127.0.0.1 by default. Departures D2-D5 | `csrs-host` `ws::tests` (4), `csrs-netchan` `a_server_holds_at_most_one_message_of_fragments_per_stream` | E2 |
| A2 | Exposure requirements document (M7, M8, review 14) | **done** | `docs/network-exposure.md`: E1-E15 mandatory before untrusted clients | (document) | E2 |
| A3 | Valgrind on a real bot session | **done** | `experiments/valgrind/run.sh bots` (`BOT_DATA`: the zBot profile mounted read-only, `csrs-fs-stdio` built first); result and classification in `experiments/valgrind/README.md` | `tests/bots.rs` under memcheck | E11 |
| A4 | Required-input suite reports executed and skipped tests (M12) | **done** | `scripts/test-all.sh`: (1) the workspace tests without private inputs, each input-needing test that skips writing itself to `$CSRS_SKIP_LOG` (`csrs_gamedll::report::skipped`, the synthetic game's `common::skipped`, the delta oracle's `skipped`), so the summary separates executed from skipped; (2a) the synthetic game on real maps and the delta oracle with their inputs and `CSRS_REQUIRE_INPUTS` (a missing input fails); (2b) `scripts/gamedll-m1.sh`. `--no-fail-fast`, so one failure hides no later skip. The game-synth and delta tests now honour `CSRS_REQUIRE_INPUTS` | the script itself (E8) | E8 |
| A5 | `csrs-fs-stdio` corrections (L1, unsafe entry, working-directory warning) | **done** | `csrs-gamedll/src/fs.rs` `private_dir`: the folder the library is copied into is created by the call itself (mode 0700, never an existing path; the next free name from a per-process counter); the module documents that loading changes the process's working directory for the length of the call. `csrs-fs-stdio` `csrs_fs_install` is `unsafe extern "C"` with its safety contract (it stores the caller's function pointer) | `fs::tests::the_folder_is_new_private_and_never_one_that_exists` (a folder planted under the next name, holding a fake library, is skipped; both folders 0700 and empty); `tests/hostages.rs` with the improved hostages (the real library through the copied file system) | E7 |
| A6 | The e2e scripts behind the capture proxy (found at D37; the owner asked for smoke coverage, D38) | **done** | `combat.sh`, `rounds.sh`, `library-probe.sh` listen on the private network (`374478d`); their build step now really builds `csrs-capture`'s binary (a `--bin csrs-probe` filter applied to both packages had left the proxy stale, `0a54b6d`); `csrs-probe` answers WebSocket pings (the C listener hangs up 310 s after a connection's start without the pong, `ec6a3fd`) | `e2e/s4r/docker-net-smoke.sh`, step 3 of `scripts/test-all.sh`: each script briefly against the Rust server; fails unless every client got into the game and the capture's netchan verifier passed | E19 |

## 3. Every other finding

| Finding | Disposition | Status |
|---|---|---|
| M7 (rest: password, authentication, `Origin`, per-address and rate limits) | Documented as mandatory before exposure (`docs/network-exposure.md` E1-E7); the message limit is done (A1) | documented |
| M8 crafted map memory | Documented as mandatory before accepting maps from strangers (`docs/network-exposure.md` E9) | documented |
| M9 cached CZ objects | Owner action O2 (cloud) | owner |
| M10 content-based release audit | Before a public release (review 12.3) | deferred |
| M11 "nothing uploaded" | R11: corrected in place (see R11) | done |
| M12 silent skips | A4 | done |
| L1 | A5 | done |
| L2-L11 | When the code is touched in S5 (review 14) unless fixed on the way | deferred |
| O1 manual session | Owner: PT phase 2 completed manually, 15 of 15 items (D37, `docs/playtest-pt2.md` Result). Outstanding: the intermittent movement anomaly (`docs/pt2-movement-anomaly.md`) | done, anomaly open |
| O2, O3 cloud actions | Owner | owner |

## 4. Intentional departures from the C reference

Each is a place where the Rust engine deliberately does not reproduce the inherited C behaviour. Parity does not
require reproducing a denial of service (D35). D1 to D6 refuse a fault C allows. D7 is not a fault: it is a timing
difference kept for its lower latency (D40).

| # | C behaviour | Rust behaviour | Why | Where |
|---|---|---|---|---|
| D1 | `SV_UserinfoChanged` (`sv_client.c`, the duplicate-name `while( 1 )`) retries a name that `Info_SetValueForKey` refuses (`..`, `\\`, `"`, or too long) for ever | When the numbered name is refused, the base name is made storable once (no `\\` or `"`, `..` collapsed to `.`, at most 120 bytes, `unnamed` if empty) and numbering continues. A name C accepts is numbered exactly as in C | A client could hang the server (H1) | `csrs-engine/src/signon.rs` |
| D2 | `Netchan_Process` keeps every incoming fragment buffer until its stream completes (up to 8,192 per stream, each up to a datagram) | A server channel holds at most `NET_MAX_MESSAGE` bytes per stream; a stream past it is discarded. Client channels are unchanged | Fragments that never complete grew memory 1:1 with traffic (review 3.2). An honest client never sends more: the engine refuses a larger assembled message anyway | `csrs-netchan/src/chan.rs` |
| D3 | The listener answers every ping; its queue limit counts datagrams only (`net_websocket.c:173-181`) | A pong that would take the connection's queued output past 512 KiB closes the connection | Unread pings grew memory without bound (review 3.2: 388 MB) | `csrs-host/src/ws.rs` |
| D4 | Connections that never finish the upgrade, and closing connections, are held while bytes keep arriving or until flushed | At most 64 in the request phase, each released 10 s after accept; closing connections released after 5 s | 450 unfinished upgrades and 64 closing peers were held indefinitely, and new clients refused (review 3.2) | `csrs-host/src/ws.rs` |
| D5 | Messages are accepted up to the WebSocket library's limit, then checked against `NET_MAX_FRAGMENT` | A frame or message above `NET_MAX_FRAGMENT` is refused as soon as its length is read | The parser buffered up to 16 MiB per connection (review M7) | `csrs-ws/src/parse.rs`, `csrs-host/src/ws.rs` |
| D6 | `SV_RestoreMoveInterpolant` (`sv_pmove.c:836-875`) skips a rewound player moved by no more than `ON_EPSILON` (0.1 unit) on every axis, skips every player when the moving client is no longer eligible after its command, and skips one whose own client is no longer spawned | Every player the rewind moved is put back exactly, unless the game moved it during the command (as in C). The game is still asked at the restore, as C asks | Each skip leaves a player displaced for good: up to 0.1 unit per command of every lag-compensated client, so a slow or standing player drifts toward where others saw it. The oracle shows the C skip (E12) | `csrs-engine/src/unlag.rs` `put_back`, `restore` |
| D7 | `NET_WebSocketSend` only queues a frame; the listener writes it while servicing the socket during the next frame's packet read (`NET_GetPacket`, `net_ws.c:1497-1500`; `SV_ReadPackets`, `sv_main.c:773`). A reply leaves about one server frame after it was built (10 ms at `sys_ticrate 100`) | A frame is written to the socket when it is built (`WsTransport::send` flushes at once). Which frames build a client's update is unchanged (C `sv_frame.c:838-888`, Rust `net.rs:711-750`) | Lower latency, measured (E20; WebSocket ping round trip with `TCP_NODELAY` probes, median of per-probe medians, then 90th percentile): Rust 1.2 and 2.2 ms, C 6.5 and 11.0 ms; Rust deferring as C does 5.5 and 9.8 ms. Timing-dependent difference: the phase between a client's commands and its updates differs, so an outcome that depends on it can differ for the same client timing. Example (R8): whether the first command after a round-restart spawn still sees `fixangle`. Clients whose commands are released by the server's packets (the probe with Nagle) got different outcomes on each server. Clients whose commands arrive at any phase (`TCP_NODELAY` probes, the browser) got both outcomes on both servers in E20's samples. The same commands and frames give the same pose and hitboxes | `csrs-host/src/ws.rs` `send`, `flush` |

## 5. Evidence log

**E20 (R8, option (c): TCP buffering against the engines' transmission scheduling), 2026-12-16** [ran, read]
- **Setup:**
  - The head-aim session of E15 and E18 (`WEAPON=m4a1 e2e/s4/head-aim.sh`), run by `e2e/s4r/r8-matrix.sh`.
  - Three server setups:
    - **C:** the game library behind the spy;
    - **Rust:** immediate writes;
    - **Rust, deferred:** the experimental `DEFER_SEND=1` (`CSRS_EXPERIMENT_DEFER_SEND`), which holds every write until
      the next frame begins, as C's listener does (`ws.rs` `defer_send`, `release_deferred`; test
      `deferred_send_writes_only_when_released`). Removed after the decision (D40, `2cef655`); the code is in `d0156bd`.
  - Two probe settings, the same for every probe of a run:
    - **Nagle:** as before;
    - **`--nodelay`:** `TCP_NODELAY`.
  - Every probe also sent a WebSocket ping each second (`--ping`).
  - 33 runs: C Nagle 8, C `--nodelay` 8, Rust Nagle 3, Rust `--nodelay` 8, deferred Rust 3 of each. The 4 runs of E18
    (Nagle, no pings) count as well, and 6 browser sessions (below).
- **Measured per run:** `e2e/s4r/r8-timing.py`, reading the capture, the server trace (spy or animtrace) and the probes.
  - **Command arrival** (proxy times): how long after the server's last packet each command arrived.
  - **Turnaround:** from a command to the first server packet acknowledging it.
  - **Processing:** whether the victim's commands ran in a frame that also built its client frame.
  - **The respawn:** `fixangle` at the first command after the round-restart spawn, and the first PostThink yaws
    and blends.
  - **Hitboxes:** the victim's head hitbox at each shot. Both engines route hitbox traces through the library's
    `SV_StudioSetupBones` (C `mod_studio.c:400`; Rust `blend.rs`). The bones are now logged on both (`blend.SetupBones`:
    the spy's wrapper and animtrace), and the head box comes from urban.mdl (group 1, bone 7).
  - **Headshots:** the windows that registered a head hit.
- **TCP buffering [ran]:**
  - With Nagle, on every setup, the victim's commands reach the proxy a median 0.1 ms after a server packet (90-95%
    within 2 ms; 99-100% without pings, E18). The kernel holds each command until the server's next packet brings the
    acknowledgement.
  - With `--nodelay`, the median is 9.4-10.3 ms and 9-11% fall within 2 ms, as expected for commands sent on the
    probe's own 60 Hz clock against 50 Hz updates.
  - With Nagle the turnaround is quantised to the next update, about 19.8 ms on every setup, so it hides the engines'
    difference. With `--nodelay` it is about 10 ms on every setup.
- **Transmission scheduling [ran, read]:**
  - Pong times with `--nodelay` (median of the per-probe medians, then the 90th percentile):
    - C: 6.5 ms and 11.0 ms;
    - Rust: 1.2 ms and 2.2 ms;
    - Rust deferred: 5.5 ms and 9.8 ms.
  - The deferred mode therefore services the socket on C's schedule (once a frame, `net_ws.c:1497-1500`). Immediate
    Rust answers within its loop's 2 ms sleep. With Nagle the pings are held too, so those figures are not used.
  - Share of the victim's commands that run in a frame that built its client frame (medians), with Nagle: Rust 0.99,
    C 0.41, Rust deferred 0.03. With `--nodelay`: 0.49 to 0.50 on all three.
  - So Nagle plus the server's write timing fixes the phase between a client's commands and its updates. Without
    Nagle the phase is spread evenly.
- **The respawn and headshots [ran]:** `fixangle` at the first command after the round-restart spawn:

| Probe | C | Rust | Rust, deferred |
|---|---|---|---|
| Nagle, with pings | 1 in 3 of 8 runs | 1 in 0 of 3 | 1 in 3 of 3 |
| Nagle, no pings (E18) | 1 in 2 of 2 | 1 in 0 of 2 | |
| `--nodelay` | 1 in 5 of 8 | 1 in 5 of 8 | 1 in 3 of 3 |

  - Four pose paths occur after the spawn, on either server. As first two PostThink yaw/blend pairs:
    - 255/137 then 90/255: head hits at 20 s, sometimes 26 s, and 38 or 44 s;
    - 255/137 then 180/244: head hits at 38 and 44 s;
    - 90/116 then 180/0 (or 90/116 again), and 180/0 then 180/0: head hits at 38 and 44 s.
  - Every one of the 16 `--nodelay` runs registered head hits at exactly 38 and 44 s, on C and on Rust.
  - The 20 s head hit of the original M3 report occurs only in the first path. It needs Nagle-held commands and C's
    deferred write; Rust's deferred mode reproduces it in 3 of 3 runs.
- **Hitboxes [ran]:**
  - Runs that took the same path have the same head hitbox at every shot on both servers, to 0.1 unit.
  - C `--nodelay` runs 4-6 (`fixangle` 1) and Rust `--nodelay` run 2 have identical boxes at every shot.
  - C Nagle runs 4-7 (`fixangle` 0) and Rust `--nodelay` run 1 likewise.
  - C Nagle run 8 (`fixangle` 1) and Rust deferred run 1 differ in one sample by 0.1 unit, taken during a transition.
  - Different paths give different boxes, for example at the 90° facing the head centre is (2.4, -3.9, 22.0)
    against (7.0, -4.4, 20.4).
- **Unmodified browser client [ran]:**
  - `e2e/s4/browser.sh` gains `TRACE=1` and `T_PROBE=1`: a `--nodelay` probe joins the terrorists first, so the game
    commences when the browser picks its class.
  - Settings: `mp_roundtime 1`, `mp_round_restart_delay 2`.
  - Three sessions per server, about 5 minutes each.
  - The session watchdog's memory-stall guard stopped one (C session 1, at 3,937 of 4,000 MB), as designed.
  - Some headless browsers sent few commands (Rust session 2: commands in 140 frames). A restart is counted only when
    the browser's player has commands after it.
  - **Transport:** the browser's commands are not tied to the server's packets. Median 28.5-29.4 ms after the last
    one, 3-4% within 2 ms, the same on both servers. Server packets to the browser come every 59.5 ms (C) and
    59.8 ms (Rust), and turnaround is 28.8-28.9 ms where it could be read. The browser behaves like `--nodelay`.
  - **Round restarts:**
    - C: `fixangle` 1 at the browser's first command at 3 of 9 restarts.
    - Rust: 3 of 6.
    - Both outcomes occur on both servers, with the same pose for each (PostThink 255/134-140 after
      `fixangle` 1, and -105/132-140 after 0).
    - At these counts the rates do not differ (two-sided Fisher exact test, p about 0.6).
- **Conclusion [inferred from the above]:**
  - The R8 difference is not in the game, the angle handling, the animation or the hitboxes. Given the same sequence
    of commands and frames, both servers produce the same pose and the same hitboxes.
  - It comes from the phase between a client's commands and its client frames. With the probe's Nagle-held commands,
    C's deferred write fixes that phase one way and Rust's immediate write the other way.
  - With commands that are not held (`--nodelay`, and the browser), both outcomes occur on both servers, at the same
    counts with the probes (5 of 8 each) and at similar counts with the browser (3 of 9 and 3 of 6). These samples
    are small. They show no difference, but they do not show the rates are equal; no equivalence test was made.
  - Matching C's deferred write would add about one frame of latency on average (pong 5.5 against 1.2 ms) and only
    reproduce an artefact of the test client.
- **Proposal (for the owner, D39):**
  - Keep immediate transmission.
  - Record the scheduling difference as a departure (D7): a frame leaves when built; C sends it at the next frame's
    read.
  - Make the head-aim comparison phase-robust: probes with `--nodelay`, outcomes compared as distributions over
    repeated runs.
  - Close R8 on that.
  - Remove the experimental deferred mode once the decision is taken.
- **Decision (D40, owner):** R8 closed on these findings. Immediate transmission stays the Rust engine's behaviour
  (departure D7). The head-aim comparison uses `TCP_NODELAY` probes by default (`e2e/s4/head-aim.sh`; `PROBE_ARGS=""`
  restores Nagle) and repeated runs (`e2e/s4r/r8-matrix.sh`, setups `c` and `rust`). The bone diagnostics and the timing
  analysis stay. The experimental mode was removed in `2cef655`.

**E17 (R3, moving targets with simulated latency against C), 2026-12-16** [ran]
- **Harness (D38, kept for S5.3 and S6):**
  - `csrs-capture proxy --delay-ms <up>,<down>` holds each direction for a one-way delay, in order, before passing it
    on. The round trip a client sees is up plus down, plus the real one (under 1 ms here). One-way delay and round
    trip differ by a factor of two: the "100 ms" case is 50 ms to the server and 50 ms back. Records keep the time the
    proxy read the bytes, before the delay. Test: `delays_each_direction_and_still_forwards_unchanged` (60 + 90 ms: the
    bytes unchanged, a round trip of at least 150 ms).
  - The server's own measure agrees: the Rust move log's `lat` (`cl->latency`, the mean ping of acknowledged frames,
    what the rewind uses) is 13 ms per client at 0 ms and 113 ms at 100 ms (the 13 ms is the frame and update
    interval).
  - The shooter is an interpolating client: `csrs-probe --aim body --interp 100` aims at the target where a client with
    `ex_interp 0.1` draws it (packets kept with their `svc_time`, the clock held between the two newest, 100 ms
    behind, interpolated), and sends `lerp_msec 100`, which the rewind adds. Before, the probe aimed at the newest
    origin and sent `lerp_msec 0`. Unit test `drawn_interpolates_interp_behind_the_client_clock`.
  - The victim faces the shooter and strafes across its line of sight (`--face 0 --strafe`: right 1 s, left 1 s,
    standing 1 s). E16's walking victim moved mostly toward and away from the shooter, so the rewind barely mattered
    (a pilot at 100 ms: hit rate 0.90 without the rewind); strafing makes it decide the hit.
  - `e2e/s4r/lag-combat.sh` (one case), `lag-matrix.sh` (round trips 0, 100, 50 and 200 ms; `sv_unlag` 1 and 0; C
    and Rust; one binary set built and copied once), `lag-hits.py` (the analysis). Seven rounds per run: the shooter
    taps attack (0.2 s every 0.5 s, 12 taps) from 12 s into each round and buys ammunition each round; the victim dies
    at about its ninth hit (teammate damage, x0.35), so a run gives at least 50 shots at it alive.
  - Counted per run: shots at the live victim (the shooter's clip falling inside the fire windows, before the
    victim's death in that window), hits (`Damage` with health taken), hits while strafing (by its schedule),
    hitgroups and damage. Hitgroups are **inferred** from the health taken: no armour, teammate damage, M4A1 32 x0.97
    per 500 units: about 8 on a leg, 10-11 on the chest or an arm (not told apart), 13-14 on the stomach, 43-45 on the
    head. The wire carries no hitgroup.
  - Restoration: the Rust engine now compares every put-back bit for bit (origin, absmin, absmax) with before the
    rewind, and counts any difference in the move log (`lc`, fourth value). Negative control:
    `a_restore_that_is_not_exact_is_detected` (a restore 1/8 unit off is caught by this check on every put-back and by
    the game-side check). C's restore cannot be observed from outside and keeps its documented skips (D6).
- Found on the way: the C listener closes a connection 310 s after it opened unless the client answers a WebSocket
  ping; `csrs-probe` did not, so the first C runs ended after five rounds. The probe now answers (A6). The proxy
  binary the e2e scripts used had also been stale since before this milestone (a build filter, A6); no earlier
  evidence used the proxy for anything but forwarding.
- **Run [ran]:** `GAME_DATA=… RTTS="0 100 50 200" TAG=m e2e/s4r/lag-matrix.sh` on commit `ec6a3fd`, 16 runs of 400 s,
  each with seven rounds, on de_dust2; `e2e/s4r/lag-hits.py private/s6d/lag-m-*`. Hit rate = hits / shots at the
  live victim; the interval is a rough normal 95% interval for the difference.

| Round trip | `sv_unlag` | C hits / shots | Rust hits / shots | C - Rust | C health taken | Rust health taken |
|---|---|---|---|---|---|---|
| 0 ms | 1 | 62 / 64 (0.97) | 63 / 63 (1.00) | -0.03 ±0.04 | 764 | 732 |
| 0 ms | 0 | 39 / 138 (0.28) | 43 / 131 (0.33) | -0.05 ±0.11 | 462 | 587 |
| 50 ms | 1 | 63 / 67 (0.94) | 58 / 64 (0.91) | +0.03 ±0.09 | 730 | 738 |
| 50 ms | 0 | 31 / 128 (0.24) | 32 / 145 (0.22) | +0.02 ±0.10 | 410 | 429 |
| 100 ms | 1 | 58 / 64 (0.91) | 58 / 68 (0.85) | +0.05 ±0.11 | 791 | 754 |
| 100 ms | 0 | 26 / 146 (0.18) | 25 / 146 (0.17) | +0.01 ±0.09 | 323 | 321 |
| 200 ms | 1 | 58 / 76 (0.76) | 58 / 69 (0.84) | -0.08 ±0.13 | 789 | 759 |
| 200 ms | 0 | 24 / 144 (0.17) | 19 / 146 (0.13) | +0.04 ±0.08 | 353 | 212 |

- **Hit registration:** Rust is within C at every case. The required cases (0 and 100 ms, both settings) have 63 to
  146 shots each, above the 50 asked for. With the rewind on, every run killed the victim in all seven rounds on both
  servers. With it off, the victim survived most windows (0 to 3 kills).
- **Negative control:** turning the rewind off lowers the hit rate by 0.69, 0.70, 0.73 and 0.60 on C and by 0.67,
  0.69, 0.68 and 0.71 on Rust (0, 50, 100, 200 ms; each ±0.08 to 0.11). The test therefore detects a missing rewind
  on either server, which E16's walking victim did not. A rewind that does not restore exactly is caught by the
  bit-exact check and its test (above).
- **Hitgroups and damage (inferred from the health taken):** pooled over all cases, C 361 hits, 12.80 health per hit;
  Rust 356 hits, 12.73. Shares, C against Rust: head 0.044 / 0.034, chest or arm 0.366 / 0.334, stomach 0.521 / 0.590,
  leg 0.069 / 0.042. Rust tends toward more stomach and fewer leg hits; the difference is not significant at these
  counts (chi-square 5.0, 3 degrees of freedom, p about 0.17, and hits within a run are not independent). Health taken
  per case follows the hits, apart from 0 ms `sv_unlag 0` (Rust 3 head hits against 1) and 200 ms `sv_unlag 0` (Rust
  5 fewer hits, none on the head).
- **Restoration:** the Rust rewind moved and put back 4,688, 4,640, 4,864 and 4,932 players (`sv_unlag 1`, 0 to
  200 ms), none left out and none inexact; with `sv_unlag 0`, none. The server-measured latency per client was 13, 63,
  113 and 213 ms.
- **Limits:**
  - The comparison is statistical, not shot for shot. The sessions are not deterministic: commands arrive on real
    time, so two runs of the same server differ in which shots hit.
  - One run per case. The counts allow only differences of about 0.1 in a hit rate to be seen.
  - The C restore cannot be checked bit for bit from outside; E12 covers it as an oracle.
  - A teammate is shot (friendly fire, so no armour and a predictable death), not an enemy.
  - No jitter or loss is simulated.

**E18 (R8, the first divergent update around the respawn), 2026-12-16** [ran, read]
- **Tools:** the spy's call log on C (`SPY=1`), and on Rust the new `csrs-gamedll` animtrace (`CSRS_ANIM_TRACE`,
  `combat.sh ANIMTRACE=1`). Both give the same records: the victim's origin, angles, `v_angle`, `fixangle`,
  sequence, gait sequence, `blending[0]` and deadflag at CmdStart (with the command's msec and view), PlayerPreThink,
  PlayerPostThink and UpdateClientData, each with the frame number. The spy itself, loaded as csrs-server's game
  library, stopped the server at the first join (no panic, log cut short), so it stays C-only (D38).
  `e2e/s4r/r8-trace.py` lists the victim's records around a spawn and the first difference between two runs.
- **Runs [ran]:** `WEAPON=m4a1 e2e/s4/head-aim.sh`, twice per server: `r8-trace-c-1`, `-c-2` (`SPY=1`),
  `r8-trace-rust-2`, `-rust-3` (`ANIMTRACE=1`). Each server's two traces are identical around the respawn. Head hits
  as before: C at the 20 s facing (and 26 s in c-1), Rust not until 38 s.
- **Sequence at the round-restart spawn (the second spawn. The first spawn, after joining, runs inside the victim's own command, so `fixangle` stays set for the rest of that frame on both servers; it agrees exactly: `blending[0]` 134, 83, 128) [ran]:**
  - Both servers respawn the victim in StartFrame of the restart frame (C: the `SetView` calls in that frame), set
    `fixangle`, angles 255°, `v_angle` 0, and reset the gait.
  - **C:** the victim's client frame is not due in the restart frame. The victim's command processed after it
    (CmdStart) sees `fixangle 1`, so `v_angle` is not copied. PlayerPostThink keeps 255° and sends `blending[0]` 137.
    The next frame builds its client frame (`svc_setangle`, `fixangle` reset). The next command copies its 90°
    (`blending[0]` 255), then 180° (223, 218, 212, …).
  - **Rust:** the victim's client frame is built in the restart frame, before its command, so `fixangle` is
    already 0. The command copies 90° at once: PostThink sends `blending[0]` 116, then 0, 4, 11, 18 at 180°. The
    spawn yaw never reaches a PostThink. The gait yaw is then on the other side of the view yaw, and the blended pose
    the hitboxes use differs for about 25 s.
  - **First divergent record:** the victim's first CmdStart after the restart spawn (`fixangle` 1 on C, 0 on Rust).
    The victim's state just before it agrees (angles and `v_angle` 90°, gait 1, sequence 19, `blending[0]` 134), as
    does the whole first spawn. The records between the two spawns were not compared one by one (the two servers
    batch commands into frames differently).
- **Why the client frame falls differently [ran, read]:**
  - Both engines decide a client's frame by the same rule: `next_messagetime` and `Netchan_CanPacket` (C
    `sv_frame.c:838-888`; Rust `net.rs:711-750`). Both handle `fixangle` the same way: copy only when clear, reset
    when the frame is written (C `sv_pmove.c:644`, `sv_frame.c:540-554`; Rust `snapshot.rs:131-149`).
  - What differs is the phase between the victim's commands and its frames. In the 40 frames before the spawn, Rust
    processes every command of the victim right after its frame. C processes them one server frame later.
  - The reason is when a frame leaves each engine. C's WebSocket listener only queues a client's frame
    (`net_websocket.c` `NET_WebSocketSend`). It writes it when lws next runs (`NET_WebSocketPoll`, called from
    `NET_GetPacket`, `net_ws.c:1497-1500`), which is in the next server frame's `SV_ReadPackets`
    (`sv_main.c:773`). Rust writes the frame at once (`csrs-host/src/ws.rs:322`).
  - The probe's commands follow the frames it receives. It does not set `TCP_NODELAY`, so a command waits for the
    acknowledgement that the server's next packet carries [inferred; two commands batched into one frame support
    it]. On C they therefore reach the server a frame later.
  - The round restart is scheduled from a command (Game Commencing, then a fixed delay), so the restart frame moves
    with the commands. That decides whether the victim's frame is due in the restart frame.
- **What this does and does not show:**
  - The animation, gait and angle code are not at fault, and neither are the spawn or the rewind (E15).
  - The difference is a timing property of the transport. It changes play visibly, though: the hitbox pose after a
    respawn.
  - A browser client sets `TCP_NODELAY` [recalled, not checked], so its commands are not tied to the server's
    packets. For it, the outcome after a respawn would depend on the phase on both servers [inferred].
- **Options, for the owner:**
  - (a) Defer Rust's writes to the next frame's read, as C does. This matches C and adds one frame (10 ms) of
    latency, as C has.
  - (b) Record it as a departure (a frame leaves when it is built).
  - (c) First test whether the probe with `TCP_NODELAY` makes both servers vary.
  - Nothing was changed.

**E19 (A6, Docker-network smoke), 2026-12-16** [ran]
- `GAME_DATA=… e2e/s4r/docker-net-smoke.sh`, exit 0. Each of `library-probe.sh`, `rounds.sh` and `combat.sh` ran
  briefly against the Rust server behind its private proxy. Every probe reached the game: 1 + 3 + 3 clients. The
  capture's netchan verifier passed. Step 3 of `scripts/test-all.sh` runs it.

**E1 (R1), 2026-12-16** [ran]
- `scripts/cargo.sh test -p csrs-game-synth --test client_safety` on the corrected code: 2 passed in 1.5 s (debug
  build). The slowest of the frames that signed on 32 clients, one after another, all named `noob..`, was under 10 ms.
  The test asserts 32 distinct, valid names, each equal to its userinfo name, of which exactly one is `noob..` (the
  others follow D1: `noob. (k)`, by reading the code; the names were not printed).
- The same test file against the `c0d23e0` engine (`git stash push crates/csrs-engine`, `timeout -s KILL 90` inside
  the container): the consistency test **panicked**; the names test **ran until it was killed at 90 s**.
- `scripts/cargo.sh test --workspace`: 470 passed, 0 failed, 1 ignored (462 before S4-R, plus 8 new tests of R1 and
  A1). `scripts/clippy.sh`: clean.
- *Later (2026-12-16, during A4):* the names test's frame-time bound is **flaky in debug builds**. Under load it failed
  once at 12.6 ms; alone, 1 of 5 runs failed (13.6 ms). Its slowest frames are the late joins (28-32 clients), 8-15 ms
  in a debug build against a 2.7 ms median: real work that grows with the client count, not one-off jitter. In an
  optimized build (the server's) the slowest frame was 1.6-1.8 ms in three runs (median 0.5 ms). The test is
  unchanged; a change to how the bound is measured is proposed as P2 (section 6) and waits for your decision.

**E2 (A1, A2), 2026-12-16** [ran]
- `scripts/cargo.sh test -p csrs-host --lib ws::` three times: 4 passed each time (loopback sockets, host time set by
  hand). `scripts/cargo.sh test -p csrs-netchan -p csrs-ws`: all passed.
- The A1 tests use constants and an accessor added with the bounds, so they were not run against `c0d23e0`; that they
  would fail there is **[inferred]** from the code (no deadline, no pong limit, no fragment cap existed).
- The listen default is checked by reading only; every script already passes `--listen` and publishes ports on
  127.0.0.1.

**E3 (R5), 2026-12-16** [ran]
- `cargo miri test -p csrs-gamedll --test cmd_buffer`, the stand-in's `CmdStart` reading all 52 bytes: **passed** on
  x86-64 (`csrs-miri`) and i686 (`csrs-miri-i686`), each under Stacked Borrows and Tree Borrows with strict provenance.
- The same test with `c0d23e0`'s `game.rs` (x86-64, Stacked Borrows): Miri reports *Undefined Behavior: constructing
  invalid value of type [u8; 52]: at [3], encountered uninitialized memory*. The old code was not run on i686.
- Natively: passed; padding bytes 3, 29, 34, 35 are zero and the fields sit at C's offsets.

**E4 (R6), 2026-12-16** [ran]
- `scripts/cargo.sh test -p csrs-gamedll --lib navpin` and `--test nav_pins`: 4 passed.
- `tests/nav_pins_real.rs` on i686 with the SSE2 library, the zBot profile and the real game data: the profile's pinned
  `de_dust2` mesh with its middle byte flipped was refused (*refused navigation mesh maps\de_dust2.nav (421958
  bytes, sha256 fd61...)*), and ReGameDLL printed *ERROR: Failed to load 'maps/de_dust2.nav' file navigation map!* and
  *Navigation file not found or access denied*: the library never received the bytes.
- `tests/bots.rs`, same inputs, `MALLOC_PERTURB_=255`: passed in 69.8 s, no refusal, no navigation analysis (the
  pinned mesh loaded); the bots navigated, bought, fought and were kicked.
- No fallback: a refused mesh is never replaced by another file; the only way to lend it is the explicit override.
- `scripts/clippy.sh` (host, i686 with `csrs-server`'s library path, fuzz): clean.

**E5 (R4), 2026-12-16** [ran]
- `scripts/cargo.sh test -p csrs-gamedll --test calllog_faults`: 7 passed. Each injected fault makes `compare` fail;
  the control passes. Key types covered: the edict, argument and answer columns, wrong and missing; `a.`, `r.`, `r.tr.`
  (a trace's nested result), `r.st.` and time facts, wrong and missing; number, vector, string and null values; every
  column missing at once; a covered key whose column was not compared; the review's five cases; sequence faults.
- The first strict run of M1 failed on four reference-only keys the old tool had dropped (`KeyValue` `a.cls`,
  `MessageBegin`/`MessageEnd` `a.name`, `SetKeyValue` `a.val`); the level changes and the zBot sessions then showed
  `TraceHull` `a.s`/`a.e`, `FreeFile` `a.name`, `SetClientKeyValue`/`SetPhysicsKeyValue` `a.val` (logged as `a.v`),
  `SetPhysicsKeyValue` `a.key` (an argument without a column) and `TraceTexture` `a.e` (logged as `a.v2`). Each was
  fixed by logging or by the per-function definition; none was justified away except the spy's message label.
- `scripts/gamedll-m1.sh` (both malloc fills, all 40 steps, 44 test binaries; the run had R7 applied as well): **all passed**. Under the strict rule: M1
  16,490/16,490 facts; the level changes 42,248 calls, 119,829/119,829 facts; zBot `dust2-1` 46,363 + 1,424,113,
  `dust2-2` 46,363 + 4,641,078, `office-hostages-1` 23,438 + 147,151, `office-bots-1` 54,088 + 4,320,176 facts, all
  equal; "not recorded by us" 0 everywhere. No value differed: the past result stands, as the review found.
- `scripts/cargo.sh test --workspace`: 484 passed, 0 failed, 2 ignored. `scripts/clippy.sh`: clean.

**E6 (R7), 2026-12-16** [ran]
- `crates/csrs-math/tests/atan2f.rs --release -- --include-ignored`: i686 element by element against glibc's `atan2f`
  on 38x38 edge pairs and 10,485,760 pairs: 0 differences. x86_64, i686 and wasm32 (Emscripten under Node): the
  digests equal glibc i386's recorded digests (fast set and full set). The reference vectors are the recorded digests
  `GLIBC_FAST` and `GLIBC_FULL`, produced by glibc, not by this crate.
- The constants are written as `f64::from_bits` of fdlibm's hex values; each was checked equal to the decimal it
  replaced, and the digests were re-run after the change.
- `experiments/synth-run` (3,000 ticks, seed 7): x86_64, i686 and wasm32 equal on 3,001 tick hashes; the hinge turned
  in 20 thinks. Negative control (the platform `atan2f`, not committed): i686 differs on 2,879 ticks, wasm32 on 2,343.
- `scripts/gamedll-m1.sh` (E5's run, with R7 in): all passed, so `VecToAngles`/`VecToYaw` answers stay equal to C.
- `scripts/test-math.sh`: all targets passed.

**E14 (O1, PT phase 2), 2026-12-16** [ran]
- The owner's session `20261216-020626-rust-local`, 1,386 s, two people and eight bots, 16 rounds, passed all 15
  items (D37). The live report shows 0 fail-stops, panics or engine errors.
- `MOVELOG=1 scripts/play-replay.sh` on it: 138,775 frames, 0 differing steps, 64,134 move-log lines. Two replays
  give byte-identical logs, and so do the live and replayed logs of a later smoke session.
- `scripts/movelog-report.py` on the log:
  - 0 clock-gate refusals and 0 same-frame packet bursts;
  - the sequence number always advanced by the packet's command count, except at the one reconnect;
  - rewind counters: moved 248,816 and 257,796, all put back, 0 left;
  - view jumps of 45 to 75 degrees: 27 and 18 while alive, with normal msec, packet gaps and server frames.
- The analysis and its limits are in `docs/pt2-movement-anomaly.md`. The comparison paths were smoke-tested with a
  headless probe through the capture proxy:
  - `SERVER=c CAPTURE=1`: 8 bots split 4 and 4, 18 hits, the capture decoded;
  - `SERVER=rust CAPTURE=1 UNLAG=0`: replay with 0 differing steps.
- Three fixes were needed on the C path, all in `scripts/play-pt2.sh` and `play-local.sh`:
  - the container runs as the invoking user when a profile is mounted (the pinned meshes are not world-readable);
  - `sv_hibernate_when_empty 0` (without it the empty C server sleeps, `host.c:463`);
  - `mp_logfile 0` before `log on`, which sends the game log to the console (`sv_log.c:19-36`, `:104-128`).
- `crates/csrs-game-synth/tests/unlag.rs` now also asserts the move log's rewind counters: moved over 100, all put
  back and none left with `sv_unlag 1`; all zero with `sv_unlag 0`. Workspace: 491 passed, 0 failed, 2 ignored.
  Clippy clean.

**E16 (R3, moving targets against C), 2026-12-16** [ran]
- Runs, in `private/s6d/`, each `GAME_DATA=… VICTIM_ARGS=--walk e2e/s4/combat.sh <run>`: `mv-c-1` to `-3`
  (`SERVER=c`) and `mv-rust-1` to `-3` (the R3 engine, `sv_unlag` 1), alternating. The victim walks the probe's
  repeating 8 s cycle (forward, forward while turning, backward, standing), so it moves 75% of the time. The shooter
  aims at it and fires an M4A1, at the body in the first window and at the head in the second. Every probe sends
  `cl_lc 1`, so both servers rewind for the shooter (`sv_client.c:1835`, `signon.rs:324`).
- `e2e/s4r/moving-hits.py` (new) counts, per window, the shooter's shots (its clip falling), the victim's hits with
  their health taken, and the hits that came while it moved:

  | Pair | Body: shots, hits, moving, health taken (C / Rust) | Head: shots, hits, moving (both) | Deaths, headshot (both) |
  |---|---|---|---|
  | 1 | 20, 9, 4 / 20, 9, 4; C four 10s and five 13s, Rust three and six | 10, 3, 3; 43 each | 2; the second a headshot |
  | 2 | identical: 20, 9, 4; four 10s, five 13s | 10, 3, 3; 43 each | 2; the second a headshot |
  | 3 | identical: 20, 9, 4; three 10s, six 13s | 10, 2, 2; 43 each | 1, not a headshot |

- The one difference (pair 1, a body hit of 10 or 13) lies within C's own variation: C runs 1 and 3 differ in
  exactly that hit. So against a moving target, 90 shots per server, Rust registers the same hits, damage and
  headshots as C.
- With `sv_unlag 0` (`mv-c-unlag0-1`, `C_ARGS="+sv_unlag 0"`; `mv-rust-unlag0-1`, `SERVER_ARGS="--cvar
  sv_unlag=0"`): body identical (20, 9, 4; three 10s, six 13s); head C 3 hits, Rust 2, within C's own range (2-3).
- **Limit:** C gives the same counts with the rewind off as on. So this session checks hit registration on a moving
  target, but it is not sensitive to the rewind itself. The probe aims at the latest position it received, with no
  client interpolation delay, so the rewind moves the target little [inferred]. The rewind's own equality with C is
  E12 (C's functions as an oracle).
- Not covered here: 100 ms of added latency (the capture proxy cannot add delay; the engine-level case is E12 (b)),
  and at least 50 shots per case in each window (30 per run, 90 per server over three runs).

**E15 (R8), 2026-12-16** [ran]
- Memory allowed the runs (host free commit about 18 to 20 GB, guard 8,000 MB). Runs, in `private/s6d/`, each
  `GAME_DATA=… WEAPON=m4a1 e2e/s4/head-aim.sh <run>`: `m4a1-c-unlag0-1`, `-2` (`SERVER=c C_ARGS="+sv_unlag 0"`),
  `m4a1-rust-unlag0-1`, `-2` (`SERVER_ARGS="--cvar sv_unlag=0"`), `m4a1-rust-r3-1` to `-4` (the R3 engine,
  `sv_unlag` 1), compared with the earlier `m4a1-c-1` to `-4` and `m4a1-rust-1` to `-4` (before R3).
- `e2e/s4r/respawn-blend.py <run>`: every C run sends 134 or 137 at the respawn update, then 255, 206-212, falling
  by about 5 per update; every Rust run sends 116, then 4 or 11, rising by about 7 per update. `sv_unlag` changes
  neither (C with 0 and 1 the same; Rust before R3, with R3 off, and with R3 on (`m4a1-rust-r3-1` to `-4`: 116 or 134, then 4 or 11) the same).
  So the missing rewind does not explain it, and C without the rewind does not give 116.
- The decoder now prints `angles`. Every C run: the victim entity carries yaw raw 46421 (255°, the spawn yaw) for
  two updates after the spawn, then 32768 (180°). Rust: for one update (`m4a1-rust-r3-2`, `-4`) or none (the other
  ten Rust runs keep 16384, 90°, the yaw before), then 32768, one update sooner than C. With the spawn yaw at the
  first update and all, Rust's blend still goes to 4: what decides it is the yaw at the next post-think (255° in
  C, 180° in Rust). `CalculateYawBlend` uses the yaw relative to the gait yaw, which `Spawn` resets with the gait
  origin (`player.cpp:5770-5775`, `:8994-9054`, `:9095-9149`).
- The victim's own commands (the captures decoded by `verify_capture --movelog`, `m4a1-c-2`, `m4a1-rust-r3-2`) turn
  to 180° at the same time after its connect: 3.080 s in C, 3.063 s in Rust; it never sends 255° itself. Both
  servers send it `svc_setangle` 46421 at the same probe times. So C holds the client's angles out (`fixangle`)
  for longer after the spawn, or the spawn falls at a different moment against the commands; which one is not
  determined. `fixangle` handling, the frame phase order and the command's angle copy were read and
  match C (`sv_frame.c:540-554`, `sv_pmove.c:644`, `:935`, `sv_client.c:3415`; `snapshot.rs`, `pmove.rs`, `net.rs`).
- Found on the way: R1's local-only default (`c6e0bee`) had broken `e2e/s4/combat.sh`, `rounds.sh` and
  `library-probe.sh` (their server sits behind the capture proxy on a private Docker network; the probes saw
  "connection closed during the handshake"). They now pass `--listen 0.0.0.0:27016`, as the other e2e scripts do.
  The first four `m4a1-rust-r3` attempts failed this way and were deleted (no probe data).

**E13 (R9), 2026-12-16** [ran]
- The spike, i686, the x87 library, `MALLOC_PERTURB_=255`, tcache off, one process per variant
  (`experiments/mixed-grenade-spike/README.md`):
  - Variant 0, no native entity: the terrorist takes 83 damage and the thrower 31. The blast made 33
    `pfnFindEntityInSphere` calls for the 32 entities in its 350-unit sphere.
  - Variant 1, a solid native entity: SIGSEGV before the throw. memcheck: an invalid read of 0x4 in
    `CBasePlayer::UpdateStatusBar` (`dlls/player.cpp:8273-8274`), from `PreThink`.
  - Variant 2, the same entity not solid: no crash, the players take the baseline damage, and the native entity
    keeps 100 health. The walk made 27 calls and stopped at the native entity (the 27th in its sphere); the 6
    entities after it, the grenade among them, were never visited.
- `scripts/cargo.sh test -p csrs-game-synth --test bots`: 5 passed, among them the native bot. It walks over 300
  frames, through the clock gate, and each frame runs `StartFrame`, the contract step, then `CmdStart`. No command
  is refused, and a second run is equal in position, command count and generator state.
- Workspace: 491 passed, 0 failed, 2 ignored; `scripts/clippy.sh` clean (the spike test included, i686);
  `scripts/gamedll-m1.sh`: all passed (48 steps), so the hosted library's bots are unchanged.

**E12 (R3), 2026-12-16** [ran]
- `experiments/unlag-oracle/build.sh`, then `scripts/cargo.sh test -p csrs-engine --test unlag_oracle`: C's unmodified
  `SV_SetupMoveInterpolant`/`SV_RestoreMoveInterpolant` against `rewind`/`put_back` on 20,000 generated scenes per
  build (target at 250 units/s; latency 0, 100 ms and up to 2 s; `sv_unlag 0`, `cl_lc 0`; every clamp). **SSE2 build:
  equal bit for bit** in every rewind field and every origin (11,560 scenes rewound, 28,909 players moved); after
  the restore the only differences are D6 (5,278, each a player C leaves within `ON_EPSILON` of where it was rewound
  to). x87 build: 221 scenes differ, each first in a value x87 keeps in extended precision (`curpos` 192, `moving` 17,
  `finalpos` 9, `nointerp` 3; details in the experiment's README); none in the other fields. Fault test: each of four
  injected faults caught (38 to 193 of 500 scenes). Test-side models corrected on the way, not the engine: the
  moving client must be spawned for `SV_ShouldUnlagForPlayer`.
- `scripts/cargo.sh test -p csrs-game-synth --test unlag`: two headless clients over the engine's network layer, the
  target running at 250 units/s. With the shooter's datagrams held 0 and 10 ticks (the measured latency then 0.10
  s): in each case 150 of 150 shooter commands saw the target rewound along its run, within 250 units/s times the
  delay plus 60 ms; 149 of 149 of the target's own commands started exactly where its last one left it (the rewind
  put back bit for bit). With `sv_unlag 0`: no command saw it rewound. No engine message mentions lag compensation.
- `GAME_DATA=... scripts/gamedll-m1.sh`, first run: step 2 failed, M1 at `MALLOC_PERTURB_=255` found one `ForceCam`
  difference (uninitialized game-rules members, upstream, E11). Cause, by three runs of M1 alone: with the change, 1;
  with the two new cvars taken out, 0; with the change and glibc's thread cache off, 0. glibc serves a block from its
  thread cache without the `MALLOC_PERTURB_` fill, so whether the rules object came zeroed depended on the
  allocation history, and two more cvars changed it. `gamedll-m1.sh` now sets `GLIBC_TUNABLES=glibc.malloc.tcache_count=0`,
  so the fill the test assumes is applied to every block. Second run: **"gamedll-m1: all passed"**, 48 steps, the
  eight zBot sessions call for call with the counts of E10; the level changes at fill 255 now show 0 `ForceCam`
  on every load (before, 1 on some loads, depending on allocation order). The client and combat tests (headless
  clients with `cl_lc 1`) pass with the rewind in place; whether a given command moved a bot there was not counted.
- `scripts/cargo.sh test --workspace --no-fail-fast`: 490 passed, 0 failed, 2 ignored. `scripts/clippy.sh`: clean.
- Not met: the live per-shot comparison with C (P4).

**E11 (A3), 2026-12-16** [ran]
- `BOT_DATA=private/s9/game-zbot CSRS_GAMEDLL=<SSE2 library> GAME_DATA=... experiments/valgrind/run.sh bots`: the bot
  test (four zBots, one headless network client, five rounds on `de_dust2`, 35,340 `RunPlayerMove` calls) **passed
  under memcheck** in 7,037 s.
- 13 error contexts, every one with its faulting frame and its origin in `cs_server.so` (5 in the game rules' `Think`,
  8 in the navigation code on areas `LoadNavigationMap` allocates): upstream. 0 contexts in the adapter or the engine;
  no invalid reads or writes. Classified by a script over `target/valgrind/bots.log` (faulting frame, then the
  tracked origin's first frame outside valgrind), by the README's rule.
- Definitely lost: 27 records; 26 allocated by our code and retained by rule 7 (each traced to an adapter or `CHeap`
  field), 1 in the library (110 bytes, `BotProfileManager::Init`). Possibly lost (35 MB) not printed, not classified.
- Made before R3: the network client's commands ran without lag compensation.

**E10 (R10), 2026-12-16** [ran]
- Pins: 25 recordings (3 call-log references, 4 movement streams, 5 world-query sessions, 10 zBot sessions with the
  two new ones, the two S3 captures' `capture.cap`, `pmove-v2.bin` and `run.txt`, the PT replay `r4`). `check` after one
  byte appended to `dust2-1/console.txt`: "differs from its pin", exit 1; restored: "as pinned". Not recorded as hashes:
  the engine and library of the S3 captures (their `run.txt` names the C image, `5c40287b958b`) and of `r4` (a
  `csrs-server` recording; the recording's header holds the server's arguments, the SSE2 library among them).
- `zbot_ref` on `dust2-1` with the x87 library: "recording ... game library 32da0f80...", passed; the same session with
  the SSE2 library: refused ("was recorded with game library 32da0f80..., but this test loads ... c60874df...").
- `dust2-sse2-1` (SSE2 library on both sides): load 11,132 calls, frames 220,096 calls equal in order and depth, facts
  46,363/46,363 and 1,412,019/1,412,019.
- `levels-bots-1`: map 0 `de_dust2` load 11,394 calls, frames 213,383 calls, facts 46,369/46,369 and
  1,328,817/1,328,817; map 1 `cs_office` (after `changelevel`, the bots dropped and re-added by the game) load 9,334
  calls, frames 187,313 calls, facts 41,646/41,646 and 868,285/868,285; "not recorded by us" 0. The first try found no
  clock start for map 1: a run split by a five-frame gap between one bot's moves (frames 35-47 and 52-84, one window
  opened by the check at frame 34); the inference now accepts a check before the run (the per-bot rule of R2 still
  applies). The seven other sessions kept their inferred clock starts.
- `csrs-server --replay` (fresh i686 build) of `r4`: 0 differing steps of 8,517, exit 0; of a copy cut 5 bytes short:
  "the recording is cut short (it ends inside an event after 25684 whole ones); not replayed", exit 2.
- `GAME_DATA=... scripts/gamedll-m1.sh`: the pin check of its 10 recordings ("as pinned"), then **"gamedll-m1: all
  passed"**, 48 steps, both fills, eight zBot sessions call for call, "not recorded by us" 0 everywhere. Coverage table
  regenerated (23 runs; implemented 110 of 159, unchanged).
- `scripts/cargo.sh test --workspace --no-fail-fast`: 486 passed, 0 failed, 2 ignored (the P2 bound held this run).
  `scripts/clippy.sh`: clean.

**E9 (R2), 2026-12-16** [ran]
- C reference: `e2e/s4r/probe-map.py` made the probe profile (private, `private/s9/probe-zbot`); `PROFILE=... PLAY=60
  e2e/s4/zbot-ref.sh probe-dust2-1` and `probe-dust2-2` recorded the unmodified C server through the spy (spy rebuilt
  with a hook for slot 105). C called `TraceModel` 87 and 79 times (hull 1, the `game_zone_player`) and
  `NumberOfEntities` 8 times in each; seeds by `rng_oracle` (1797397672, 1797398595).
- Before R2, the review's probe aborted at slots 35 and 105 (review section 3.2). Now `GAME_DATA=...
  scripts/gamedll-m1.sh`: **"gamedll-m1: all passed"**, 44 steps, both fills; the two probe sessions call for call:
  384,035 and 418,915 frame calls equal in order and depth, facts 2,360,471/2,360,471 and 2,755,074/2,755,074, load
  facts 49,802/49,802, "not recorded by us" 0. For `probe-dust2-2` the per-key table shows every `TraceModel` key
  (`a.s`, `a.e`, `a.hull`, `a.ent`, all ten `r.tr.*`) 79/79 and `NumberOfEntities` answers 8/8. The four earlier
  sessions are unchanged in their counts and in their inferred clock starts.
- The first comparison of `probe-dust2-1` parted at call 9,358: the test's inferred host clock put our engine's clock
  check a few frames before C's (a temporary print, reverted, showed both bots refused from host time 10.0087 s), and
  C had admitted commands of those bots after that point. The inference now requires a bot admitted between a
  candidate check and a refusal run to be admitted in the run too (a refused bot is not). A first, stricter version
  (no admitted command of any bot in that span) broke `office-bots-1`, because the check refuses each bot
  separately; the per-bot rule passes all six.
- The coverage table (`docs/s4-coverage.md`, regenerated): implemented 110 of 159; slot 35 called 245 times and slot
  105 24 times in 3 runs. The R11 notes on slots 35 and 105 left the table with the slots' stub status (it shows
  notes only for unimplemented slots); the R11 row above records them.
- `scripts/cargo.sh test --workspace --no-fail-fast`: 484 passed, 1 failed (R1's frame-time bound at 10.05 ms, the
  P2 flake; alone it passed 2 of 3 times, failing once), 2 ignored. `scripts/clippy.sh`: clean.
- Not met: the round on an unmodified community map (P3).

**E8 (A4), 2026-12-16** [ran]
- `GAME_DATA=... scripts/test-all.sh` (first run, without `--no-fail-fast`): step 2a 7 passed, 0 skipped; step 2b
  (`gamedll-m1.sh`, both fills) 81 test-binary passes, "all passed"; step 1 failed on the R1 frame-time bound (12.6 ms
  under load: E1's note), and cargo stopped at that binary, so only 2 skips were reported. That is why the script now
  passes `--no-fail-fast`.
- Step 1 again with `--no-fail-fast`: 485 passed, 0 failed, 2 ignored, of which **5 skipped** for missing inputs and
  listed (the 3 synthetic-game real-map tests, 2 delta-oracle tests); **480 executed**. `csrs-gamedll`'s real-library
  tests are compiled for i686 only, so they never appear in this count; they run in step 2b, where skipping fails.
- `scripts/clippy.sh`: clean.

**E7 (A5), 2026-12-16** [ran]
- `scripts/cargo.sh test -p csrs-gamedll --lib fs::`: 2 passed; `-p csrs-fs-stdio`: 1 passed (the entry called through
  `unsafe`).
- `tests/hostages.rs` on i686 with the SSE2 library, `MALLOC_PERTURB_=255`, the improved-hostage profile and the
  rebuilt `csrs-fs-stdio`: passed; the game asked `FileExists` 671 times through the library loaded from the new
  private folder, all answered. The classic hostage run passed too (it never asks).
- That the old code would reuse a prepared folder is **[read]** (`create_dir_all` on `csrs-fs-<pid>`), not run.
- `scripts/clippy.sh`: clean.

## 6. Proposed departures from the review's acceptance criteria

Reported to the owner before being taken as final (D35). Decided 2026-12-16 (D36):
- **P1:** approved.
- **P2:** approved.
- **P3:** outstanding.
- **P4:** approved (D39), with E17's statistical moving-target comparison against C as the direct comparison.
  ~~provisionally accepted (D36).~~ Direct comparison of moving-target combat against C is not abandoned; it stays a
  requirement, and R3 is not closed without it.

| # | Criterion | Proposal | Why |
|---|---|---|---|
| P4 | R3: "the hit, hitgroup and damage of every shot (at least 50 per case) equal C's" at 0 and 100 ms added latency, and with `sv_unlag 0` | Verify the rewind where it is decided, against C's own code, as E12 does: (a) C's unmodified functions as an oracle on 20,000 generated scenes, bit for bit (SSE2), fault-tested; (b) the engine end to end with two headless clients at 0 and 100 ms and with `sv_unlag 0`, exact restoration checked on every command; (c) the real-library sessions passing with the rewind in place. Leave the live per-shot comparison open until a replay harness exists | Two servers run apart do not see the same shots: which frame a shot lands in depends on each run's timing, so per-shot equality between live runs is not a deterministic test. A deterministic one needs a C session recorded with the client's datagrams and their host frames, replayed into the Rust engine call for call (as the zBot sessions are for bots); that is a new recording path, larger than R3. Hits and damage are computed by the game library from the positions the engine gives it, and (a)-(b) show those positions equal C's. R3 stays partial until you decide |
| P3 | R2: "the two probe maps of section 3.2 run 60 s without an abort. One unmodified community map using each entity plays a round" | (a) One probe map holding both entities instead of two, recorded twice; (b) the community-map round needs a map from you | (a) Each entity is reached in each recording (79-87 `TraceModel`, 8 `NumberOfEntities`), and the two do not interact. (b) I have no community map and downloading one is outside what I may fetch; a map you legally have, placed in a profile, can be recorded with `e2e/s4/zbot-ref.sh` and added to the sessions. Until then R2 stays partial |
| P2 | R1(a): "each frame under 10 ms" | Measure the bound on an optimized build (the server's), keeping 10 ms; in debug builds keep every other assertion and a hang guard (for example 1 s) | In a debug build the late frames take 8-15 ms of real work (median 2.7 ms), so the test fails intermittently; optimized, the slowest is 1.8 ms. The defect the bound guards (a frame that never returns) is caught either way. Not implemented; the test is unchanged until you decide |
| P1 | R1(a): 64 clients with the same name join | 32 clients, the protocol maximum | `MAX_CLIENTS` is 32 (`common/xash3d_types.h:21`); the client refuses a server announcing more (`csrs-signon/src/client.rs:334-336`, from `cl_parse.c`), so 64 cannot join. The test joins them one at a time, because the duplicate check only looks at spawned players (as in C) |
