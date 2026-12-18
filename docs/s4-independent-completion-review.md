# S4 independent completion review

Reviewed 2026-12-15/16. Reviewer: an independent review session (Claude), not the development agent. No implementation
code, test, branch, remote, server or cloud resource was changed. This file is the only file written to the repository,
and it is not committed.

**How claims are marked**

| Mark | Meaning |
|---|---|
| **[ran]** | I ran it, or reproduced the fault, in this review |
| **[read]** | I read it in the source at the cited place |
| **[second reviewer]** | A delegated reviewer of this session ran or read it, and I did not repeat it |
| **[claimed]** | Stated by the development documents; not checked here |
| **[inferred]** | My reasoning from the above |

Severity depends on where the server runs. S4 claims a server for trusted local use. Where a finding would be worse on
an open network, both levels are given.

---

## 1. Executive assessment

**Decision: approve with required corrections.** (Section 17.)

S4 does what it set out to do. An unmodified i386 `cs_server.so` runs inside a Rust engine, behind an interface that keeps
the engine free of C types. The unsafe code is concentrated and mostly well built. The three critical and three high
findings of the 6b review are fixed. The project's workspace tests and its complete real-library suite pass from a
clean export of the reviewed commit [ran], including all four bot and hostage sessions against C.

The review also found things the exit report does not say, or says wrongly:

1. **A client can stop the server.** Two players with a name such as `noob..` put it in an endless loop. A file-consistency
   answer that arrives after a level change makes it panic. Both reproduced [ran].
2. **Ordinary community maps can stop the server.** Slots 35 and 105 are reachable from common map entities. Both aborts
   reproduced [ran].
3. **Lag compensation matters more than the report says.** It is not only for "a high-latency link". With the client's
   default settings, C rewinds targets by about 100 ms even at zero latency. No evidence in S4 tests a moving target.
4. **The main comparison tool has blind spots, and the documents deny it.** I closed them in a scratch copy and re-ran the
   four C sessions: everything still matched [ran]. The tool is wrong, but it was not hiding a divergence there.
5. **Three safety or evidence statements are false as written.** The documents say the usercmd padding is zeroed, that only
   pinned navigation meshes are loaded, and that every uncompared fact has a justification. The code does none of these.
6. **The S5 plan rests on an assumption the C++ source contradicts.** Rust and C++ entities in one world do not work for
   anything ReGameDLL looks up by class pointer. This is the most expensive item to discover late.

None of these calls for a redesign of S4. Most are small. Items 3 and 6 need real work or a decision, and should be
settled before any gameplay is ported.

**Formal S4 acceptance also needs the owner's manual session** (section 6.3). Nothing in this review replaces it.

---

## 2. Reviewed commit and scope

| Item | Value |
|---|---|
| Branch, commit | `s4/task-6e`, `c0d23e0` |
| Implementation baseline | `f74fb0d`; the later difference is `BUILD-PLAN.md` only (+38/-1) [ran] |
| Working tree | clean except the untracked `.claude/` [ran] |
| Size | 26 crates; about 62,000 lines in `crates/*/src` [ran] |
| Reference binaries | the local hashes of both libraries and the three engine builds match the recorded ones [ran] |

**Read in depth:** the FFI adapter (`csrs-gamedll`), the native interface (`csrs-game`), the engine's network, movement,
consistency and sign-on paths, the WebSocket host, the comparison and replay tools, the exit report, the coverage table,
the zBot audit, the S5 plan, and the matching places in Xash3D and ReGameDLL.

**Sampled only:** the collision code's numerical detail, the delta encoders, the browser test harness.

**Not touched, by instruction:** the implementation, the branches, GitHub, R2 and every Cloudflare setting. The upload and
its rollback were reviewed from local records only.

---

## 3. Independent verification results

All runs used a clean export of the commit or a scratch copy outside the repository.

### 3.1 The project's own checks

| Check | Result |
|---|---|
| `scripts/cargo.sh test --workspace` (x86-64) | **pass**: 462 passed, 0 failed, 1 ignored [ran] |
| `scripts/gamedll-m1.sh`, all steps, both malloc fills | **pass**: "all passed", exit 0 [ran] |
| - M1 map load against C | 16,075 of 16,075 compared facts equal; 18 key pairs recorded only by C [ran] |
| - seven level loads against C | 42,248 calls equal in order and depth; 113,622 of 113,622 facts [ran] |
| - `PM_Move` through the library against the Rust port | 1,050 compared, 0 different (SSE2 build) [ran] |
| - four bot and hostage sessions against C | all equal, up to 4,640,846 frame facts in one session [ran] |
| Tests from a fresh clone | x86-64 462 and i686 476 passed [second reviewer] |
| `experiments/miri/run.sh` (x86-64; Stacked and Tree Borrows) | **pass**, exit 0; the kept bad case is still reported, as it must be [ran]. The i686 Miri image was not re-run |
| `scripts/wasm-check.sh`, including the engine and the synthetic game | **pass** [ran] |
| `experiments/synth-run`, `de_nuke`, 3,001 tick hashes | **equal** on x86-64, i686 and wasm32 [ran] |
| `scripts/clippy.sh`, warnings as errors | **clean** [ran] |

### 3.2 Probes written for this review

| Probe | Result |
|---|---|
| Is the usercmd given to C fully initialized? (Miri) | **No.** Bytes 3, 29, 34 and 35 are uninitialized [ran] |
| Community-map entities | control map survives; `game_zone_player` **aborts** at slot 35; a map-placed `weapon_hegrenade` picked up **aborts** at slot 105 [ran] |
| Injected faults in the call-log comparison | several wrong values **pass**; a log with *every* edict, argument and answer missing **passes**; control faults are caught [ran] |
| The four C sessions with those gaps closed | **all equal** [ran] |
| `atan2f`, 100,000 random inputs | i686 and x86-64 glibc differ in 16,039 (at most 1 ULP); i686 and wasm32 in 16,034; x86-64 and wasm32 in 273 [ran] |
| Two clients named alike, with `..` in the name | **server frame never returns** (stopped after 10 s) [ran] |
| Consistency answer after a level change | **panic** [ran] |
| Joining with `sv_password` set and no password | **joins** [ran] |
| 400 MB of WebSocket pings, replies never read | server memory 2 to **388 MB** [ran] |
| 64 peers that close but never read | still held 100,000 s (host clock) later; a **new client is refused** [ran] |
| 450 connections that never finish the upgrade | all kept after 501 s of host time [ran] |
| Never-ending fragments | memory grows 1:1 with traffic: 114 MB sent, 121 MB held [ran] |
| One 1,268-byte datagram with 250 `new` commands | one frame takes 14.2 ms, over the 10 ms tick [ran] |
| A crafted 187 KB map | **1.9 GB** of memory, 4.5 s to load [ran] |

### 3.3 Tried and blocked

A C-server run with `sv_unlag 0`, to test a cause for the head-aim difference (finding M3), was refused twice by the host
memory guard (6,306 and 6,308 MB free, 8,000 MB needed). I did not override it. The question stays open.

---

## 4. Findings

### 4.1 Critical

None for a trusted local server. **H1 and H2 would be critical on any network with untrusted players.**

### 4.2 High

**H1. A duplicate name containing `..` hangs the server** [ran]
- `crates/csrs-engine/src/signon.rs:287-302` looks for a free name by appending `(1)`, `(2)` and so on. `info.rs`
  `set_value_for_key` refuses any value containing `..`, so the stored name never changes and the loop never ends.
- The C engine has the same loop (`engine/server/sv_client.c`, the duplicate-name `while( 1 )`). This is an inherited
  bug, faithfully ported.
- Any client can do it, by accident too.

**H2. A consistency answer after a level change panics the server** [ran]
- `crates/csrs-engine/src/consistency.rs:148-150` marks an index as bad when it is *not in* the new map's list. Line 182
  then indexes the list with it.
- `mp_consistency` defaults to 1 (`cvar.rs:76`), so the check is normally active when the server has more than one slot.
- The trigger is a client still joining when the map changes to one with a shorter resource list and the same number of
  checked files. The probe's panic: length 55, index 351.

**H3. Lag compensation is missing, and its effect is understated** [read; the size is inferred]
- `crates/csrs-engine/src/pmove.rs:258-282` asks the game's permission as C does, then only logs that C "would rewind".
- C rewinds by the player's latency **plus the interpolation time** (`sv_pmove.c:680-875`). The client defaults are
  `cl_lc 1` and `ex_interp 0.1`, the server's is `sv_unlag 1`, and ReGameDLL always allows it
  (`dlls/client.cpp:5461`).
- So a player with no latency still sees others about 100 ms in the past. At 250 units/s that is **about 25 units**. The
  head box measures 8 x 9 x 5. A shot aimed at a player running across the view can hit in C and miss in Rust.
- `docs/s4-exit-report.md:56-58` limits this to "a high-latency link". Section 9.2 classifies it.

**H4. Two unimplemented engine functions are reachable from common community maps** [ran]
- Slot 35 `TraceModel`: `game_zone_player` (`dlls/maprules.cpp:433-455`). Slot 105 `NumberOfEntities`: a map-placed weapon
  that respawns (`dlls/weapons.cpp:543-598`, `multiplay_gamerules.cpp:4229`).
- Either one aborts the whole server during play. `docs/s4-coverage.md` says only "on no stock map".
- The fail-stop policy is right. The gap is that custom maps are in scope and these two were not treated as blocking.

**H5. The call-log comparison does not compare what the documents say it compares** [ran]
- `crates/csrs-gamedll/tests/calllog/mod.rs:96` (`COVERED`) removes eight argument keys from the fact comparison for
  **every** function, on the ground that they are compared elsewhere. The other comparison covers them for only some.
- Wrong `TraceHull` and `TraceTexture` start and end points, `SetPhysicsKeyValue` keys and values, and `ModelIndex` names all
  pass. "Not recorded by us" is printed but never asserted to be zero.
- `docs/s4-results.md:4077-4078` says no fact is left uncompared without a written justification. That is false:
  `SetKeyValue`'s value is neither compared nor justified.
- **Mitigation:** with the gaps closed, all four sessions are still equal [ran]. The past result stands. The tool must be
  fixed because S5 will rely on it.

**H6. The S5 plan's mixed world does not work with ReGameDLL's dispatch** [read]
- `BUILD-PLAN.md` S5 has "entities of Rust and C live in one world". ReGameDLL finds an entity's class through its private
  data pointer, which a native entity does not have.
- `UTIL_FindEntityInSphere` (`dlls/util.cpp:272-287`) returns null for such an entity, which **ends** every loop of the
  form `while ((pEntity = UTIL_FindEntityInSphere(...)))`. There are 12, including radius damage
  (`dlls/combat.cpp:67, 264, 358`). One native entity near a grenade would silently cut off the damage to everything
  after it.
- `DispatchTouch`, `DispatchUse` and `DispatchThink` (`dlls/cbase.cpp:395-425`) silently do nothing for it.
- The planned order ports *players* first. About 1,190 lines of the C++ mention `CBasePlayer *`. Making a Rust player
  visible to them would mean imitating C++ class layouts and virtual tables: the C ABI emulation S5 is meant to end.
- The plan does test the assumption early, but with one `info_target`. That is the easiest class and **would pass**
  without showing the problem. Section 10 recommends an alternative.

### 4.3 Medium

**M1. The usercmd handed to the game has uninitialized padding** [ran]
- `crates/csrs-gamedll/src/game.rs:908-923` passes `c_usercmd(cmd)`, a plain struct literal
  (`crates/csrs-pmove-world/src/state.rs:54`). Only the copy written to the *log* has its padding cleared.
- `docs/s4-results.md:4099-4100` says the buffer itself is fixed, and the comparison reports equality for bytes C never gets.
- Effect today is low: ReGameDLL's `CmdStart` does not read the padding. The false evidence is the larger problem.

**M2. Pinned navigation meshes are not enforced** [read]
- `docs/s4-exit-report.md:61-62` and `docs/zbot-audit.md:71` say only pinned meshes are loaded. No code checks this.
  `lend()` (`engfuncs.rs:1239`) passes on whatever `maps/<map>.nav` exists. Section 11.3 has the details.

**M3. The respawn/head-aim difference is systematic and unexplained** [read; partly claimed]
- C sends a different `blending[0]` after a respawn than Rust in every recorded run (M4A1: 255 against 116, 4 of 4 each;
  USP: 244 against 0, 2 of 2 each). C under the spy gives Rust's value.
- The documents say the trigger is open (6e-10), and the record does **not** exclude an engine defect. The explanation they
  favour (a gait step with a frame time of 0) does not account for it alone: ReGameDLL returns before it updates the saved gait origin, so the next step should still differ
  (`dlls/player.cpp:8975-9058`).
- Worth testing: the rewind itself moves the victim on C and not on Rust (H3). Section 9.3 gives a test.

**M4. `atan2f` differs on every target, not only wasm** [ran]
- The exit report limits it to a wasm build. **The native x86-64 build also differs** from the i686 reference, in about
  16% of random inputs.
- It is used for rotating pushers (`crates/csrs-world/src/math.rs:137-146`) and by `VecToAngles`/`VecToYaw`. S5 needs it for
  gait and aiming. The three-target check does not exercise it.

**M5. A native game cannot run a bot** [read]
- `run_player_move`, `create_fake_client` and `server_execute` are in the permanent `Context` trait
  (`crates/csrs-game/src/context.rs:372-380`), but are refused unless the game has legacy hooks. Section 10.2.

**M6. The replay and its references prove less than they appear to** [second reviewer, partly read]
- Replay compares Rust with Rust. With four Task 9 fixes reverted, it still reported 0 differing steps of 8,517.
- Recorded hashes are not checked when a log is read. The reference call logs come from an SSE2 engine with an **x87** game
  library, while live sessions use the SSE2 library.
- `scripts/s4-replay.sh` may use a stale binary, and it ignores the recording reader's `truncated` flag.

**M7. Nothing bounds what one network peer can cost** [ran, except the last bullet's reads]
- Unlimited queued pong replies (`crates/csrs-host/src/ws.rs:246`); closing peers held for ever (`:224`), which fills the
  64 places; no limit or deadline on connections that never upgrade; unlimited fragment reassembly; repeated `new`.
- `sv_password` is advertised to clients but not enforced.
- No `Origin` check; a 16 MiB WebSocket message limit (`crates/csrs-ws/src/parse.rs:40`); the default listen address is
  every interface (`csrs-server.rs:70`) [read].
- Medium for trusted local use. **High, and blocking, for any exposed server.**

**M8. A small crafted map can exhaust memory** [ran]
- Faces may share edges without limit (`crates/csrs-bsp/src/load.rs`). It matters once maps come from strangers.

**M9. The removed Condition Zero objects may still be served from cache** [read from local records]
- All 608 were fetched through the public asset host before deletion (they are among the 1,327 objects checked) [ran on
  the local manifests]. The zone caches `/a/` for **one year** at the edge (`docs/STATUS.md`, step 5 of the R2 setup).
- No record shows a cache purge, or a 404 for any of them after deletion. I did not test it, to keep to the restrictions.
- The content addresses are not published, which limits exposure. It is still not shown to be gone.

**M10. The rules that keep game files out check names, not content** [read, second reviewer]
- `rules/server-only.txt` matches `cstrike/maps/*.nav`. `valve/maps/a.nav`, a subfolder, or a renamed mesh passes, and `.nav` is
  an accepted asset type (`paths.rs:17`).
- `scripts/hygiene.sh` checks eight game and capture file extensions, besides size and binary content. It would pass a real `BotProfile.db`, `titles.txt` or `delta.lst`. It does
  not look at history or commit metadata, and nothing runs it automatically.

**M11. Documents still say nothing was uploaded** [read]
- `docs/s4-exit-report.md:50, 52`, `docs/STATUS.md:23`, `docs/s4-results.md:4127` and `docs/zbot-audit.md:213` were true when
  written. D34 records the later upload and its reversal, and these were not updated.

**M12. Fourteen real-library tests pass silently without their inputs** [second reviewer; the mechanism read]
- They skip unless `CSRS_REQUIRE_INPUTS` is set. The headline count of 462 contains none of them.

### 4.4 Low

| # | Finding |
|---|---|
| L1 | `fs.rs:63-67` loads a library from a predictable temporary folder that it did not necessarily create. Use an exclusive, private folder before any shared host [read] |
| L2 | `Adapter.server_commands` (`adapter.rs:303`, pushed at `engfuncs.rs:426`) is kept "for the tests" and grows for the server's life [read] |
| L3 | Argument decoding in some trampolines runs before the panic guard. A panic there aborts, which is defined, but the 6b-R text says the whole body is guarded [read] |
| L4 | `info_values` buffers are freed on reuse where C keeps static memory. A library that kept the pointer would read freed memory [read] |
| L5 | `net.rs:125` builds the MD5 constants with the platform's `sin` at run time. Use the fixed table [read] |
| L6 | `Cvars::set` ignores an unknown name silently, so a misspelled `--cvar` does nothing (`cvar.rs:224`) [read] |
| L7 | No `[profile]` setting: release builds wrap on integer overflow, including in parsers [read] |
| L8 | `csrs-assets` and `csrs-capture` have no unsafe code but do not forbid it [read] |
| L9 | The default random seed is fixed at 1234 (`csrs-host/src/server.rs:33`): right for tests, predictable for play [read] |
| L10 | `stage` keeps an existing object of the same size without checking its hash [second reviewer] |
| L11 | `NestedEvent::AllowLagCompensation` has a misplaced doc comment; many trait methods take raw `i32` flags [read] |

---

## 5. Status of the previous independent review (task 6b)

"Resolved" means I read the change and its regression test, and the test passed in this review's runs.

| Finding | Status | Note |
|---|---|---|
| **C1** memory freed under a live library | **Resolved** | Shared ownership, kept for the process under a real library |
| **C2** self-referencing accessors | **Resolved** | Side table and raw-base pointers; holds by reading |
| **C3** one library per process | **Resolved** | Process-wide claim, never released |
| **H1** public unsafe internals | **Resolved** | Small public surface, `unsafe trait GameLibrary`, compile-fail examples |
| **H2** nested hooks | **Resolved** | The context is lent down; nested chains tested |
| **H3** fixed string arena | **Resolved** | Grows in blocks that never move; a refusal stops the server |
| **M1** stubs leave outputs unwritten | **Resolved** | Aborts by default |
| **M2** panics do not stop the server | **Resolved, wording overstated** | See L3 above |
| **M3** M1 compares too little | **Partly resolved: reopened as H5** | Far more is compared, but with blind spots |
| **M4** Miri stand-in too weak | **Resolved for its cases** | It did not cover `CmdStart`'s buffer (M1 above) |
| **M5** engine scenario on the C store | **Resolved for item 1** | The *mixed* store, native and C classes in one map, is still untested (H6) |
| **M6** foreign and non-UTF-8 strings | **Resolved** | |
| **M7** store calls game code | **Resolved** | Legacy hooks are one removable module |
| L1, L2, L3, L4, L7 | **Resolved** | L2-L4 and L7 by reading |
| L5 | **Open, accepted** | Still syncs every cvar link per call; cost is small |
| L6 | **Partly** | Stale handles are still skipped without a note in two helpers |
| L8 | **Documented** | No unwind information in the variadic entry |
| L9 | **Resolved since** | The seven-load C recording now exists and is equal [ran] |

---

## 6. S4 exit-criteria assessment

### 6.1 The written criteria

| # | Criterion | Verdict | Basis |
|---|---|---|---|
| 1 | Loads the unmodified library; the client accepts the map | **Met** | Library side [ran]; browser side [claimed, recorded] |
| 2 | Two browsers finish a round | **Met on record** | [claimed]; the in-process equivalent [ran] |
| 3 | No prediction error in 10 minutes | **Met as worded, narrow** | 12 min 22 s [claimed]. Walking, turning and jumping on one map. Not covered: ducking, ladders, water, firing, knockback, moving platforms, other players, latency or loss |
| 4 | Coverage table of engine functions | **Met, two entries understated** | H4 |
| 5 | World queries bit for bit | **Met on record** | 483,034 queries [claimed]; unit tests [ran] |
| 5b | Unsafe only in the FFI crates, "with two notes" | **Met** | Both exceptions are justified (section 8) |
| 6 | Engine independent of `csrs-abi`; synthetic game builds for wasm | **Met** | Dependency direction [read] |

No criterion fails as written. The gaps are in what the criteria did not ask: untrusted input, custom maps, and hits on
moving targets.

### 6.2 Feature areas

| Area | State | Evidence strength |
|---|---|---|
| Movement, collision, visibility | Works | Strong: bit-level comparison |
| Weapons and prediction | Works | Strong for calls; hit registration only on **standing** targets |
| Grenades, bomb, rounds, respawn | Works | Good: real-library tests plus C sessions |
| Hostages, classic and improved | Works | Good |
| Level changes | Works | Good: seven loads against C. H2 is a defect on this path |
| Sound and events | Server messages correct | Good on the server. Not confirmed by ear |
| Multiplayer | Two browsers; headless players with bots | Moderate: no long run, no full server |
| Custom CS 1.6 maps | **Not validated; two known aborts** | H4 |

### 6.3 Outstanding manual checks

These are **unavailable, not failed**.

| Check | Needed before formal S4 acceptance? |
|---|---|
| Human against bot in a real browser | **Yes**, once. The headless run covers the server; nothing covers the client with bots |
| A full round, two players | **Yes** (PT phase 2) |
| Replay of that recorded session | **Yes** (cheap once recorded) |
| Radio playback, all 42 files | **Yes**, by ear |
| Blood effects | **Yes: look once and record the answer.** If absent, find out why before S5's damage work |

On the last two: the server's messages match C, so the likely places for a fault are asset delivery (radio) and the
client's own event or decal code (blood) [inferred]. One run of the same browser against the **C** server settles it: if C
shows the same, it is not an S4 defect.

---

## 7. Engine API coverage

159 functions: **108 implemented** (95 called in a test by the real library, 13 never), **51 unsupported** (8 stubs, 43
missing).

**The 51 unsupported functions, classified** [read, from each call site]

| Class | Count | Slots | Needed before S5? |
|---|---|---|---|
| **Missing engine capability, reachable in multiplayer** | 2 | 35 `TraceModel`, 105 `NumberOfEntities` | **Yes** (H4) |
| **Optional or single-player features, off here** | 8 | 18 changelevel list, 79 save/restore, 94 auto-aim, 97 end section, 135 group traces, 149-151 tutor | No |
| **Legacy ABI operation, already replaced** | 3 | 132-134 delta field access; the encoders are native | Never |
| **No caller in ReGameDLL** | 38 | 7, 8, 11-13, 15, 24, 25, 27, 32, 37, 38, 42, 62, 76-78, 80, 85-89, 98, 100, 101, 114, 127, 128, 136, 139, 144, 145, 152-156 | No. Do not implement them for completeness |

**Other fail-stops a custom map may reach** [read]: sequence groups stored outside the main model file
(`Mod_LoadCacheFile`), and `FindEntityByString` on keys that are not supported. Keep the fail-stop, and list them for map
authors.

**Two capabilities are missing that no slot count shows:** the lag-compensation rewind (H3), and the portal-camera merge of
client visibility (known and documented; only matters on maps with cameras).

The 13 functions implemented but never called by the real library (52, 55, 64, 66, 68, 73, 82, 93, 117, 119, 130, 141, 158)
rest on unit tests only. That is acceptable if the table keeps saying so.

---

## 8. FFI and memory safety

**Overall: good.** The design is sound by reading. One contract breach was found (M1), and its effect today is low.

| Question | Assessment |
|---|---|
| Ownership and provenance | Sound. Pointers given to C come from raw allocation bases |
| Aliasing and reentrancy | Sound. The context is lent into each call and returned; nested calls are tested |
| Entity and string lifetimes | Sound. Serial-checked handles; string blocks never move or shrink |
| Process-lifetime allocations | Intentional and needed, since the C library cannot be safely unloaded. Bounded, except L2 and a small per-map growth in `blend.rs` |
| Shutdown and level changes | Sound. Seven loads, and two maps under both fills [ran] |
| Panics across FFI | Contained; the first one poisons the adapter and stops the server |
| Variadic functions | Correct for i386 cdecl, in a small assembly entry |
| Movement buffers | The pmove lending is careful. The usercmd is not (M1) |
| Studio and hitbox interface | Sound: checked model tables, checked cache pointers |

**The `csrs-fs-stdio` exception**
- **Necessary:** yes. ReGameDLL opens `filesystem_stdio.so` from the working directory, and no engine slot replaces it.
- **Isolated:** yes. It is its own crate, with one useful method; every other method aborts. It can go when ReGameDLL goes.
- **Correct:** yes for that method.
- **Safely exposed:** mostly. Fix the temporary folder (L1). Its C entry should be marked unsafe, as it stores a caller's
  function pointer. Installing it also changes the process's working directory, which deserves a documented warning.

**Checking tools**
- Miri covers the adapter under both borrow models, on x86-64 [ran] and i686 [claimed]. It cannot run the real library, so anything only the
  real library triggers is covered by Valgrind or by nothing.
- The Valgrind evidence is from 6b-R, **before** the movement, bones and bot paths existed [claimed]. Re-run it once on a
  bot session before S5.
- The intentional leaks are itemized and reasonable.

**Untrusted input, by where the server runs**

| Input | Trusted local | Network-facing |
|---|---|---|
| Client messages and movement | Bounds-checked and fuzzed; fix H1 and H2 | Also needs M7 |
| WebSocket layer | Framing is sound by reading; **no fuzz target** | Needs one, plus M7 |
| BSP maps | No memory error found; resource use unbounded (M8) | Accept only maps you chose |
| Models, textures, sounds | Parsers are bounds-checked Rust; no fuzz target for WAD, sprite or `.res` | Low exposure: not client-supplied |
| Navigation meshes | **Parsed by unsafe legacy C++** (11.3) | Same; not reachable by clients |
| Server-issued client commands | No path found from client text to the server console | Same |

I found no out-of-bounds access, code execution, path traversal or traffic amplification reachable by a client.

---

## 9. Gameplay correctness and determinism

### 9.1 Determinism

The simulation takes time and the random seed as explicit inputs, and the engine does not read a clock. That is the right
design for wasm and for a Cloudflare host. Remaining platform dependence: `atan2f` (M4), and `sin` in a table (L5).

### 9.2 Lag compensation

- **Is it an S4 exit requirement?** No. The written criteria do not name it, so it does not block acceptance as a criterion.
- **Is it a rules feature for S5?** No. It is **engine** work: it needs each client's recent frames, which the snapshot
  history already keeps, and it wraps the movement call.
- **So:** finish it as an engine stage, **before the weapons are ported**. Otherwise every recorded weapon scenario with a
  moving target differs from C for a reason unrelated to the port.
- **Zero prediction errors say nothing about this.** Prediction compares a player's *own* movement on both sides. Hit
  registration depends on where the server places *other* players.

### 9.3 Animated hitboxes and the head-aim difference

What is established: the hitbox trace on *given* bones matches C [claimed, task 4], and a standing target gives the same
hits on both servers in the 6d-5 session [claimed]. What is **not** established: that both engines give the game the same
animation state after a respawn (M3).

A test that can settle it, in order of cost:
1. Log `blending[0]`, `gaityaw`, the saved gait origin, `frametime` and `origin` for the victim, for the first 20 commands
   after a respawn, on both servers without the full spy.
2. Run the C server with `sv_unlag 0`. If C then gives Rust's values, the rewind is the cause and H3 fixes it.
3. If not, compare the first command where a value differs.

### 9.4 Comparison with C

The call-for-call comparison is the strongest evidence in the project and covers real play. Its limits are H5, M6, and that
the spy changes C's behaviour in the M3 case. Frame times and the seed come from the reference log, so the comparison
shows equal *reaction* to the same inputs, not equal pacing.

---

## 10. S5 architectural readiness

### 10.1 What is ready

- **The D21 separation is real.** `csrs-engine` does not depend on `csrs-abi`. The native interface uses serial-checked
  handles, lossless byte strings, whole messages and explicit random numbers, with no unsafe code.
- **The legacy surface is removable:** one module and four call sites.
- **Transport and clock are outside the engine.** It runs over memory or WebSocket, which suits native Linux, wasm and a
  later Cloudflare host.
- Crate dependencies have no cycles, and the crate sizes are reasonable. No broad restructuring is warranted.

### 10.2 What is not

| Gap | Why it is cheaper to fix now |
|---|---|
| **Mixed Rust and C++ entities** (H6) | It decides the shape of every S5 milestone |
| **Native bots cannot issue moves** (M5) | It changes the `Game` contract. C runs bots inside `StartFrame`, after the round logic and before entity physics (`dlls/client.cpp:3965-3989`). Suggested: the game returns bot commands as data, and the engine runs them at that same point |
| **Lag compensation** (H3) | Every moving-target weapon reference depends on it |
| **The comparison tool** (H5) | S5's per-feature loop relies on it |

### 10.3 Recommendation: side by side, not mixed

Build `csrs-rules` as a pure-Rust game from the start, and keep ReGameDLL as the **reference**, in a separate process with
the same engine, map, seed and scripted inputs. Compare each feature's messages and entity state, as the per-feature loop
already plans. Only the shared world is dropped.

- **Gain:** no imitation of C++ layouts; no new unsafe code in the rules; every milestone is idiomatic Rust.
- **Cost:** the pure-Rust game is not a full game until late, and random draws diverge while features are missing. Scenarios
  must therefore be per feature, with draws labelled by caller.

Confirm it with a short spike that includes a *hard* case: one native entity inside a grenade's blast radius, beside a C++
player. My reading predicts the mixed world fails it.

**Small clean-ups to take as they are touched, not before:** typed flags instead of `i32`; `take_cd_audio_track` out of the
permanent trait; the flat entity record split only where a native class benefits.

---

## 11. Bot and navigation readiness

### 11.1 zBot and the improved hostages

| Item | Status |
|---|---|
| Start, spawn, movement, combat, buying, radio, bomb, hostage rescue | Equal to C in four sessions; re-run here, and again with the comparison gaps closed [ran] |
| Bots removed at level change | Fixed in Task 9; tested in process (`tests/bots.rs`) [ran] |
| **A level change with bots, against C** | **Not recorded.** All four sessions use one map |
| Server and per-map configuration files | Run at C's points, by reading (`csrs-engine/src/lib.rs:1244, 1383`). The same order as the C sessions [claimed]. I found no test dedicated to the per-map files |
| Mesh generation | Done on the **C** server only. The Rust server only loads |
| Human against bot | Headless only (6.3) |
| Command padding | Wrong in the real buffer (M1) |

This is a good reference set for S5. Add one session with a level change while bots are playing.

### 11.2 Interface for native bots

See M5. Otherwise the interface suits them: traces, visibility, entity search and random numbers are all available.

### 11.3 Navigation mesh security

- **What is wrong in the bundled loader:** it reads a length from the file and copies that many bytes into a 256-byte stack
  buffer without a check (`game_shared/bot/nav_file.cpp`, `PlaceDirectory::Load`) [read]. A malformed `.nav` is memory corruption. Upstream fixed it in
  `2b31a76`, which the reference library lacks.
- **Are the pinned hashes enforced before each legacy load?** **No, only documented.** The scripts print hashes into run
  records; nothing refuses a mismatch. Replacing `maps/<map>.nav` is enough to reach the unsafe loader.
- **Who can do that:** someone who can write to the server's data folder. No client message reaches it. The risk is low, but
  the documentation states a protection that does not exist.
- **Now:** refuse an unpinned `.nav` in `lend()`, in the engine's own code, with an explicit operator override.
- **S5:** a native parser that returns errors, checks every count against the bytes left, and limits areas, spots and
  connections. Give it a fuzz target from its first commit, with the pinned meshes as seeds. Match `2b31a76` in behaviour,
  not by translation.

---

## 12. Asset security, provenance and public release

### 12.1 Storage and delivery

| Question | Finding |
|---|---|
| Is the R2 rollback sound? | **Yes, by the local records.** The before and final listings are identical (4,887 objects, same checksums), and all 608 keys are absent from the final one [ran on the records] |
| Is the removed content unreachable? | **Not shown** (M9) |
| Do normal sessions fetch Condition Zero files? | Not from the current manifest, which predates them. The profile design puts them in `sets.base`, so a server offering that profile sends them to **every** player. Acceptable for a private bot server; keep it a separate manifest |
| Is the standard store private? | **No.** The 4,887 original game files are readable without signing in by anyone who knows the address, and `m/latest.json` leads to the full list [second reviewer] |

**Recommended design for personal use (not implemented):** a small Worker on the player's own hostname serves `/assets/` from
a private R2 binding, behind Cloudflare Access, and the public domain is detached from the bucket. Same-origin requests
avoid the cross-origin sign-in problems that Access alone has with `fetch`. The Worker must validate the Access token
itself. The loader must treat a sign-in redirect as "sign in", not as a missing file. The edge cache must not answer before
the check.

**Access control is not legal permission.** It limits who can download. It does not decide whether the files may be copied
or shared.

### 12.2 Provenance

Names, sizes and hashes are pinned for the upstream archives and the meshes; all 610 profile files match [claimed]. Git
history holds no game bytes: 1,587 blobs scanned [second reviewer].

### 12.3 Public release (D33, D34)

**Engineering work, none of it blocking S5:**

| Item | State |
|---|---|
| Builds and passes unit tests from a fresh clone | Yes [second reviewer] |
| A stranger can **play** | **No.** There is no README, no tool to find or check the user's own game folder, and the on-demand loader is only on a private branch |
| Independent of the owner's infrastructure | Not yet: the reference image and recordings are private |
| Release audit | Needs a content check (hashes of known game files), not only extensions (M10) |
| Commit metadata | A personal e-mail address is in 12 commits, **already on the remote** [ran]. Decide before publishing; a clean repository is simpler than rewriting history |
| NOTICE | Misses the mirrors of Valve's `studio.h` and `r_studioint.h` and the ReGameDLL-derived delta encoders |

**Questions for a qualified person, not for engineering:** how the Half-Life SDK's non-commercial terms combine with this
repository's GPL licence; the standing of ReGameDLL's reverse-engineered origin; and any sharing of game or Condition Zero
files, with or without a sign-in.

---

## 13. Required corrections before S5

"Before S5" means before any gameplay is ported. The order is the suggested one.

| # | Correction | Why before S5 | Accepted when |
|---|---|---|---|
| **R1** | Fix H1 and H2 | Any client can stop the server, and S5 tests will use many clients and level changes | Two tests fail on `c0d23e0` and pass after: (a) 64 clients with the same name containing `..` join, each ends with a distinct, valid name, each frame under 10 ms; (b) a consistency answer for the previous map drops or re-asks that client and the server continues |
| **R2** | Implement slots 35 and 105 | They abort the server on maps that are in scope; both are engine work | Values equal to C's for both, in a recorded C session. The two probe maps of section 3.2 run 60 s without an abort. One unmodified community map using each entity plays a round |
| **R3** | Implement the lag-compensation rewind (H3) | Weapon references with moving targets are meaningless without it | With a target running at 250 units/s: at 0 and at 100 ms added latency, the hit, hitgroup and damage of **every** shot (at least 50 per case) equal C's. With `sv_unlag 0` also equal. Rewound players are restored exactly after each command. The "would rewind" message is gone |
| **R4** | Fix the comparison tool (H5) | It is S5's judge | Compared keys are defined per function. Any fact not compared must be in the justified list, or the test fails. "Not recorded by us" must be 0. One injected-fault test per compared key type. All C sessions pass again |
| **R5** | Zero the real usercmd buffer (M1) | The evidence is false, and the fix is small | The Miri probe reads all bytes of the buffer passed to `CmdStart` without an error, on both architectures |
| **R6** | Enforce the mesh pins (M2) | Bot references depend on the mesh, and the bundled loader is unsafe | A `.nav` with one changed byte is refused before the library sees it, with a clear message. The pinned ones load. The override needs an explicit flag |
| **R7** | Put `atan2f` in `csrs-math` (M4) | Gait, aiming and rotating entities all use it; changing it later invalidates references | Equal to i686 glibc on at least 10 million inputs plus edge cases, on i686, x86-64 and wasm32. A rotating entity is in the three-target check |
| **R8** | Investigate M3 for a limited time | It may be an engine defect, and it decides which body is hit | The steps of 9.3 are run. Either the cause is fixed and C and Rust agree in 4 of 4 runs, or the first differing value and its source are written down and the owner accepts it |
| **R9** | Decide the S5 architecture (H6, M5) | It shapes everything after | The grenade spike of 10.3 is run and recorded. `BUILD-PLAN.md` S5 has the decision and sub-milestones. The bot-command contract is written, and a synthetic native bot walks using it, without legacy hooks |
| **R10** | Make the references trustworthy (M6) | S5 compares against them for months | Every recording has a pinned hash, checked when read, with its engine and library named. One bot session is recorded with the **SSE2** library and is equal. One includes a level change with bots. Replay refuses truncated files and stale binaries |
| **R11** | Correct the documents | The next stage will trust them | The statements in H3, H4, H5, M1, M2, M4 and M11 are corrected in place |

**Owner actions**

| # | Action | Timing |
|---|---|---|
| **O1** | The manual session of section 6.3 | Before **formal S4 acceptance** |
| **O2** | Purge the 608 object addresses and the profile manifest from the edge cache, then record the answer for each (M9). It changes cloud state, so it needs your approval | **Soon; independent of S5** |
| **O3** | Decide about the openly readable standard store (12.1) | Soon; independent of S5 |

R1, R5, R6 and R11 are small. R3 and R9 are the substantial ones.

---

## 14. Improvements that can be deferred

**Before the server is reachable by anyone untrusted** (not needed for local S5 work):
- All of M7: limits per peer, deadlines, an enforced password, an `Origin` check, a small message limit, a local default
  address. Limiting the pong queue and adding the closing deadline are cheap enough to do alongside R1.
- Fuzz targets for the WebSocket handshake and parser, and for WAD, sprite and `.res` files.
- Memory and time limits for maps (M8).
- L1, L7 and L9.

**During S5, when the code is touched:** L2 to L6, L8, L10, L11; a Valgrind run on a bot session; native methods for unused
slots only when a native class needs one.

**Performance and operations**
- Recorded figures are comfortable: median frame 0.2 to 0.8 ms, worst 99th percentile 4.2 ms, maximum 6.9 ms, against
  10 ms; memory 56 to 60 MB over 128 s [read from the run's metrics].
- **Unmeasured:** more than a few players, and any session longer than about 12 minutes. Run 32 bots for an hour once
  before planning a deployment.
- Chromium's memory growth also appears against the C server [claimed], so it is not an S4 defect. Deferring it is right.
- Test harness: one command for "everything, inputs required", and a visible count of skipped tests (M12).

**Before a public release:** section 12.3 and M10.

---

## 15. Recommended S5 milestones

Each milestone ends with a C comparison of its own scenario. "Pure Rust" assumes the decision in R9.

| Milestone | Content | Exit check |
|---|---|---|
| **S5.0 Gate** | R1-R11 | Section 13 |
| **S5.1 Skeleton** | `csrs-rules` runs a map: spawn points, players, teams, joining, basic map entities. Unknown classes are listed, not fatal | An unmodified browser joins, walks and changes level for 10 minutes without a prediction error |
| **S5.2 Rounds and money** | Round timer, win conditions, money, buy menu | Message streams equal C's over three scripted rounds |
| **S5.3 Weapons** | Weapon data, spread, recoil, damage, armour, grenades. One weapon family at a time | Per weapon: shots, random draws, damage and money equal, for standing **and moving** targets |
| **S5.4 Objectives** | Bomb, then the classic hostages | Plant, defuse, explode and rescue scenarios equal |
| **S5.5 Map entities** | Doors, trains, buttons, triggers, breakables, `game_*` | Stock maps load with no unknown class; a chosen set of community maps plays |
| **S5.6 Core complete** | ReGameDLL not loaded; no unsafe code in the process | Two browsers play a full match; the same build runs as wasm32 with equal tick hashes |
| **S5.7 Navigation** | Hardened parser, path finding; mesh generation last | Fuzzed; same paths as C for a fixed set of queries |
| **S5.8 Bots** | Profiles, states, buying, combat, objectives | Human against bot in a browser; behaviour within agreed limits of C |
| **S5.9 Chatter** | Phrases, places, radio | Same events in the same situations. Compare behaviour, not draws: C uses libc `rand()` |
| **S5.10 Improved hostages** | `CHostageImprov` and its local navigation | The `cs_office` scenario |

- **S5.6 is the real finish line.** It removes the 32-bit library, all FFI and the `csrs-fs-stdio` exception. Bots, chatter
  and improved hostages (about 39,600 lines of C++ [claimed]) are optional after it and should not delay it.
- Bots should be compared by **behaviour** from S5.8 on. Call-for-call equality would force a translation of the C++ design.
- The plan's effort figures are labelled guesses. I have no basis to improve them.

---

## 16. What could not be independently verified

**Accepted from records, not re-run**

| Claim | Why |
|---|---|
| Browser results: two browsers finish a round (M3), 12 min 22 s without prediction errors (M4) | The browser harness needs 8,000 MB of free host memory; about 6,300 was free |
| World parity over 483,034 queries | Not part of the suite I ran |
| The head-aim runs on C | Same memory guard |
| Valgrind results | From 6b-R; not repeated |
| Headless players against bots over the network; the recorded session's replay | The second reviewer replayed an earlier recording, with 0 differing steps |
| How the C recordings were made | Their hashes are recorded but not enforced (M6) |
| The R2 state today, and what the asset host returns | No cloud access, by instruction |
| The 610 pinned profile files | Not re-hashed |

**Assumptions in this review**
- The 25-unit lag-compensation error comes from source and default settings. I did not measure it in play.
- That the mixed world fails is from reading ReGameDLL. No native entity was run beside it.
- The stock client's path to H2 is inferred; the probe sends the late answer directly.
- Findings marked [second reviewer] are from delegated reviewers in this session.

**Never exercised by anyone, as far as I can find:** a server with more than a few players; packet loss with the real game;
a player killed while moving, compared with C; a level change with bots compared with C; any community map before this
review.

---

## 17. Final decision

### Approve with required corrections

- **Approved:** the S4 architecture, the FFI design, the engine's conformance to C over the tested range, and the Task 9
  bot and hostage validation.
- **Conditions before S5 gameplay work:** R1 to R11.
- **Condition before formal S4 acceptance:** the owner's manual session, O1.
- **Not approved:** exposing this server to an untrusted network (M7), or publishing the repository (12.3).

**Why not a plain approval:** a player can stop the server, common maps can stop it, and the documents state protections and
comparisons that do not exist.

**Why not a rejection:** every written exit criterion is met, on evidence I re-ran or on its record. The faults found are
local to one place each, and closing the comparison gaps exposed no hidden divergence. Nothing found requires the
foundation to be rebuilt.
