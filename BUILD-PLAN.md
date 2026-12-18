# Build plan: csjs-rs

Written 2026-11-28 from the finished feasibility study (`docs/FEASIBILITY.md` and its companion docs). This is the **execution
plan**: what to build, in what order, how each stage is proven, and when to stop and ask. It does not replace `docs/plan.md`
(the study's staged table), it turns that table into work you can start.

Tags used everywhere: **[verified]** came from the study (read, run or measured), **[inferred]** reasoning not yet tested,
**[proposal]** something this plan adds that the study did not contain. Effort figures are the study's guesses for one person
learning as they go, part-time, in focused working days.

---

## 1. Goal, non-goals, definition of success

**Goal.** Learn Rust, WebAssembly and game-server internals by rebuilding the server side of the CSJS Counter-Strike 1.6 stack
(Xash3D engine core, ReGameDLL game rules, Metamod-P and AMX Mod X hooks) as modern, WASM-friendly Rust, one proven slice at a time.

**Product requirement (from you).** The browser client downloads only the files the current map needs, never one large archive.
This is stage A0 and it does not depend on any Rust server work.

**Non-goals.**
- No bots *(superseded by D32, 2026-12-15: ReGameDLL's own bots become S4 task 9; native Rust bots, navigation,
  chatter and the Condition Zero hostage AI join S5; `docs/zbot-audit.md`)*. No `.amxx` plugin compatibility unless stage 7 decides otherwise. No native Steam client support (UDP is optional).
- No changes to the browser client's engine or protocol: the **unmodified client is the oracle** for every server stage.
- **No Rust client rewrite (D17, 2026-12-08).** The original browser client (Xash3D FWGS + cs16-client, built with Emscripten) is the
  compatibility target. Client-side Rust work is limited to test tooling (for example replaying the client's own movement code).
- No game assets in the repo, ever (`valve.zip`, maps, models, sounds, delta.lst from the game folder, packet captures that may contain file bytes).
- Cloudflare Durable Objects is a nice-to-have target (stage 6b), never a requirement.

**Success, in order of ambition.**
1. A0: first visit to a map downloads roughly a quarter of today's archive, later maps only their delta.
2. S1: the unmodified browser client joins and walks on a Rust game library, no rubber-banding.
3. S4: a Rust engine hosts the unmodified ReGameDLL and two browsers finish a round.
4. S6: a Rust engine plus Rust rules runs as WebAssembly and the browser client plays on it.

Anything past 2 is a bonus. Stop whenever the learning stops paying off.

---

## 2. Ground rules (carried from the study, binding on every session)

1. **Stop-and-ask after every stage.** Finish, update `docs/STATUS.md`, commit, report numbers against this plan's guesses, wait.
2. **Measure, don't assume.** Every "it works" line in this plan is a test or a measurement. A stage is not done on "it compiles".
3. **Oracle first.** Before writing a Rust replacement, capture what the C original does (messages, pmove results, function calls) and
   keep it as a golden file. Tests compare Rust output with the golden files.
4. **Public-repo hygiene.** Names, sizes and hashes may be committed. Asset bytes, `valve.zip`, raw captures, R2 keys, tokens,
   hostnames (listed in the gitignored `private/hygiene-patterns.txt`, never in the repo), project ids and server IPs may not. Test fixtures are **synthetic** (generated in the test).
   Run a grep for those strings before every commit.
5. **Licensing per file.** New files get `SPDX-License-Identifier: GPL-3.0-or-later`. Anything that mirrors HLSDK structs is listed in
   `NOTICE`. Before porting code from ReGameDLL check `git blame` for which files the MIT transition really covers [verified need, `licensing.md`].
   **Done early for the movement code (D17, 2026-12-08): `licensing.md` section 4.** Repeat the review for each newly ported file group (S5).
6. **Read-only references.** `~/code/csjs` and `~/code/csjs-wasm-server` are never modified from this repo. A0's loader changes go on a
   branch of your fork, not in references.
7. **Small commits, one stage per branch** (`stage/a0`, `stage/s1`, `stage/s2`, ...), merged to `main` when the stage's exit checks pass.
   *Reconciled 2026-12-08 (D17), no commit rewritten:* `stage/a0` had also carried S0.5 and the S2 work.
   - `main` was fast-forwarded to `59ac855`, the end of A0 and S0.5, both signed off.
   - `stage/a0` points there too, as `origin/stage/a0` does.
   - The S2 commits (`2ca37fd` and the sessions 9-10 commit) are on `stage/s2`.
   - `stage/s1` branches from `stage/s2`, because S1 uses `csrs-pmove`.
   - `stage/s2` merges to `main` once its live criterion passes in S1, and `stage/s1` after that.
     **Done 2026-12-08 (D18)**: both were fast-forward merges (`main` already contained both branches' history), so no
     merge commit was needed and no commit was rewritten.
   - `stage/s3` merged into `main` on 2026-12-11 (D20), again a fast-forward. `stage/s4` branches from that `main`.
   - From S3 on, a stage branch starts from `main` (`stage/s3`).
   - Nothing is pushed without your go-ahead.
8. **Quote nothing long from the references.** Cite file and line, paraphrase.

---

## 3. Fixed facts to build against (all [verified] in the study)

| Fact | Value |
|---|---|
| Compatibility target | Unmodified browser client: same Xash3D FWGS tree compiled with Emscripten, plus cs16-client `cl_dll` |
| Protocol | Xash3D protocol **49** only (not GoldSrc 48) |
| Transport | WebSocket `/ws`, one binary message = one datagram, no extra framing, no split packets; `/healthz` returns 200; 60 s idle timer; 64 peers |
| Game library contract | `GiveFnptrsToDll`, `GetEntityAPI2`, `GetNewDLLFunctions`; **159** `enginefuncs_t`, **50** `DLL_FUNCTIONS` (`INTERFACE_VERSION` 140), **5** `NEW_DLL_FUNCTIONS`; physics interface v6 |
| Entity creation shortcut | `Server_GetPhysicsInterface` then `SV_CreateEntity` (no per-classname exports); proven by the stub, 101/101 entities on `de_dust2` |
| ABI | i386 System V, cdecl. i386 and wasm32 layouts identical for all 27 measured sizes/offsets |
| Map CRC | CRC-32 over BSP lumps 1-14, no final XOR; Rust reproduces it (`de_dust2` = 1159425449) |
| Sign-on | `getchallenge` -> `connect` -> `new` -> `sendres` -> `spawn` -> `begin`; server sends delta tables and user-message registrations, so the client adapts |
| Netchan | sequence/ack/reliable bits, qport, optional 64-bit cookie, fragments, LZSS (4096 window) |
| Sizes | Engine dedicated core ~66k lines; ReGameDLL rules 86.5k (~72k without bots); server pmove 3.3k |
| HUD contract | 73 user messages shared by ReGameDLL (83 registered) and the cs16 HUD (79 hooked); minimal slice needs `ResetHUD InitHUD Health CurWeapon WeaponList SetFOV TeamInfo ScoreInfo` |
| Engine-side game encoders | `Entity_Encode`, `Player_Encode`, `Custom_Encode` named in `delta.lst`; register through `pfnDeltaAddEncoder` or prove the engine copes (untested) |
| Today's assets | one 421,881,826-byte `valve.zip`, 5,095 files, 739 MB unpacked, 25 maps |
| Engine hook for A0 | `Module.onMapResources(map, resources)` exists in the wasm engine; declared in `xash.d.ts:28`, **not implemented** in the TS client |
| Measured map sets | global 499 files / 47.2 MB; map-specific 43.5 MB (`de_dust2`), 51.3 MB (`cs_office`) |

Not yet measured (do not state as fact): effect of today's server/client pmove differences on prediction; whether the client copes
without the game delta encoders; whether tens of MB downloaded during sign-on hit a timeout; the client-only base asset set;
Durable Object behaviour on the real edge.

---

## 4. Environment and tools

You do **not** need Ghidra or any disassembler: every component that runs code is open source, and the closed part is data, not code.

| Need | Tool | Notes |
|---|---|---|
| Rust | stable via `rustup`, plus targets `i686-unknown-linux-gnu`, `wasm32-unknown-unknown`, `wasm32-wasip1` | Existing image `rust:1-bookworm` (kept from the study) with `gcc-multilib` for i686 |
| 32-bit C build | `gcc-multilib`, `libc6-dev-i386` | needed to host i386 `cs_server.so` and to build the stepping-stone pmove with the `cc` crate |
| Reference run | the unmodified `csjs-public-server` image, `--network none` for offline tests | oracle for server behaviour |
| Fuzzing | `cargo-fuzz` (nightly) | stage 3 |
| Wasm host | `wasmtime`, Node 22 | stage 6 |
| Debug | `strace`, `gdb` (i386), `hexdump` | in the container, not on the host |
| Lints (D18) | `clippy` 0.1.100 in the local `csrs-rust-i686` image (Rust 1.100.0, from `rust:1-bookworm` `sha256:75d26c23…`) | `scripts/clippy.sh`: whole workspace (host target) plus the i686 crates, `-D warnings`, offline. The image's Dockerfile adds the component; an older local image gets it as one extra layer (needs the network once) |
| Edge (optional) | `wrangler` | 6b only |
| Browser | any Chromium with DevTools | A0 and every "client joins" check |

Rule of thumb [proposal]: do builds and runs in the container as your user, so no root-owned `target/` directories appear again.

---

## 5. Repo layout [proposal]

```
csjs-rs/
  Cargo.toml                 workspace
  crates/
    csrs-assets/             A0 CLI: scan, deps, trace, sets, plan-upload
    csrs-abi/                #[repr(C)] mirrors of the engine/game structs + layout assertions
    csrs-spy/                S0.5 cdylib shim that wraps the real cs_server.so and logs
    csrs-capture/            WebSocket capture proxy (bin)
    csrs-game-thin/          S1 cdylib: thin Rust game library
    csrs-math/               S2 deterministic sinf/cosf/sincosf (Arm port; MIT OR Apache-2.0 WITH LLVM-exception)
    csrs-pmove/              S2 Rust pmove (parity harness: csrs-spy's pm-replay)
    csrs-pmove-dll/          S2 csrs-pmove behind GetEntityAPI, for pm-replay and S1
    csrs-bitio/ -lzss/ -netchan/ -delta/ -msg/ -signon/     S3 protocol crates
    csrs-bsp/ csrs-world/    BSP hulls, clipnodes, traces (S4)
    csrs-engine/             S4 core: Server, loop, transport, clients, enginefuncs logic (no unsafe)
    csrs-ws/ csrs-host/      S4 native host: WebSocket framing (no outside crates), files, clock, csrs-server
    csrs-probe/              S4 headless client from the S3 client-side crates (tests, fuzzing, comparisons)
    csrs-gamedll/            S4 FFI host: loads the C-ABI game DLL, the only S4 crate with unsafe (D20)
    csrs-rules/              S5 CS rules in Rust, behind a trait
    csrs-host-wasm/          S6
    csrs-host-do/            S6b (optional)
    csrs-hooks/              S7
  experiments/               existing (bsp-map-crc, abi-layout, rust-gamedll-stub, do-tick-jitter, map-deps)
  docs/                      existing study + one doc per finished stage
  testdata/                  synthetic fixtures only
  private/                   gitignored: captures, game-data mounts, golden files derived from game data
                             (also `private/archives/`: UA's bundles, release packs, snapshots, images)
  upstream/                  UA: manifest, rebuild instructions and offline reference Dockerfile (text only, no upstream bytes)
  LICENSE NOTICE licenses/
```

Golden files derived from running the real game (user-message payloads, pmove traces) contain behaviour, not assets, but treat them as
private until you have looked at them; commit only small, reviewed excerpts.

---

## 6. Milestone map

| ID      | Stage                                                | Depends on                       | Effort (guess)         | Done when (short)                                                                         |
| ------- | ---------------------------------------------------- | -------------------------------- | ---------------------- | ----------------------------------------------------------------------------------------- |
| A0      | On-demand assets                                     | nothing                          | 9-17 d                 | first visit ~base + 47 MB + 43 MB; 2nd visit manifest only; map change fetches delta only |
| S0.5    | Spy shim *(proposal)*                                | nothing                          | 4-8 d [proposal guess] | logs engine-call census, user-message payloads, pmove traces from a real round            |
| S1      | Thin Rust game library                               | S0.5 helpful, not required       | 10-20 d                | unmodified client joins `de_dust2`, walks, jumps, ducks, HUD health, no rubber-banding    |
| S2      | Rust pmove + parity harness                          | S1 (captures from S0.5)          | 10-15 d                | bit-identical vs C on 10,000+ recorded usercmds                                           |
| S3      | Protocol crates                                      | captures                         | 15-25 d                | 100 % of captured packets parse and re-encode byte-identically                            |
| S4      | Rust engine hosting unmodified ReGameDLL             | S2, S3, S0.5                     | 40-80 d                | two browsers buy, shoot, finish a round; no prediction errors in 10 min                   |
| S4-R    | Remediation of the S4 completion review *(D35)*      | S4                               | 15-30 d [guess]        | R1-R11 of the review met by its criteria; A1-A5; matrix `docs/s4r-remediation.md`. **Closed 2026-12-17 (D41); S4 closed** |
| PT      | Interactive playtesting and live diagnostics *(recurring)* | phase 1: S4 task 5c; phase 2: S4 | 3-6 d + 6-12 d [guess] | phase 1: you play the Rust server in your browser while its console, traces and metrics are watched live; phase 2: the same with ReGameDLL gameplay, markers, recordings and an end-of-session report |
| S5      | Port the rules to Rust (pure Rust, side by side; D35) | S4-R (accepted, D41); the disk audit reviewed | 80-200+ d              | S5.6: ReGameDLL not loaded, two browsers play a full match, wasm32 tick hashes equal      |
| S6      | WebAssembly build                                    | S5 (or the early slice, see 6.1) | 10-20 d                | wasm server plays like S4, memory measured                                                |
| ~~S6b~~ | ~~Durable Object host~~ **dropped (D8, 2026-12-07)** | S6                               | (5-10 d)               | not attempted: no internet hosting for now                                                |
| S7      | Rust hook API, optional wasm plugins                 | S4 (behavioural references: UA)  | 10-20 d                | Rust and wasm plugin both do "welcome" and "kick by name"; a trapping plugin is unloaded  |
| UA      | Upstream preservation and archival *(added 2026-12-13; runs alongside, blocks nothing)* | nothing | 4-8 d [guess]          | the reference server image is rebuilt with networking disabled from the archive alone; its binaries match the original's hashes or every difference is explained |

Sum of guesses: about **185-400 focused days** (about 180-390 without S0.5 and 6b; S6b is dropped by D8, so 180-390 is the current range). The wide top end is almost all S5. UA adds 4-8 d.

### 6.1 Order I recommend
1. **A0 first.** It is the only stage that serves a product requirement today, it is a small, self-contained first Rust program (a CLI),
   and it needs no knowledge of the protocol. Do S0.5 alongside or right after.
2. S1, then S2 (offline, with C as oracle), then S3 (offline, with captures as oracle), then S4.
3. **Decision point after S4** (see section 12, D2): either grind through S5 for a pure-Rust server, or take an early WebAssembly
   milestone **[proposal]**: put the S1 thin rules slice behind the S5 `GameRules` trait, host it in the Rust engine, and build *that*
   to wasm. It plays only "walk around a map", but you learn the wasm hosting problems (tick loop, transport, preprocessed map blobs)
   without waiting 80-200 days for full rules. The study's stage 6 assumes S5 is finished; this shortcut is not in the study.
4. **UA (upstream archival)** is independent of every stage. It was recorded on 2026-12-13 so S4 is not interrupted. Take it up
   between S4 review stops, or when you choose. Its archive must exist before S7 starts, because S7 uses it as its behavioural
   reference.

---

## 7. Stage details

Each stage lists tasks (in order), exit criteria, what to hand back, and the questions to ask you before continuing.

### A0. On-demand assets  (`crates/csrs-assets`, plus loader changes on a branch of your CSJS fork)

Design is in `docs/assets.md`. Summary: a content-addressed manifest (path, size, SHA-256) with `base`, `global` and per-map sets;
individual objects on R2 behind a custom domain; a TypeScript loader with an IndexedDB cache keyed by hash that implements the
existing `Module.onMapResources` hook.

**Tasks**
1. **A0.0 Timeout probe first (half a day).** In the existing client, hold the sign-on in a fake `onMapResources` for 30, 60 and 120 s
   while the connection stays up. Record whether the engine, the Cloudflare tunnel or the server's 60 s WebSocket idle timer drops it.
   This is the stage's riskiest assumption, so test it before building anything else. If it fails, the loader must prefetch by map name
   before connecting (already the mitigation in the design).
2. **A0.1 `scan`:** walk a game-data directory with the packer's filter rules (`scripts/prepare-assets.py`: directories
   `detail events gfx maps media models overviews resource sound sprites`, lowercase paths, same path validation as `assets.ts:41-44`);
   write `files` with size and SHA-256. Tests use a generated synthetic directory.
3. **A0.2 `deps <map>`:** promote `experiments/map-deps` into the crate (used WADs, sky, entity paths, `.res`, side files). Evaluate
   `goldsrc-rs` (MIT) for BSP/WAD parsing against the 29/29 and 113/113 texture results you already have.
4. **A0.3 `trace <map>`, `sets`, `plan-upload`:** wrap `trace-server.sh`; global = intersection of all traces; map set = deps ∪ (trace − global);
   `plan-upload` emits object keys `a/<sha256[0..2]>/<sha256>` and the gzip decision, with no network access.
5. **A0.4 Freeze manifest v1:** write a JSON schema and a round-trip test; version the format field.
6. **A0.5 Hosting.** *Changed by D8 (2026-12-07): local only.* `csrs-assets serve` serves the staged `a/` and `m/` tree on the local
   machine with the same headers, and logs the bytes it sends (the transfer measurement for the exit criteria). The R2 plan below
   (`docs/a0-hosting.md`, `scripts/a0-hosting.sh`) is parked, not deleted. *Original task:* **Hosting (your actions):** custom domain on the bucket, CORS rule, `Cache-Control: public, max-age=31536000, immutable` on
   content-addressed objects, upload with rclone from the plan. The agent writes the plan and the commands; you run them.
7. **A0.6 Loader (fork branch):** IndexedDB `csjs-assets` store, SHA-256 verification with `crypto.subtle`, `navigator.storage.persist()`,
   write into MEMFS `/rodir`, implement `onMapResources`, prefetch the server's map via an `info` query, LRU eviction that never evicts base/global.
   Update the test in `client/test/lifecycle.test.mjs` that currently asserts the hook is undefined.
8. **A0.7 Base set:** record the client-only files (menu, HUD, fonts, console) once from a scripted session (menu, join, HUD, scoreboard, buy menu),
   by wrapping `FS.open` and logging `ENOENT` under `/rodir`; add them to `base`.
9. **A0.8 Fallbacks:** server-named files missing from the manifest fall through to the engine's in-band `dlfile` (test it over WebSocket, untested today);
   client-only misses are recorded and reported for the next manifest build.

**Exit criteria (all measured, from `assets.md`)**
- First visit to `de_dust2` transfers about base + 47 MB + 43 MB (uncompressed) and the client joins and plays.
- Second visit transfers only the manifest.
- `changelevel cs_office` transfers only its delta (about 13 MB).
- A deliberately corrupted IndexedDB entry is detected by hash and refetched.
- A file deliberately removed from a map set is recovered by a fallback.

**Hand back:** transfer sizes for the three visits, the A0.0 timeout results, the base-set list (names and sizes only), `docs/a0-results.md`.

**Ask before continuing:** whether to keep the `.zip` path as a fallback in the loader, and whether `stored: gzip` is worth the complexity versus
relying on CDN compression.

---

### S0.5. Spy shim  *(proposal, optional, high leverage)*  (`crates/csrs-spy`)

One small tool that feeds S1, S2 and S4. A Rust cdylib that the engine loads instead of `cs_server.so`; it loads the real ReGameDLL,
forwards every call, and logs.

**Why.** The study's riskiest assumptions for three different stages are all questions about what ReGameDLL does on the wire and at the
function boundary: which of the 159 engine functions it uses in a round (S4), exactly what it sends in the eight HUD messages (S1), and
what pmove inputs and outputs look like (S2). One interceptor answers all three from a real round.

**Tasks**
1. Export the contract symbols, `dlopen` the real `cs_server.so` (i686), forward the tables.
2. Wrap all 159 `enginefuncs_t` entries with macro-generated trampolines that count calls per slot (the **function census**).
3. Record `pfnMessageBegin` / `Write*` / `MessageEnd` payloads by message name (golden user messages), for the eight slice messages first.
4. Record `PM_Move` inputs and outputs: raw bytes of `playermove_t` before and after, the `usercmd_t`, and the results of the trace callbacks
   (so S2 can replay them without an engine). This is the hardest part; if it is too costly, record only `usercmd_t` plus origin/velocity before and after, and
   build trace replay in S2.
5. Play one scripted session (join, walk, buy, shoot, finish a round) and save the logs under `private/`.

**Exit criteria**
- Census table: calls per `enginefuncs_t` slot over a full round, with the count of slots used at least once.
- Golden payloads for the eight slice messages, byte-listed in `docs/golden-messages.md` (field layout paraphrased, no copied text).
- At least 10,000 `PM_Move` records, or a note on why not.

**Ask before continuing:** whether the pmove record format should include trace results (bigger corpus, more work) or only inputs/outputs. **Answered 2026-12-07 (D12): include every world query; done as format v2.**

**Status (2026-12-07): complete.** Exit criteria met (`docs/s05-results.md`); D12 world queries recorded; D13 coverage sessions C1-C4
on four maps (`docs/movement-coverage.md`).

---

### S1. Thin A: a Rust game library, the client joins and walks  (`crates/csrs-abi`, `crates/csrs-game-thin`)

**Status: closed (2026-12-08, D18).** Measured in session 11 and accepted by you with the documented limits.
Results: `docs/s1-results.md`.
- The unmodified browser client joins `de_dust2` on the Rust library and plays: 300 s of scripted movement with 0
  prediction corrections and 0 teleports (18,043 frames). The ReGameDLL session with the same input also had 0 errors.
  This is **measured prediction consistency**. Nobody watched the headless runs, so the absence of visible rubber-banding
  is not visually confirmed.
- Golden messages: 6 of the 8 are byte-identical in every occurrence. `TeamInfo` and `ScoreInfo` differ in one context,
  the `MSG_ONE` at HUD initialisation: the Rust library sends `CT` / team 2 where ReGameDLL sends `UNASSIGNED` / team 0,
  because S1 has no team menu. The client copes without the game's delta encoders.
- `csrs-abi` carries 711 generated layout assertions.
- A map change in one process works, and its recordings replay exactly. The headless browser is killed for memory 12-30 s
  after any level change, with either library, so the second map was checked for about 10 s (accepted as a headless
  testing limit).
- Found by the comparison and fixed: the CS rules' movement cvars (`sv_accelerate 5`, `sv_stopspeed 75`, `sv_maxspeed 900`, ...).

**Builds on:** the stub in `experiments/rust-gamedll-stub` (already loads and creates entities) and `csrs-pmove` (S2).

**Scope (D17).** Join, spawn, walk, jump, duck and the basic HUD only. No weapons, economy, rounds or game rules. The
client's prediction-only paths, cumulative drift, native collision and the deferred math functions stay with their
later stages.

**Tasks**
1. **FFI layer (D1, decided 2026-12-08: own `csrs-abi`).** `#[repr(C)]` structs and function tables the slice needs, with compile-time
   `size_of`/`offset_of` assertions from `experiments/abi-layout` measurements. `csrs-pmove`'s `playermove_t` family moves into it, and
   `csrs-pmove` re-exports it. The S2 parity is re-checked after the move. All `unsafe` FFI work stays at the ABI boundary.
2. Fill all 50 `DLL_FUNCTIONS` slots (defaults first, real ones as needed) and export `Server_GetPhysicsInterface`; classname -> constructor
   map for the map's 101 entities; `KeyValue` marking `classname` handled.
3. Player lifecycle: `ClientConnect`, `ClientPutInServer`, spawn at an `info_player_*`, `ClientDisconnect`, `PlayerPreThink/PostThink`.
4. Register the eight slice user messages with payloads that match the golden messages from S0.5 (or from reading ReGameDLL, if S0.5 is skipped).
5. Networked state: `AddToFullPack`, `CreateBaseline`, `UpdateClientData`, `GetHullBounds`, `SetupVisibility`, and the game-DLL delta encoders via
   `RegisterEncoders` / `pfnDeltaAddEncoder`. Test first **without** the encoders to settle the open question "does the client cope?".
6. **pmove (amended by D17, 2026-12-08):** integrate `csrs-pmove` directly. The C++ stepping stone is no longer needed, because
   `csrs-pmove` exists and is bit-identical to the SSE2 reference (S2). The C reference stays available for **diagnostic comparisons
   only**: the same live scenario on the unmodified ReGameDLL, and pm-replay. *Original task:* compile cs16-client's `pm_shared.cpp`
   into the cdylib with the `cc` crate.
   - `GameInputs` must come from the server's real cvars and player state, not from defaults.
   - Unsupported settings (`mp_stamina_restore_rate > 0`, which needs `powf`) are rejected before gameplay, not by a panic in `PM_Move`.
   - The movement state (stuck table, hidden counters, texture table) lives as long as the process, as the C statics do. It must
     survive players joining and leaving, reconnects and map changes.
7. Use `cl_showerror 1` in the client as the rubber-banding readout, and record the prediction corrections it reports (count and size).
8. **Robustness at the C ABI (D17):** every `extern "C"` entry point is reviewed for panics and aborts: invalid edict indices,
   entity counts, null pointers, and state that comes from the network (client commands, user info, `usercmd_t`). None may unwind
   across the boundary. Out-of-range input is logged and refused instead.
9. **Comparison run (D17):** where practical, the same scripted live session runs on the unmodified ReGameDLL, and its prediction
   metrics are recorded next to the Rust library's.

**Exit criteria**
- With `-dll librust_game.so` in the unmodified engine image, the browser client joins `de_dust2`, spawns, walks, jumps and ducks.
- The HUD shows health; `status` lists the player.
- 5 minutes of walking with `cl_showerror 1` staying near zero. Record the prediction corrections (count, sizes) and any visible
  rubber-banding, and compare them with the ReGameDLL session where practical.
- The eight golden HUD messages (`docs/golden-messages.md`) are byte-identical to ReGameDLL's, apart from fields that depend on
  the session (for example entity indices); any difference is listed with its reason.
- Result recorded for "client copes without the game delta encoders: yes/no".
- S2's open criterion: the same walk shows no rubber-banding with `csrs-pmove` in the server.

**Ask before continuing:** whether to proceed to S2 or first extend S1 (weapons, a second player) to learn more about entity ownership.

---

### S2. Rust pmove with a parity harness  (`crates/csrs-pmove`)

**Status: closed (2026-12-08, D18).** Exit criteria 1 and 2 were met in session 10. Criterion 3, the live walk without
rubber-banding, was met in S1 (session 11) **as a measurement**: 0 prediction corrections in 300 s with `csrs-pmove` in
the server (`docs/s1-results.md`). It was not confirmed by eye.
Results: `docs/s2-results.md`.
- `crates/csrs-math` (D16) and `crates/csrs-pmove`, plus `crates/csrs-pmove-dll`, which puts the movement code behind the
  game-library ABI.
- **SSE2 reference:** 21,346 of 21,346 recorded calls bit-identical, natively (i686) and in wasm32.
- **x87 recordings:** only the 6 known path divergences. The per-call reports are identical files for the Rust and the
  SSE2 C library.
- **Paths no recording reaches:** checked against the C by reading.
- **Routine tests:** `scripts/test-pmove.sh` (x86_64, i686, wasm32). Parity run: `scripts/s2-parity.sh`.
- **Task 5:** the canonical variant is the reference server's ReGameDLL as compiled. Applied, **for your confirmation**.
- **FMA:** no compiler flags needed.

Earlier (session 9): the primary strict reference is C1-C4 recorded with the SSE2 library **and** the SSE2 engine
(`e2e/s05/out/sse2full-cov-*`, D15), replayed bit for bit by the SSE2 library. Task 2 is answered by measurement
(`docs/math-functions.md`):
- movement calls one transcendental function, `sincosf`;
- glibc 2.36's equals Arm optimized-routines' on all 2^32 inputs, and so does a Rust port of it;
- the browser client's movement code computes exactly what the SSE2 server computes, natively and in wasm. The only
  exception is the 0.5% of calls where musl's `sinf`/`cosf` differ from glibc's by 1 ULP: numeric only, never a different
  path (`experiments/client-parity/`).
- The shared `csrs-math` crate with Arm's `sinf`/`cosf`/`sincosf`: approved (D16) and built.

D14 answers task 1:
- **Numerical baseline.** `csrs-pmove` uses IEEE semantics and is tested bit for bit against the **SSE2 reference build**.
- **Diagnostic comparisons.** Results are also compared against the x87 original and, later, the wasm client.
- **References.** `refs/README.md`.
- **Measurements.** `docs/float-determinism.md`.
- **Harness.** The harness of task 3 exists for the C library (`scripts/pm-replay.sh`). It uses the recorded world answers in
  place of a compiled `pm_shared.cpp`.

**Tasks**
1. **First, check how the oracle's floats behave [proposal].** The browser client runs as wasm, where every `f32` operation is strict IEEE
   binary32. The i386 server build may use x87 intermediates unless it is built with SSE flags. Read the Dockerfile and build flags of both,
   and decide which one pmove must match. Rust `f32` is strict IEEE, so matching the *client* is the natural fit **[inferred]**; this also
   explains part of today's server/client differences.
2. **Trigonometry [proposal, inferred]:** C `sin`/`cos` results can differ between libc implementations. Emscripten uses a musl-derived libm;
   the Rust `libm` crate is a musl port. Test whether `libm` reproduces the client's `AngleVectors` results bit for bit before relying on `std`'s `f32::sin`.
3. Build the harness first: feed recorded `usercmd_t` sequences through C `pm_shared.cpp` (via `cc`) and through the Rust function, with identical
   trace results, and diff `origin`, `velocity`, `flags`, `onground` every frame. Mismatch report names the first differing frame and field.
4. Port in slices, each kept green: friction/accelerate/clip-velocity, ground detection, stairs, ducking, jumping, water, ladders, noclip.
   Study `numas13/xash3d-sdk` `engine/player-move/lib.rs` (63 KB, Half-Life, LGPL-3.0) as design reference. Do not copy it; if you
   derive from it, record that in NOTICE.
5. Decide which pmove variant to match when ReGameDLL's `REGAMEDLL_*` blocks (32 of them, some gated on `m_MovementVersion`) and the client's
   6 blocks disagree. Record the decision.

**Exit criteria**
- 10,000+ recorded `usercmd_t` sequences produce **bit-identical** results in C and Rust every frame. "C" means the SSE2 reference
  and its recordings (D14). Against the x87 recordings, only the known divergences listed in `docs/pmove-format.md` may differ.
- Swapped into the S1 library, the same 5-minute walk shows no rubber-banding.

**Ask before continuing:** which pmove variant to treat as canonical; whether FMA contraction needed any compiler flags.

---

### S3. Protocol crates checked against real traffic  (`csrs-capture`, `csrs-bitio/-lzss/-netchan/-delta/-msg/-signon`)

**Status: closed 2026-12-11 (D20), merged into `main` (fast-forward); worked 2026-12-08 to 2026-12-10 on
`stage/s3` (D18).** Results are in `docs/s3-results.md`; the accepted limitations are in its "Closure (D20)". Done:
- task 1 (capture proxy);
- task 2 (`csrs-bitio`, `csrs-lzss`);
- task 3 (`csrs-netchan` with the cookie, D19). Every netchan packet of `cap2` and `cap1` parses and is
  accepted, and all 15 LZSS buffers recompress byte for byte;
- task 4 (`csrs-delta`), 2026-12-09:
  - `delta.lst` read at run time;
  - 15,244 random cases match the engine's own C (an SSE2 build of the unmodified `net_encode.c`) exactly;
  - every delta-encoded payload in the walked messages of `cap2` and `cap1` re-encodes bit for bit: tables,
    movevars, baselines, about 98,000 usercmds, about 12,700 clientdata messages and packet-entities frames;
  - quirks and possible defects are classified in `docs/s3-results.md`;
- task 5 (`csrs-msg`), 2026-12-09:
  - every `svc_*` and `clc_*` message and registered user messages, read in order with their context, which
    replaces task 4's searches;
  - every message of `cap2` and `cap1` in both directions reads to the end and re-encodes bit for bit
    (42,941 server and 17,365 client commands, corrected in task 6);
  - the unmatched spy commands come from the server's recursive halving of long commands, all but 17 (one
    backup command and 16 that differ only in `lightlevel`);
- task 6 (`csrs-signon`), 2026-12-10:
  - the sign-on from `getchallenge` to `begin` as typed client and server state machines, with the map CRC from
    `experiments/bsp-map-crc`, independent of transport and engine;
  - every sign-on step of `cap2` (3 sign-ons, including the level change and a kick) and `cap1` (2) is the
    predicted one: cookie negotiation, bandwidth test, resource exchange, map CRC;
- task 7 (fuzzing and the closing replay), 2026-12-10:
  - 9 `cargo-fuzz` targets in `fuzz/`, on a pinned nightly used only for fuzzing; synthetic seeds; stateful
    sign-on and the combined receive path included;
  - 5 defects found in our code, all fixed with regression tests. Two of the fixes are deliberate safety
    deviations from the engine, which itself has two possible defects, found by reading its source only;
  - final pass: every target 600 s clean, 31.5 million executions;
  - `scripts/s3-replay.sh`: every verifier on `cap2` and `cap1` and the delta oracle pass. **All five exit
    criteria are met** (`docs/s3-results.md`, task 7). The `svc_packetentities` criterion is **partially verified**:
    the codec equals the engine's C on random cases and every captured frame round-trips, but the engine's C
    decoder was not run on the captured frames (accepted, D20);
- the first complete reference capture, `cap2`. The earlier `cap1` was cut short by a VM restart, caused by host
  commit exhaustion, not by the server (`docs/headless-browser-memory.md`, session 13).

Cookie: the capture shows the unmodified client negotiating `NET_EXT_NETCHAN_COOKIE`. **Decided (D19):** implement
it, supporting connections with and without it. GoldSrc protocol 48 stays out of scope.

**Scope (D18).** S3 is about the protocol, not game rules: S1 is **not** extended with weapons or rules. The traffic that
the protocol crates must parse comes from the **original ReGameDLL server** (the unmodified `csjs-public-server` image).
Two browser clients exercise what produces protocol variety: sign-on, team and class menus, buying, every weapon class
fired, damage and kills, round end and restart, chat, a map change. These sessions are the oracle. The rules stay:
- oracle first: the reference captures and their decodes come before any Rust decoder is trusted;
- byte-for-byte comparisons: every message re-encodes to the captured bytes;
- tests use synthetic fixtures only, generated in the test;
- captures stay in `private/`, never committed.

Because of the headless browser memory problem (`docs/headless-browser-memory.md`), captures are short, scripted
sessions (a few minutes each) with a per-browser memory cap and a host-memory watchdog, not one long session.
On WSL the watchdog must watch the Windows host's free commit, not only the VM's `MemAvailable` (session 13).

**Tasks**
1. **Capture proxy first:** a Rust WebSocket proxy between the browser and the native server that logs each binary frame with direction and
   timestamp. Captures go to `private/`; they may contain file-transfer bytes, so they are never committed.
2. `csrs-bitio` (bit reader/writer), then `csrs-lzss`. Check the `lzss` crate against the engine's format (4096 window, lookahead shift 4,
   `"LZSS"` header, `common.c:182-`) before deciding to write ~200 lines yourself.
3. `csrs-netchan`: sequence/ack bits, reliable flag and fragments, 2 streams, qport, optional cookie (`NET_EXT_NETCHAN_COOKIE`), out-of-band
   `-1` packets. Decide: implement the cookie or decline it in `connect`.
4. `csrs-delta`: parse `delta.lst` (from the game folder at runtime, never committed) and encode/decode `entity_state_t`, `clientdata_t`,
   `weapon_data_t`, `usercmd_t`, `event_t`, `movevars_t`.
5. `csrs-msg`: `svc_*` 0-59 and `clc_*` 0-10 parsing; user messages by registered name.
6. `csrs-signon`: the `getchallenge` to `begin` sequence as a state machine, with the map CRC from `experiments/bsp-map-crc`.
7. Fuzz each decoder with `cargo-fuzz`. Replay test: captured session in, parsed messages out, re-encode, compare bytes.

**Exit criteria**
- 100 % of packets of a captured multi-minute session parse in both directions.
- Re-encoding every parsed message reproduces the captured bytes.
- LZSS round-trips every captured fragment.
- Every `svc_packetentities` decodes to the same entity states as a reference decode.
- Fuzzers run 10 minutes per target with no panic.

**Ask before continuing:** the cookie decision; whether GoldSrc protocol 48 is out of scope for good.

---

### S4. A Rust engine that hosts the unmodified ReGameDLL  (`csrs-bsp`, `csrs-world`, `csrs-engine`, `csrs-gamedll`)

**Status: in progress on `stage/s4` (started 2026-12-11, D20).** Results go to `docs/s4-results.md`. Done: task 1
(provenance) and task 2, the oracles: 2a (inventory of the recorded SSE2 world queries), 2b (engine-call log, format
`docs/calllog-format.md`, `de_dust2` and `as_oilrig`), 2c (random queries through the SSE2 engine, four maps), 2d
(BSP facts checked against the call log, the S3 captures and the engine's map CRC); task 3 (`csrs-text`, `csrs-bsp`,
0 differences against the engine's brush-model dump); task 4 (`csrs-world`, studio hitboxes included: 483,034 movement
and game-library queries on five maps, 0 differences, none deferred; the area-link and bone oracles added; the game's
bones through a trait; accepted). Task 5a, the design: `docs/game-interface.md` with a spike
(`experiments/game-interface-spike`), accepted with decisions G1-G8. Task 5b, the first native slice (`csrs-game`,
`csrs-engine`, `csrs-pmove-world`, `csrs-game-synth`), accepted. Task 5c, the engine core, in committed parts
(`docs/s4-results.md`, 5c-1 to 5c-6): PVS/PAS against the engine (0 differences, five maps); the C timestep and frame
order with injectable time; client commands (22,044 of 22,044 commands of two real sessions reproduced); the random
draws investigated; a datagram `Transport` with connection slots on the S3 crates; every remaining move type; and a
chained movement replay that never restores recorded state (21,337 of 21,337 exact); then (5c-8 to 5c-14) the
sign-on payload (0 differences in the engine's part against two C captures), per-client snapshots with acknowledged
history, the native WebSocket host (`csrs-ws`, `csrs-host`) and the headless client (`csrs-probe`). **The unmodified
browser client joins the synthetic Rust game, gets continuous snapshots and walks, with no C code on the server.** **Note on the plan's wording above:** the scheduler is not a fixed-timestep loop; the C dedicated server
runs variable frames of at least 1/(`sys_ticrate`+1) s, and the port keeps that (5c-2).

Largest unknown is how much of the engine ReGameDLL really needs. The S0.5 census answers that **before** you start:
75 of the 159 engine functions were called in a session of three rounds (`docs/s05-results.md`).

**Rules for S4 (D20, 2026-12-11).**
- **References.** The unmodified browser client and the original ReGameDLL (the server image's `cs_server.so`) stay the
  compatibility references. The **SSE2 engine** (`refs/README.md`) is the strict numerical reference for collision; the
  x87 engine is used for diagnosis only.
- **Oracle first**, above all for BSP parsing, collision and engine callbacks: the reference recordings come before the
  Rust code they judge (task 2).
- **Reuse S3.** Networking goes through `csrs-netchan`, `csrs-msg`, `csrs-signon`, `csrs-delta`, `csrs-lzss` and
  `csrs-bitio`; nothing is duplicated. Gaps found there are fixed there, with tests.
- **Small, separately testable crates**, each with its own oracle check, before anything is assembled.
- **Two kinds of state, kept apart.** The authoritative game state is full precision: the edicts as the game library
  writes them (`entvars_t`, f32) and the engine's own state. The network state is what each client was sent:
  `entity_state_t` frames from `AddToFullPack`, quantized only by `csrs-delta` when encoded, kept per client for
  delta reference. Nothing decoded or quantized is ever written back into the authoritative state.
- **FFI isolated.** Only `csrs-gamedll` (and the layout definitions in `csrs-abi`) may contain `unsafe`; every other S4
  crate has `#![forbid(unsafe_code)]`.
- **Census order.** Engine functions are implemented in the order of the observed ReGameDLL census, the ones a milestone
  needs first; the rest are stubs that log and fail loudly.
- **No S5 work.** No game rules in Rust. The game library stays the unmodified ReGameDLL throughout.

**Crates [proposal, D20].**

| Crate | Job | `unsafe` | Depends on |
|---|---|---|---|
| `csrs-text` *(D21)* | The engine's text routines: the `COM_ParseFile` tokenizer with its flags, `Q_atof`, `Q_atoi`, `Q_atov`. One copy, shared by `csrs-signon` (console commands) and `csrs-bsp` (the entity lump) | forbidden | nothing |
| `csrs-bsp` | BSP v30 bytes to typed server data, as the engine derives it at load time: planes, nodes, clipnodes and the four hulls per submodel, leafs, submodels, surfaces with their face bevels (for `TraceTexture`), texture names, vis bytes, entity text. No I/O, no lighting or pixels. The map CRC stays in `csrs-signon` | forbidden | `csrs-text` |
| `csrs-world` | Hull traces, point contents, hull 0 from the nodes, box hulls, the area tree and entity links, `SV_Move`-style traces against world and entities, studio hitboxes, PVS/PAS. Reads entity fields through its `Entities` view at query time (task 5b), never a copy | forbidden | `csrs-bsp`, `csrs-math`, `csrs-text` |
| `csrs-pmove-world` *(5b, G5)* | The native `csrs_pmove::World` backend over `csrs_world::PmWorld`, and `PlayerMover` (the `playermove_t` state in and out, `SV_SetupPMove`/`SV_FinishPMove` fields). Its own crate so that `csrs-engine` never depends on `csrs-abi` (D21). Pointer fields carry integer tokens, never dereferenced | forbidden | `csrs-pmove` (and through it `csrs-abi`), `csrs-world`, `csrs-game` |
| `csrs-game` *(D21)* | The **native game interface**: Rust traits for the calls each way (engine to game, game to engine), stable entity handles (index and serial), typed entity state and typed values instead of `string_t` and raw pointers, the `EntityStore`/`Record` traits and the native record, the Xash3D random generator. Grown from the census and the call log, one measured need at a time | forbidden | `csrs-world`, `csrs-math` (G6) |
| `csrs-game-synth` *(D21)* | A small synthetic Rust game, used only to validate `csrs-game` before it grows: a player that spawns and walks with `csrs-pmove`, doors, a trigger, tossed crates, a missile, removals and notifications, a precache list | forbidden | `csrs-game`, `csrs-math`, `csrs-pmove`, `csrs-pmove-world` (tests: `csrs-engine`) |
| `csrs-engine` | The `Server` struct (no globals): edict store, string pool, precache, cvars, commands, entity physics, the fixed-timestep scheduler, the `Transport` trait and its backends, client slots on the S3 crates. It sees games **only through `csrs-game`**. Never depends on `csrs-abi` (D21); movement reaches it through the game's `player_move` event | forbidden | `csrs-world`, `csrs-game`, `csrs-bsp`, `csrs-text` (5b); S3 crates (5c) |
| `csrs-gamedll` | The **compatibility adapter** (D21): loads the unmodified i386 `cs_server.so` with `libloading`, fills the 159/50/5 tables and `playermove_t` callbacks through `csrs-abi`, keeps edict memory in the C layout, and implements `csrs-game`'s traits over the C ABI, so the engine never sees a C pointer | **only here** | `csrs-abi`, `csrs-game` |

**Tasks (in order; refined 2026-12-11, D20)**
1. **Licensing and provenance.** S4 hosts ReGameDLL as an unmodified local binary: it is not ported and not distributed,
   so the ReGameDLL `git blame` stays with S5 (done for the movement code, `licensing.md` section 4). What S4 needs is
   the provenance of the **Xash3D engine files whose behaviour it reproduces** (licence headers, Quake ancestry, other
   copyright holders), recorded in `licensing.md` section 5, with NOTICE updated if needed.
2. **Oracles first.**
   - a. *Collision, offline:* inventory the world queries already recorded by the SSE2 engine (`sse2full-cov-*`): counts
     per callback and hull, entities involved, what is missing.
   - b. *Engine-call log:* extend `csrs-spy` from counting to logging the arguments and results of ReGameDLL's engine
     calls (traces, point contents, PVS, models, precache, entity creation, strings, cvars), plus the order in which the
     engine calls `DLL_FUNCTIONS` within a frame. Versioned format, documented. Recorded on the **SSE2 engine with the
     original ReGameDLL**, in short scripted sessions.
   - c. *Random queries:* a driver inside the SSE2 engine (extending `ffi_reask`) that asks generated `pfnTraceLine`,
     `pfnTraceHull`, `pfnPointContents` and `PM_PlayerTrace` queries for every hull on `de_dust2` and records the
     answers, as S3's delta oracle did with random cases.
   - d. *BSP facts:* what the engine derives from the map, seen from outside: the map CRC (`experiments/bsp-map-crc`),
     the entity key/values in the order ReGameDLL receives them (call log), model indices and submodel bounds (the
     precache lists in the S3 captures), hull sizes.
3. **`csrs-bsp`** (refined 2026-12-11, D21), oracle first:
   - a. *Oracle:* the in-memory layout of the engine's brush models measured from the engine's own headers and build
     flags (`experiments/model-layout`); a spy mode (`BSPDUMP=1`) that writes every brush model the SSE2 engine loaded,
     reached through the engine's physics interface (`pfnGetModel`), with pointers turned into indices; recorded on
     `de_dust2`, `de_nuke`, `as_oilrig`, `de_aztec`.
   - b. *`csrs-text`:* the engine's tokenizer and number parsers, moved out of `csrs-signon` and shared.
   - c. *`csrs-bsp`:* the lump reader with the engine's acceptance rules (bounds-checked where the engine is not), and
     the load-time derivation (`mod_bmodel.c`): plane sign bits, submodel bounds and origins, hull 0 from the nodes,
     the hulls 1-3 per submodel from the game's hull sizes, node and leaf links, surface flags and face bevels.
     Synthetic BSPs in the unit tests.
   - d. *Strict parity:* every derived field equal, bit for bit, to the dump on the four maps; the 2d facts reproduced
     with `csrs-bsp`; every map in the game data read without a panic; a fuzz target; `goldsrc-rs` cross-checked on the
     raw lumps; a `wasm32-unknown-unknown` build check.
4. **`csrs-world`.** Plain traces first, bit for bit against the SSE2 engine: every recorded query in `sse2full-cov-*` and
   every random query from 2c. Then entities (box hulls, brush entities, the area tree). Studio hitbox traces (through
   ReGameDLL's `Server_GetBlendingInterface`, `dlls/animation.cpp:527`) come last, as a separate step.
5. **Native game interface, then `csrs-engine` core** (D21).
   - a. *Design from measurement:* `docs/game-interface.md` derives the first `csrs-game` traits from the census and the
     call log: the calls M1 and M2 need, their argument and result types, entity handles, and who owns entity state. The
     central question is settled there with a spike, not assumed: ReGameDLL writes its entity fields straight into C
     memory, while a native game should hold typed Rust state.
   - b. *Synthetic game:* `csrs-game-synth` runs through the interface on the engine core, natively, and builds for
     `wasm32-unknown-unknown`. The interface grows only when a measured need appears.
   - c. *Engine core:* `Server` with the edict store, strings, precache, cvars and commands; the scheduler
   `tick(now, inbox)` with an accumulator, tick rate 100 (`sys_ticrate`) unless measurement says otherwise, simulation
   time = tick count x interval, the wall clock only for scheduling [verified design, `legacy-to-modern.md` rows 5 and
   12]; `Transport` (`recv`, `send`) with an in-memory backend for tests and WebSocket (keep `/ws`, binary frames,
   `/healthz`, the 60 s idle rule), UDP optional; client slots built on the S3 crates; entity physics for the move
   types CS uses without rules work (`TOSS`/`BOUNCE` for dropped weapons and grenades, `PUSH`, `FOLLOW`, `NOCLIP`),
   checked against the call log.
6. **`csrs-gamedll`, the compatibility adapter.** Host the C-ABI game library (32-bit build) and implement
   `enginefuncs_t` in census order on top of `csrs-game`; the 84 unused slots are logging stubs that fail loudly. Coverage
   reported as "N of 159 implemented".
   - **6b-R, architectural and memory-safety remediation** *(added 2026-12-13, D26; required before 6c)*. The
     independent review of 6b (`docs/s4-task6b-independent-review.md`, committed unchanged) is accepted: approve with
     required corrections. Before 6c starts:
     - **C1:** memory a real library has seen has process lifetime, and a real library is hosted once per process. That
       retention must not grow across map transitions: the arena and edict block are reused, not reallocated, from map
       to map.
     - **C2:** no `&mut` record overlaps the words `Region` reads through the raw base.
     - **C3:** one hosting per process across all threads.
     - **H1:** the public safe API cannot break the crate's internal `unsafe` contracts.
     - **H2:** the engine context is lent down and reborrowed through nested callback stacks. The design and safety
       invariants are written first (`docs/game-interface.md`), and the legacy callback machinery stays outside the
       permanent native interface. Nested-callback soundness is shown under both Stacked Borrows and Tree Borrows.
     - **H3:** the string arena grows (D24).
     Also in 6b-R:
     - The review's probes P1-P6 become permanent regression tests.
     - Unsupported slots stop the server (M1), and panics are contained safely (M2), before any real-client
       gameplay test.
     - M3 compares the extra entity state, arguments and results the reference recordings already hold.
     - M5 runs the same synthetic engine scenario on `NativeStore` and `CEdictStore`.
     - M6 and M7 are corrected together with D24 and H2.
     - i686 Miri and Valgrind run in disposable, version-pinned containers. Valgrind runs against the real ReGameDLL
       integration and separates upstream defects from adapter defects.
     - The other medium findings are resolved in 6b-R or 6c. Low findings are fixed whenever their code is touched.
     - The confirmed explanations of the `ResetGlobalState` and `ForceCam` differences are kept (review 8.1, 8.2).
     - The browser integration test is rerun once WSL has enough memory.
     - Safety requirements are not weakened, Miri failures are not suppressed, and reference behaviour is not changed
       to make a comparison pass.
     - x86-64, i686 and wasm regression coverage stays.

     *Exit:* a finding-by-finding remediation matrix (finding, change, regression test, verification, remaining limit,
     commit) that separates confirmed remediation from unverified assumptions, in `docs/s4-results.md` 6b-R. Then
     stop at the 6b-R review checkpoint. **6c does not start without approval.**

     *Status 2026-12-13: implemented and at the review checkpoint* (`docs/s4-results.md` 6b-R). C1, C2, C3, H1, H2, H3
     and M1-M7 confirmed by tests and runs. Partly met: D24's two-map acceptance (`de_dust2` three times in one hosting
     under both fills; a distinct second map needs four engine slots, carried to 6c). Not run: the browser join (host
     memory).

     *Accepted 2026-12-13 (D27)*, integrated into `stage/s4` by fast-forward (`4be0b05`). The browser join was rerun
     afterwards with the 8,000 MB guard unchanged and passed (`docs/s4-results.md` 6c-0).
   - **6c, M2 and snapshots against the reference** *(approved 2026-12-13, D27)*. As planned in
     `docs/game-interface.md` (the 6c checkpoint), plus the acceptance criteria D27 carries forward:
     - `TraceLine`, `ModelFrames`, `FindEntityByString` and `GetModelPtr` implemented and tested against the reference;
     - level changes between **distinct** maps, including back to a map loaded before (loading the same map again does
       not count), compared with a recording of the C engine's own level change;
     - the 66 (function, key) pairs of reference state that M1 does not compare yet: compared, or excluded with a
       written reason;
     - process-lifetime retention shown to stay bounded over repeated map changes and longer play;
     - the 6b-R FFI invariants and every review regression test kept; Miri on x86-64 and i686 under Stacked and
       Tree Borrows; Valgrind against the real ReGameDLL;
     - the browser join rerun when the Windows host has the commit to spare; progress toward PT.
     The temporary legacy adapter stays separate from the permanent native engine, and memory-safety requirements
     are not weakened to reach behavioural parity. Ends with a commit (not pushed) and a stop at the 6c review
     checkpoint.
7. **Milestones against the unmodified client**, each a measured check:
   - **M0-native (reached 2026-12-12, task 5c, accepted):** the unmodified browser client joins a server that is
     entirely Rust (engine core, network stack, WebSocket host and the synthetic native game), receives continuous
     snapshots and walks. No C code on the server side. Kept as a regression test from here on: `e2e/s4/browser.sh`,
     the probe tests and `dust2_walk` (`docs/s4-results.md` 5c-8 to 5c-14);
   - M1: the map loads, `GameInit` and `ServerActivate` run, and the entity spawns match the call log;
   - M2: one browser signs on (map CRC accepted), spawns and walks; the Rust server's traffic, recorded with
     `csrs-capture`, passes the S3 verifiers. *Provisionally accepted 2026-12-13 (D28). Browser integration passed
     the same day (run `s6c-lib-browser2`, `docs/s4-results.md` 6c-15), and every re-encode discrepancy was
     investigated, all explained but one spawn command in two sessions (6c-16). Found then: the server stops when a round ends (`pfnPlaybackEvent` is not
     implemented). Marking M2 complete is the owner's call;* **Complete at `5a50f66` (D30), integrated into `stage/s4` by fast-forward.**
   - M3: two browsers buy, shoot, damage and kill each other, and the round ends; *Met 2026-12-13 on branch
     `s4/task-6d` (runs `s6d-duel-browser1` and `s6d-duel-browser3`: ten kills, ten round ends, verifiers clean;
     `docs/s4-results.md` 6d-7), with combat against C over the network (6d-5) and weapon prediction's input against C
     (6d-8). The duels are arranged by the server (`csrs-server --duel`: placement and view only), because headless
     browsers cannot aim. Marking M3 complete is the owner's call;* *First manual playtest (owner, 2026-12-13): the
     server stopped at `pfnClientCommand` (a buy menu left open, then leaving the buy zone); implemented as C, with a
     regression test, and `pfnPointContents` found missing and implemented by new bomb and grenade coverage
     (`docs/s4-results.md` 6d-13 to 6d-16). M3 stays at its review checkpoint until the owner's initial manual
     playtesting is done.* *Second manual playtest (owner, 2026-12-13): the server stopped at `pfnTraceHull` (a knife
     swing into the air), implemented with `tests/melee.rs`; the buy-menu art and menu sounds were missing from the
     staged download sets, now listed from the client's source (`crates/csrs-assets/rules/client-base.txt`);
     diagnostics kept per run (6d-21 to 6d-26).* **Complete at `8e498f8` (D31)** after the third manual playtest (over 20 minutes, five round transitions, grenades, the bomb's explosion, positional audio), integrated into `stage/s4` by fast-forward; the remaining S4 work continues on `s4/task-6e` (`docs/s4-results.md` 6e). **Outstanding S4 requirements (owner, 2026-12-13; updated by D31):** hostage animation support
     (`Mod_LoadCacheFile` for `hostage.mdl`'s sequence groups, which fail stop today; 6d-2) with hostage maps (their voice
     lengths, `pfnGetApproxWavePlayLen`, 6d-16); the pistol-pose headshot discrepancy (a head aim at a pistol-pose
     player took the chest; explanation inferred, 6d-6) (*6e-7: mapped in process by facing, both poses; the miss is the
     aim point's; 6e-10: against C the differences follow the victim's gait state after a respawn, timing-sensitive
     on both engines, trigger open; no hitbox difference found*); and coverage of the gameplay paths not yet verified
     (grenades and the bomb now covered in process, 6d-16; the knife and crates, 6d-22; still open: hostages (*done
     2026-12-15, 6e-6: the game's file system, `TraceMonsterHull`, a rescue and a kill in process, cs_office against C
     over the network; `hostage.mdl`'s external sequence groups not reached by classic hostages*), map
     changes (`pfnChangeLevel`, `pfnIsMapValid`, `pfnCvar_DirectSet` for `mp_timelimit`; *done 2026-12-15, 6e-5: in
     process with two clients and over the network against C*), bots (*6e-6: ReGameDLL's need `bot_enable`, a console command, a profile
     and navigation files the data lacks; slots 103/104 left fail-stop, written up*), the remaining
     unimplemented slots, listed by what reaches them in 6d-23 (*6e-6: the map-entity slots are reachable on no
     stock map*)), and the R2 copy of the staged manifest (6d-24; *done 2026-12-14, 6e-2*); *added by D31:* the radio voices cut short in the third playtest, nonblocking for M3 (6e-3: the server's radio traffic is C's, and the cause found is 36 radio files missing from the delivered sets, fixed locally; the cut itself not reproduced), and defusing with and without a kit and the crates' restoration, untested by hand (*defusing with and without a kit
     now covered in process, 6e-4*);
   - M4: 10 minutes with no prediction errors (`cl_showerror 1`). *(Met 2026-12-15, 6e-11: 12 min 22 s headless,
     the controls detected, no other correction.)*
8. Coverage table, results doc, closing replay. *(Coverage table: `docs/s4-coverage.md`, generated, 6e-8. Results:
   `docs/s4-results.md`. Closing replay: `scripts/s4-replay.sh`, all steps passed, 6e-12.)*
9. *(Added by D32, 2026-12-15.)* **ReGameDLL bot compatibility** (`docs/zbot-audit.md` section 9). `BUILD_BOTS=OFF`
   turns off YaPB only. The reference `cs_server.so` contains zBot, and bots are allowed once a `game_init.cfg` sets
   `bot_enable 1` (`configs/zbot/`, checked on the reference). Steps:
   - Data: your decision on the source of the Condition Zero files (audit section 7). Then the private intake against
     the pins (`refs/upstream/`), and navigation meshes generated on the C reference and pinned.
   - The C reference's call log with bots.
   - The engine: `game_init.cfg` run at the game's `exec`; slots 103 `CreateFakeClient`, 104 `RunPlayerMove` (nested in
     `StartFrame`) and 146 `GetFileSize`.
   - Tests: bots in process, world queries and random draws bit for bit against C, and the improved hostages on
     `cs_office` (`configs/hostage-ai/`).
   - A browser session with bots and their chatter, through a local profile manifest (audit section 8.3). Nothing goes
     to R2 before your review.
   - *Done when:* no fail-stop on the bot paths, the call log's shape is C's, and a manual session with bots passes the
     PT phase 2 report. It does not change S4's other exit criteria.
   - *Status (D33, 2026-12-15): implemented, at its review checkpoint* (`docs/s4-results.md` 9; the exit report
     `docs/s4-exit-report.md`). Condition Zero is not installed, so the pinned archives supply the files (all 610 match
     the pins). The meshes were generated on the reference and pinned. Four C sessions (zBot on `de_dust2` for 30 s and
     120 s, the improved hostages alone, bots with improved hostages on `cs_office`) match the Rust-hosted game call for
     call, with every fact equal. Optional delivery uses a local profile manifest. Nothing goes to R2. Headless players
     against bots over the network replay with 0 differing steps. Open: the browser session with bots, which the host
     memory guard refused three times, and the owner's manual session with bots (the PT phase 2 report).

**Exit criteria**
- The Rust engine (32-bit build) loads the unmodified `cs_server.so`; map CRC accepted by the client.
- Two browser clients over WebSocket buy, shoot each other and finish a round.
- No prediction errors in 10 minutes (`cl_showerror 1`).
- Coverage table of the 159 engine functions: implemented, stubbed, never called.
- *Added by D20:* `csrs-world` answers every recorded SSE2 world query and every random query bit for bit; `unsafe`
  appears only in `csrs-gamedll` and `csrs-abi`.
- *Added by D21:* `csrs-engine` depends on `csrs-game` and not on `csrs-abi`; the C ABI is reached only through
  `csrs-gamedll`. `csrs-game-synth` runs through the native interface and builds for `wasm32-unknown-unknown`.

**Riskiest assumptions [inferred], each with its early test**
- ReGameDLL uses only the tables and the shared structs, never engine-private memory. Test: the call log (2b) and M1.
  Known edge: `pfnGetModelPtr` returns the engine's loaded studio data (`sv_game.c:3429`, `mod_studio.c:239-243`), which
  ReGameDLL reads directly, so the Rust engine must hold studio models in the layout Xash3D leaves them in.
- Rust traces can match the SSE2 engine to the last bit, as `csrs-pmove` matched the SSE2 ReGameDLL in S2. Test: 4
  against 2a and 2c.
- The edict and string memory model (`string_t` offsets from `pStringBase`, private data allocated by the engine)
  works from Rust in an i686 process. Test: M1.
- *(D21)* One native interface can serve both a C game that writes entity fields into C memory and a native game with
  typed Rust state, without copying every entity every frame. Test: the 5a spike, with `csrs-game-synth` and a
  prototype of the adapter.

**Decided (D21, 2026-12-11):** a native Rust game interface is developed during S4, and the C ABI host stays as an
isolated compatibility adapter for ReGameDLL (section 12). This is stage C of `docs/legacy-to-modern.md`, started early.

---

### S4-R. Remediation of the S4 completion review  *(added 2026-12-16, D35; required before S5)*

Source: `docs/s4-independent-completion-review.md` (reviewed commit `bf56316`), section 13. Branch `s4/r`, from
`s4/task-6e`. The remediation matrix, with each finding's implementation, regression tests and evidence, is
`docs/s4r-remediation.md`. The acceptance criteria below are the review's, adopted as requirements. Any proposed
departure from them is reported to the owner **before** it is implemented.

**Required corrections**

| # | Correction | Accepted when (the review's criteria) |
|---|---|---|
| R1 | Client-triggered hang (H1) and panic (H2) | Two tests fail on `bf56316` and pass after: (a) 64 clients with the same name containing `..` join, each ends with a distinct, valid name, each frame under 10 ms; (b) a consistency answer for the previous map drops or re-asks that client and the server continues |
| R2 | Slots 35 `TraceModel` and 105 `NumberOfEntities` (H4) | Values equal to C's for both, in a recorded C session. The two probe maps run 60 s without an abort. One unmodified community map using each entity plays a round |
| R3 | The lag-compensation rewind (H3) | With a target running at 250 units/s: at 0 and at 100 ms added latency, the hit, hitgroup and damage of every shot (at least 50 per case) equal C's. With `sv_unlag 0` also equal. Rewound players are restored exactly after each command. The "would rewind" message is gone |
| R4 | The call-log comparison (H5) | Compared keys are defined per function. Any fact not compared is in the justified list, or the test fails. "Not recorded by us" is 0. One injected-fault test per compared key type. All C sessions pass again |
| R5 | The real usercmd buffer zeroed (M1) | The Miri probe reads all bytes of the buffer passed to `CmdStart` without an error, on both architectures |
| R6 | Navigation-mesh pins enforced (M2) | A `.nav` with one changed byte is refused before the library sees it, with a clear message. The pinned ones load. The override needs an explicit flag. The hash covers the exact bytes the legacy library is given; there is no silent fallback to an unverified file |
| R7 | Deterministic `atan2f` in `csrs-math` (M4) | Equal to i686 glibc on at least 10 million inputs plus edge cases, on i686, x86-64 and wasm32. A rotating entity is in the three-target check |
| R8 | The respawn/head-aim difference (M3), time-bounded | The steps of review 9.3 are run. Either the cause is fixed and C and Rust agree in 4 of 4 runs, or the first differing value and its source are written down and the owner accepts it |
| R9 | S5 architecture and native bot interface (H6, M5) | The grenade spike of review 10.3 is run and recorded. S5 below has the decision and sub-milestones. The bot-command contract is written, and a synthetic native bot walks using it, without legacy hooks |
| R10 | Trustworthy references (M6) | Every recording has a pinned hash, checked when read, with its engine and library named. One bot session is recorded with the SSE2 library and is equal. One includes a level change with bots. Replay refuses truncated files and stale binaries |
| R11 | Documents corrected (H3, H4, H5, M1, M2, M4, M11) | The statements are corrected in place |

**Additional work (D35)**
- **A1, network bounds alongside R1:** limits on queued WebSocket replies, fragment reassembly, connections that never
  finish the upgrade, and closing peers; local-only listening by default. Each limit has a test.
- **A2, exposure requirements:** a document of the network-security work that is **mandatory before any untrusted client
  can reach the server**: password enforcement, authentication, `Origin` handling, resource-exhaustion protection, and
  the rest of review M7, M8 and section 14.
- **A3:** Valgrind re-run on a real bot session.
- **A4:** one command runs the full required-input suite and reports executed and skipped tests separately (M12).
- **A5:** the `csrs-fs-stdio` exception is accepted with the review's corrections: a private, exclusively created
  temporary folder (L1), its C entry marked unsafe, and the working-directory change documented.

**Rules for S4-R**
- Intentional departures from inherited C bugs, for security or correctness, are explicit: each is named in the code
  and in `docs/s4r-remediation.md`, with the C behaviour it replaces. Reference parity does not require reproducing a
  denial of service.
- The original C reference and the existing captures are preserved. Tests are not weakened and unexplained
  discrepancies are not normalized. The resource safeguards (the 8,000 MB browser guard among them) stay.
- Verified corrections are committed one at a time. Independently verified behaviour is kept apart from inferred or
  untested behaviour.
- Outstanding for the owner, not closed by S4-R: the PT phase 2 manual sign-off, browser play against bots, radio
  playback, blood effects and the session replay (review O1), and the cloud actions O2 and O3. *D37: O1 is done
  (15 of 15). The intermittent movement anomaly stays open (`docs/pt2-movement-anomaly.md`).*
- No S5 gameplay work, no merge into `stage/s4`, no push, no deployment, no Cloudflare change. Stop at the S4-R
  completion review checkpoint.

**Closure (D41, 2026-12-17).** The targeted review (`docs/s4r-independent-review.md`, reviewed `d143759`) approved
S4-R with two required corrections, both documents: C1 (`docs/game-interface.md` 17.5 and 18.2 marked superseded by
D35) and C2 (the S5 prerequisites below, "Prerequisites and scheduled findings"). Both are made. R1-R11 are closed.
**R2's community-map round (P3) was not performed**; it is carried to S5.5. The review's new findings N1-N12 are
recorded and scheduled in S5. S4 is closed and `s4/r` is integrated into `stage/s4`.

---

### PT. Interactive playtesting and live diagnostics  *(recurring workflow; added 2026-12-12)*

You launch the game in your own browser on this machine and play, while I watch the running Rust server: its live
console, diagnostic traces and performance metrics, and the browser's console. It becomes a recurring step through
S5 and S6: each newly ported piece of the rules is played by you and observed and diagnosed by me. Everything stays
local and private (no internet service, nothing published); the existing infrastructure is reused, and diagnostics
are written in Rust where that is practical.

**Reuse.** `scripts/play-local.sh` (today it starts the unmodified C server, the client website and the asset paths;
it gains a switch for `csrs-server`), `csrs-server`'s console and status line, the engine's call log (`log.rs`, the
spy's format), `csrs-capture`'s byte-transparent proxy and S3's strict decoders for the WebSocket traffic, the spy
and its movement streams for the C reference, `csrs-probe` for scripted companions, and the deterministic replay
of captured sessions (`cmd_replay`, the movement corpus, `synth-run`).

**Phase 1, available now (after S4 task 5c), with the synthetic Rust game.**
- Launch: one script starts `csrs-server --game synth` and the client website and prints the page to open; Ctrl-C
  stops only what it started.
- You explore the map and test movement and collision by hand (walk, run, jump, duck, ladders, stairs, doors,
  crates, water), including **stuck-player behaviour** (getting wedged between players, props and doors, and coming
  free): the engine times `PM_CheckStuck` with simulation time where C uses machine uptime (D23), so this is where
  that deliberate deviation is judged.
- Live monitoring: the server's console and engine messages, the browser console (forwarded to a local file the
  same way the e2e runs collect it), followed during the session.
- Structured diagnostics: JSON lines per second (frame time, frame-cost percentiles, clients, entities, messages and
  bytes in and out, refused commands, decode errors), written by the server itself.

*Done when:* you play a session of at least ten minutes on de_dust2; the console, the browser log and the metrics
file are followed live and summarised afterwards; nothing leaves the machine.

**Phase 2, required at S4 completion (ReGameDLL through `csrs-gamedll`).**
- Normal Counter-Strike play: buy, shoot, damage, death, round transitions.
- Live monitoring of weapons, damage, entity interactions, round state and networking (the call log, filtered).
- CPU, memory, frame timing and bandwidth measurements.
- Client prediction errors watched live (the client's prediction corrections against the server's movement, from
  the captured traffic and the replay of its commands).
- Trace verbosity and subsystem filters set at run time (console commands to the server).
- Timestamped bug markers you set while playing (a key or console command), carried into every log and recording.
- Session recordings (WebSocket capture, call log, movement stream, metrics) that replay deterministically for
  later analysis and become regression tests.
- An end-of-session report: the bugs at your markers, anomalies (decode errors, refused commands, prediction
  corrections, warnings, slow frames) and performance bottlenecks, with times.

*Done when:* a full round on de_dust2 with two players (you, plus a probe or a second browser) produces the report,
and one recorded session replays to the same server output.

*Progress (2026-12-14, `docs/s4-results.md` 6e-9):* the tooling exists (`csrs-server --record/--replay/--metrics/--console`,
`scripts/play-console.sh`, `play-mark.sh` into the server's console, `play-replay.sh`, `play-report.py`); a session with two
probes (full rounds) produced the report and replayed to the same output (`e2e/s4/replay.sh`). Left: the round with you
playing. *(2026-12-15, D32: the session is prepared, `docs/playtest-pt2.md`: radio, blood, a full round with you and
`scripts/play-probe.sh` as the second player, the recording replayed; 6e-15.)*
*(2026-12-16, D37: **done, manually**. The owner's session passed all 15 items with two people and eight bots, and the
offline replay matched. Open: the intermittent movement anomaly, `docs/pt2-movement-anomaly.md`.)*

**Afterwards (S5, S6).** Each ported feature is played this way before its stage closes; recordings that show a bug
become regression tests; S6 adds the wasm-hosted server to the same workflow. S4-CF (branch `exp/s4-cf`, decision
D22) points its manual playtests at this tooling.

---

### UA. Upstream preservation and archival  *(added 2026-12-13; independent track, not started)*

**Why.** The reference server (the fork's `server/Dockerfile`) fetches source and release packs from GitHub when it is built.
If any of those repositories, tags, release assets or download endpoints disappear, the oracle that every stage measures
against can no longer be rebuilt. UA makes the reference stack rebuildable offline from an archive this project controls. It
also preserves Metamod-P and AMX Mod X as the behavioural references for S7. **Recorded now so S4 is not interrupted.** Nothing
is published, pushed or uploaded without your approval.

**What the reference build fetches** ([verified] in `~/code/csjs/server/Dockerfile`, read 2026-12-13; the licences are from
`docs/licensing.md` and must be checked again in UA.6):

| Component | Origin | Pin | How the reference build uses it |
|---|---|---|---|
| AMX Mod X (Xash3D fork) | `ludufre/amxmodx` | tag `v1.9.0-git5302-xash-git2`, commit `165f205f42f87320d2a0f8137ef92b9d82b192d3`, which the build asserts (`:46-47`) | Built from source, cloned with `--recurse-submodules`. Only the core and the `geoip` module are built (`:52-57`). The CSJS patch is applied first (below) |
| AMXX recursive submodules | as `.gitmodules` at `165f205f` lists them | **not enumerated yet** (UA.1) | Pulled in by `--recurse-submodules` |
| Metamod-P (Xash3D fork) | `ludufre/metamod-p` | release `v1.21p37-xash3d-git2`, asset `metamod-1.21p37-xash3d-git2-linux.tar.gz`, SHA-256 `a9cb1413…5259` (`:65-71`) | **The binary is used; it is not built from source.** The study measured branch `xash3d-fix` at `31758f38` (`docs/sources.md:98`). Whether the release binary was built from that commit is **unknown** (UA.1) |
| AMXX base pack | `ludufre/amxmodx` releases | `amxmodx-1.9.0-git5302-xash-git2-base-linux-gcc.tar.gz`, SHA-256 `75109e22…4037` (`:68`, `:72`) | Extracted into `addons/`. The rebuilt `amxmodx_mm_i386.so` and `geoip_amxx_i386.so` replace the pack's copies (`:80-81`) |
| AMXX Counter-Strike pack | `ludufre/amxmodx` releases | `amxmodx-1.9.0-git5302-xash-git2-cstrike-linux-gcc.tar.gz`, SHA-256 `9c000513…c76c` (`:69`, `:73`) | Extracted into `addons/` |
| AMBuild | `alliedmodders/ambuild` | `5b0aa725beef33c9cf6a1b00659a010c3d9120d3` (`:38-41`) | Installed with pip into a venv. Any Python packages pip resolves are not pinned (UA.1) |
| Metamod SDK headers | `alliedmodders/metamod-hl1` | `18a10db686702e8ae9e0fcb5b5febf8881dc9c2d` (`:42-43`) | `--metamod=` for the AMXX build |
| Half-Life SDK | `alliedmodders/hlsdk` | `a0edb7792a96998d349325bebab8ea41ec5cb239` (`:44-45`) | `--hlsdk=` for the AMXX build |
| CSJS patches and build steps | the fork | the fork commit the reference image was built from: **not recorded yet** (UA.1) | `server/amxx-xash.patch` and its check `server/tests/test-amxx-ip-address.py` (`:48-51`). The `AMBuildScript` truncation done with `sed` (`:52-53`), which is a patch written as a build step. The `offsetof(sv_client_t, edict) == 0x64b40` assertion (`:14-17`). The pinned `XASH_BUILD_COMMIT_DATE` (`:11`) |
| Xash3D FWGS, cs16-client with ReGameDLL_CS | already vendored in the fork (`game/engine`, `game/cs16-client` with `3rdparty/ReGameDLL_CS` and others); no submodules, since no `.git` exists under `game/` ([verified] 2026-12-13) | the upstream commits the vendored copies correspond to: **not recorded yet** (UA.1) | Built from the fork's tree (`:8-31`) |
| Toolchain and images | Docker Hub, Debian | `debian:bookworm-slim` (`:3`, `:84`) and `debian:trixie-slim` (`:59`) by **tag, not digest**. apt reads the live archive | `refs/build-image.Dockerfile` already pins apt to `snapshot.debian.org` at 2026-11-28 for the build stage (`refs/README.md`). The `native-addons` and runtime stages are not pinned that way |

**Approved 2026-12-13 (D25).** Archival work is deferred to this milestone's own slot. It does not interrupt 6b-R.

**Three kinds of dependency, kept apart** (D25):
- *archival dependencies:* everything preserved here so the reference can be rebuilt, such as bundles, release packs,
  images and toolchains;
- *reference-server dependencies:* what the C reference server needs to build and run;
- *final Rust runtime dependencies:* the crates the native server ships with.
The manifest records which kind each component is. Nothing moves from the first two kinds into the third.

**Archive layout.** The bytes stay out of Git history; only text is committed.
- *In the repo (committed after the hygiene grep):* `upstream/manifest.toml`, one entry per component, with these fields:
  origin URL, version or tag, commit, archive file name, SHA-256, size, licence (SPDX plus the exception text's location),
  modifications (patch names, or "none"), purpose (build input / runtime / headers only / behavioural reference for S7),
  and the date checked. Also `upstream/README.md` with the original build instructions (cited, not copied) and the
  patched offline ones, and `upstream/Dockerfile.offline`, a copy of the reference build that `COPY`s from the extracted
  snapshots in place of `git clone`/`curl`. Names, URLs, commits and hashes may be committed (section 2, rule 4).
- *Outside Git history:* `private/archives/` (gitignored) holds:
  - `bundles/<repo>-<commit>.bundle`, the complete history (`git bundle create --all`), for every repository and recursive submodule;
  - `snapshots/<repo>-<commit>.tar`, the source tree with its submodules expanded. These **vendored source snapshots** are what
    the offline build reads; it never uses submodules;
  - `releases/` with the original tarballs and a `SHA256SUMS` file;
  - `images/`, the base and toolchain images saved by digest, plus the `.deb` files or a saved build-stage image wherever the
    snapshot mirror is the only source;
  - `pip/` with the wheels AMBuild needs.
  A second copy off this machine is needed for real preservation (D25):
  - UA produces a portable, checksummed archive of `private/archives/` (one tar per component plus a top-level
    `SHA256SUMS`, with a verifier that runs without network access), suitable for your personal NAS;
  - you manage that copy yourself;
  - nothing goes to a cloud service or external repository without approval.
- **Vendored, not submodules.** The offline build reads only the snapshots. After the licence audit (UA.6), vendored
  upstream source snapshots may go into a **dedicated private reference repository** (D25). Source goes into this
  main repository only when a build or test requires it. Release binaries, Git bundles, container images and
  toolchain archives never enter the main Git history.

**Tasks**
1. *Inventory.* Turn every "not recorded yet" item above into a fact:
   - list AMXX's `.gitmodules` recursively at `165f205f`, with each submodule's commit;
   - resolve the Metamod-P release tag to a commit, and check whether the release states its source;
   - record the pip resolution for AMBuild;
   - find the fork commit and the image digests behind the 2026-11-28 reference image (`csjs-public-server:latest`, from its labels and history);
   - match the vendored engine, cs16-client and ReGameDLL trees to upstream commits, if possible.
   Each fact is tagged as measured or inferred.
   *D25 findings to settle here:*
   - Identify the exact Metamod-P source revision where possible. If its provenance cannot be established, archive
     the original binary and the closest verified source separately, and document the uncertainty.
   - Archive the exact AMXX fork revision and every recursive submodule.
   - Pin the Debian base images by digest, and keep the package versions and build dependencies needed to rebuild
     offline.
2. *Fetch and archive.* Clone each repository in full, then bundle, verify and snapshot it. Download the release assets and check
   them against the Dockerfile's SHA-256 values. Save the images by digest. This is read-only access to public endpoints; it
   uploads nothing.
3. *Manifest and instructions.* `upstream/manifest.toml` and `upstream/README.md`. Copy the CSJS patches into `upstream/patches/`
   only after UA.6 confirms that this is allowed; until then the manifest cites them by path and hash.
4. *Verifier.* `scripts/upstream-verify.sh` checks every SHA-256, runs `git bundle verify`, clones each bundle into a temporary
   directory, and checks that the pinned commit and the snapshot tree match each other.
5. *Offline rebuild (the proof).* Build `upstream/Dockerfile.offline` with networking disabled (`--network=none`, base images
   loaded from `images/`). Use a copy of the fork's tree; `~/code/csjs` is never modified (section 2, rule 6). Compare the SHA-256
   of `xash`, `filesystem_stdio.so`, `cs_server.so`, `amxmodx_mm_i386.so`, `geoip_amxx_i386.so`, `metamod.so` and every
   release-pack file with the original image. Explain each mismatch (timestamps, paths) or fix it, as `refs/` did with the `date`
   wrapper.
6. *Licence audit* (before **any** public distribution of snapshots, patches or packs; the text-only manifest can be committed
   earlier):
   - Metamod-P is GPL-2.0 with the HL linking exception. Check whether it is "only" or "or later". **If GPL-2.0-only is
     confirmed (D25), no Metamod-P source is translated into or included in this GPL-3.0-or-later project.** S7 then
     builds the equivalent functions independently, from the documented interfaces and behaviour.
   - AMX Mod X is GPL-3.0-or-later with its HL/MOD and plugin exceptions, and `amx.cpp` carries the CompuPhase zlib-style licence.
   - metamod-hl1, hlsdk and AMBuild: their licences are not yet checked in this project.
   - The Half-Life SDK terms (free only, restrictions on redistribution; `licenses/valve-hl1-sdk/LICENSE`).
   - ReGameDLL's MIT licence next to per-file GPL headers.
   - The GPL source obligations for any binary in the release packs.
   - Any third-party data inside the packs, such as a GeoIP database, whose terms differ [inferred, check].
   Record the results in `docs/licensing.md` and add any new entries to `NOTICE` and `licenses/<component>/`.
7. *Valve assets.* Confirm that no archive, pack or image layer contains proprietary Valve game files. The reference image
   mounts game data at run time (`-rodir /data`) instead of containing it. Check this anyway, and keep assets out of every
   public artifact. The check follows section 8, *Public release: game assets* (D34): by content, not by file name, and
   covering Turtle Rock Studios' Condition Zero content as well as Valve's.
8. *Results.* Write `docs/ua-results.md` and update `STATUS.md`, then stop and ask.

**S7 link.** The archived Metamod-P and AMX Mod X sources, and the offline-rebuilt reference server, are S7's **behavioural
references and oracle**:
- hook tables, and the order and results of pre and post calls;
- plugin load and unload behaviour;
- what the stock plugins actually do (risk 10's first step);
- golden message streams for "welcome" and "kick by name".
The S7 replacements are **native Rust**. They are written from documented behaviour, citing file and line, not by translating
the code (section 2, rule 8, and the GPL-2.0 question in UA.6).

**Guardrails**
- Nothing archived becomes a dependency of the final native Rust server. No crate links, loads or bundles Metamod-P, AMXX,
  hlsdk or AMBuild code. Archived material is used only by reference builds, tests and documentation. The exit check greps
  the workspace (`Cargo.toml` files, `build.rs`, `include!`, `libloading` paths) for references to `upstream/` or
  `private/archives/` outside test and reference tooling.
- No decompiling or disassembling of the release-pack binaries. They are compared by hash only.
- Archival work happens outside `~/code/csjs` and `~/code/csjs-wasm-server`, never inside them.

**Exit criteria.**
- (1) Every row of the manifest is filled from a measurement.
- (2) `upstream-verify.sh` passes.
- (3) The offline rebuild succeeds with networking disabled, and its binaries are hash-identical to the original's or every
  difference is explained.
- (4) The rebuilt image serves the unmodified browser client on `de_dust2`; `meta list` shows AMXX running; `amxx plugins`
  lists the same plugins as the original image.
- (5) The licence audit is recorded.
- (6) The no-legacy-dependency grep is clean.

**Riskiest assumption:** that the 2026-11-28 reference build can be reproduced offline. Three weak points:
- the Metamod-P binary comes from a release whose source commit is not yet identified;
- the Debian base images were pulled by tag;
- the `native-addons` stage reads the live trixie archive.
If any of these cannot be recovered, the archive keeps the original artefact (the release tarball, or an image saved by digest)
as the reference, and the gap is documented.

---

### S5. Port the rules to Rust  (`csrs-rules`)  *(revised 2026-12-16 by D35; starts only after S4-R is accepted)*

**Approach (D35): pure Rust, verified side by side.** `csrs-rules` is a pure-Rust game behind the native interface
(`csrs-game`) from its first commit. ReGameDLL is the **reference**, run in a separate process with the same engine, map,
seed and scripted inputs, and each feature's messages and entity state are compared with it. There is no mixed world of
Rust and C++ entities, and no C++ object-layout compatibility layer is built: ReGameDLL finds classes through private
data, so native entities are invisible to its sphere searches and dispatch (review H6). The existing playable hybrid
server (the Rust engine hosting the unmodified ReGameDLL) is kept working throughout S5. Scenarios are per feature, and
random draws are labelled by caller, because the draw sequence diverges while features are missing. *(Not built yet:
`random_long` and `random_float` take no label and the call log keeps no values; S5.1, D41.)*

*Superseded (kept for the record):* the original approach was a `GameRules` trait plus a C-ABI adapter, with Rust and C
entities in one world, tested first with one pure-Rust `info_target`. The review showed that test would pass without
exposing the problem. S4-R R9 ran a limited spike with a hard case: a native entity in a grenade's blast radius
beside a C++ player (`experiments/mixed-grenade-spike`). The finding holds, and the failure comes earlier than
predicted. A solid native entity crashes the game when a player looks at it (`UpdateStatusBar`). A non-solid one takes
no damage, and the blast's search stops at it, so every later entity is skipped. The spike is not developed further.

**Bots (D35):** native bots use the bot-command contract of S4-R R9 (`docs/bot-commands.md`, `Game::bot_commands`): the
game returns each bot's commands as data, and the engine runs them at C's point (inside the frame, after the round
logic and before entity physics), with deterministic scheduling and no legacy hooks. Two differences from C's
interleaving are recorded there.

**Milestones (review section 15).** Each ends with a C comparison of its own scenario.

| Milestone | Content | Exit check |
|---|---|---|
| S5.0 Gate | S4-R (R1-R11); corrections C1 and C2 | S4-R accepted (D41); the disk-usage audit reviewed by the owner |
| S5.1 Skeleton | `csrs-rules` runs a map: spawn points, players, teams, joining, basic map entities. Unknown classes are listed, not fatal. **First (D41):** the side-by-side comparison harness with labelled random draws; the recording and comparison-tool fixes N7 and N8 | An unmodified browser joins, walks and changes level for 10 minutes without a prediction error. The harness fails on each injected difference. The manual C-versus-Rust browser movement-anomaly comparison is done before S5.1 closes |
| S5.2 Rounds and money | Round timer, win conditions, money, buy menu | Message streams equal C's over three scripted rounds |
| S5.3 Weapons | **Before it starts (D41):** native player bone and animation setup, deterministic `pow` and `acos`, the lag-compensation regression tests (N3). Then weapon data, spread, recoil, damage, armour, grenades; one weapon family at a time | Per weapon: shots, random draws, damage and money equal, for standing and moving targets, with and without simulated latency (the S4-R R3 harness, D38: `e2e/s4r/lag-combat.sh`). Carried over from S4-R R3 (D39): the hitgroup of every hit read, not inferred from damage (a server-side record of the trace result); several runs per case, so a hit-rate difference smaller than 0.1 can be seen; an enemy target with armour as well as a teammate |
| S5.4 Objectives | Bomb, then the classic hostages | Plant, defuse, explode and rescue scenarios equal |
| S5.5 Map entities | Doors, trains, buttons, triggers, breakables, `game_*` | Stock maps load with no unknown class; a chosen set of community maps plays, including R2's round carried from S4-R (D41) |
| **S5.6 Core complete** | ReGameDLL not loaded; no unsafe code in the process (the unsafe C-callback world split out of `csrs-pmove`, D41) | Two browsers play a full match; the same build runs as wasm32 with equal tick hashes |
| S5.7 Navigation | Hardened parser (upstream `2b31a76` matched in behaviour, not by translation; fuzz target from its first commit, pinned meshes as seeds), path finding; mesh generation last | Fuzzed; same paths as C for a fixed set of queries |
| S5.8 Bots | Profiles, states, buying, combat, objectives | Human against bot in a browser; behaviour within agreed limits of C |
| S5.9 Chatter | Phrases, places, radio | Same events in the same situations; compared by behaviour (C uses libc `rand()`) |
| S5.10 Improved hostages | `CHostageImprov` and its local navigation | The `cs_office` scenario |

**S5.6 is the core native Counter-Strike completion milestone.** It removes the 32-bit library, all FFI and the
`csrs-fs-stdio` exception. Native navigation, bots, chatter and the improved hostage AI (S5.7-S5.10; about 39,600 lines
of C++, `wc -l` of `dlls/bot`, `game_shared/bot`, `dlls/hostage`, D32) follow it and **remain project objectives**; they
do not delay S5.6. Bots are compared by behaviour from S5.8 on: call-for-call equality would force a translation of the
C++ design. They run against ReGameDLL with the `configs/zbot` and `configs/hostage-ai` profiles.

#### Prerequisites and scheduled findings (D41)

From the targeted S4-R review (`docs/s4r-independent-review.md`: correction C2, findings N1-N12, section 6). A milestone
does not close while an item due by it is open. Items that make a tool trustworthy come before the first S5 result
that relies on that tool.

| Due | Item | Source | Accepted when |
|---|---|---|---|
| S5.1, before any comparison relies on recordings | **Recording integrity.** A recording cut exactly between two events is detected (an event count or end marker checked at replay); `scripts/play-replay.sh` builds the server or checks its binary against the recording's pin | N7 | The review's cut (4,747 of 8,517 frames, reported `truncated: false`) is refused; a stale server binary is refused |
| S5.1, before its comparisons, if the call-log comparator is reused | **Comparison-tool correctness.** The `("dll.Spawn", "r.st.*")` justification narrowed to the `Spawn` calls that remove their entity (12 of 55 in the review's count) | N8 | Missing state on a live entity's `Spawn`, injected, fails the comparison |
| S5.1 | **Side-by-side comparison harness.** `csrs-rules` and ReGameDLL in separate processes, same engine, map, seed and scripted input; messages, entity state and draws compared per tick. `--replay` cannot do this: it refuses a recording made with another game | N2, C2 | Equal runs pass; each injected difference (a message field, an entity field, one extra draw) fails and is reported at its tick |
| S5.1 | **Labelled random draws.** `random_long` and `random_float` take a caller label; the call log records label and value | N2, C2 | An injected extra draw shows as one labelled difference, not as a shifted sequence |
| S5.1 (early) | The R1 test applies its 10 ms bound only in optimized builds (P2, approved, not done) | N10 | The debug-build run is not timing-dependent |
| S5.1 (early) | `scripts/wasm-check.sh` covers `csrs-engine` and `csrs-game` by default | N12 | Both in the default list |
| Before S5.1 closes | **Manual C-versus-Rust browser movement-anomaly comparisons** (`docs/pt2-movement-anomaly.md`, prepared in D38). The forward jump is not explained; a prediction correction is one candidate | Review section 6; D37, D38 | The anomaly is seen on both servers, or its server-side cause is found and fixed; the result recorded |
| Before S5.3 | **Native player bone and animation setup.** Animation state (pitch, yaw, gait sequence, gait yaw: `dlls/animation.cpp:983`) in the record, and a read view of the store for the `Bones` trait | N2, C2 | Hitbox positions equal ReGameDLL's for recorded poses, standing, moving and crouched |
| Before S5.3 | **Deterministic `pow` and `acos`** in `csrs-math` (damage falloff `dlls/cbase.cpp:1432`; bone blending) | N2, C2 | As R7: equal to i686 glibc on at least 10 million inputs plus edge cases, on i686, x86-64 and wasm32 |
| Before S5.3 | **Lag-compensation regression tests** for all five faults the existing tests missed: latency taken as 0; interpolation time ignored; newest frame skipped; update interval taken as 0; rewound player not relinked | N3, C2 | Each fault, injected, fails at least one test. The review's rewind-age measurement (0, 50, 100, 200 ms delay; interpolation 0, 50, 100 ms) becomes a test; the relink fault needs its own test (a world query sees the rewound position), because the age measurement does not catch it |
| S5.5 | **Community-map validation**, including R2's round (P3): an unmodified community map using `TraceModel` and one using `NumberOfEntities` each play a round | R2; review section 6 | Recorded with the map's hash |
| S5.6 | The unsafe C-callback world split out of `csrs-pmove` | N2, C2 | `csrs-pmove` builds with `#![forbid(unsafe_code)]` |
| S5.8 | The bot-command contract test with several bots | Review 4.3 | Passes; any ordering difference from C recorded |
| Before any 32-player test (E15) | **Historical frame decoding on demand** in the rewind (`unlag.rs` `setup` decodes all 64 frames; C stops at the one it needs) | N4 | At 32 moving clients the rewind's cost is close to the 16-frame experiment (review: 4.37 ms off, 10.4 ms on, 5.45 ms with 16 frames) and the frame stays under 10 ms |
| Before any untrusted network exposure | **N5 and N6** (E16, E17 in `docs/network-exposure.md`) and every other open item there | N5, N6 | That document's criteria |
| When convenient, by S5.6 | `is_nav` panics on some non-ASCII names with no normal extension (operator files only) | N9 | A test with such a name passes |
| When convenient, by S5.6 | The Docker smoke test reports a memory-guard refusal as "never got into the game" | N11 | The guard's message is shown |

Already done and not repeated: N1 (C1). The open limits of R3 and R8 stay where D39 and D40 put them (S5.3, S6).

**Per-feature loop**
1. A scripted scenario for the feature, run on pure ReGameDLL (with the S0.5 spy where useful): golden message stream and
   entity state.
2. Implement the feature in `csrs-rules`; run the same scenario on the same engine; compare.
3. Commit when equal; update the feature table in `docs/rules-status.md` (ported / C-only, lines covered out of 86.5k).

**Exit criteria:** each milestone's check above; no regression in the 10-minute two-client test. S5 is "done" at S5.6 for
the core game; S5.7-S5.10 have their own checks.

**Ask before continuing:** after each milestone, whether to continue, reorder, or stop.

---

### S6. WebAssembly build  (`csrs-host-wasm`)

**Tasks:** `wasm32-unknown-unknown` (or WASI) build of engine plus Rust rules; the host calls `tick()` from its timer; `Transport` over a host-provided
WebSocket; preprocessed server-only map blobs (collision hulls, entity lump, hitboxes, precache names; a few MB instead of 236 MB opened files),
stored with the original map CRC; Node or `wasmtime` as the host. Measure memory and tick jitter.

**Exit criteria:** the browser client joins and plays as in S4, served by the wasm build; peak memory recorded; tick deviation at 100 Hz recorded.

**Network performance testing (D38):** reuse the S4-R R3 latency harness: `csrs-capture proxy --delay-ms <up>,<down>`
(a one-way delay per direction; the round trip is their sum), the interpolating and strafing probe (`csrs-probe --aim
… --interp <ms>`, `--face 0 --strafe`), `e2e/s4r/lag-matrix.sh` and `lag-hits.py`, and the move log's server-measured
latency (`lat`). Carried over from S4-R R3 (D39) as requirements here: simulated jitter and packet loss (the proxy
delays only, in order, without loss), and repeated runs per case. From S4-R R8 (D40): outcomes that depend on the phase between a
client's commands and its updates (departure D7) are compared as distributions over repeated runs, with clients that
send at any phase (`csrs-probe --nodelay`, as the browser does), never one run against one run.

**Note:** if you take the early-slice shortcut (6.1), run this stage on the S1 thin rules inside the S4 engine and call the result "S6-early".

---

### S6b. Cloudflare Durable Object host  *(optional; **dropped by D8, 2026-12-07**, kept for reference)*

Only after S6. One DO per match, WebSocket from the browser to the DO, ticking via `setInterval` (hibernation is off while timers run).
Check the unmeasured assumption: whether incoming WebSocket messages count toward the **1,000 requests/s soft limit** per object. 16 players
× 60-100 `clc_move` per second is 960-1,600 messages/s [inferred], so test with 10 players and a lowered `cl_cmdrate`.

**Exit criteria:** one match runs on the edge, memory under 128 MB, tick deviation at 100 Hz measured there (`experiments/do-tick-jitter` is the local baseline: timers about 1 ms late).
Cost estimate to confirm: about $11.5/month for 10 players, $18.5 for 16 [arithmetic from docs, not measured].

---

### S7. Rust hook API, then optional wasm plugins  (`csrs-hooks`)

**Tasks:** typed hooks `Hooks<Pre, Post>` with priorities and `Continue`/`Supercede`; explicit engine events (for example `on_client_drop(slot, reason)`)
instead of offset-patching; a Rust plugin and a `wasmtime` plugin both implement "welcome message on join" and "kick by name"; a plugin that panics or traps
is unloaded while clients stay connected. Study `goldsrc-runtime` (alpha, MIT OR Apache-2.0) for the ABI design.
Decide here whether any stock AMXX plugin behaviour (admin, map vote, chat) is worth rebuilding, and only then whether a Pawn interpreter is.
**Behavioural references (UA):** the archived Metamod-P and AMX Mod X sources, and the reference server rebuilt offline, are the
oracle for these checks. The Rust implementation follows their documented behaviour; it does not translate their code (UA, S7 link).

**Exit criteria:** the three checks above, measured.

---

## 8. Cross-cutting

**Testing layers.** (1) unit tests with synthetic fixtures, (2) golden-file comparisons against S0.5 logs, (3) replay tests on captures (S3), (4) fuzzing, (5) the
two-browser end-to-end checks. Each stage's exit criteria name which layer proves them.

**Documentation per stage.** Each stage ends with `docs/<stage>-results.md`: what was built, what was measured against the guesses here, what surprised you,
and updated risk tags. Keep claims tagged.

**Licensing bookkeeping.** The upstream archive (UA) gets its own audit before anything in it is distributed (UA.6). After each stage: SPDX headers present, NOTICE lists any file mirroring HLSDK structs or derived from LGPL/GPL references, the Valve SDK
license text stays at `licenses/valve-hl1-sdk/LICENSE`. Nothing distributed here may be sold ("free only" from the SDK terms).

**Public release: game assets** *(D34, 2026-12-16; binding on any future public release, with UA.6's licence audit)*.
The source is public. The games' files are not ours to distribute.
1. **No proprietary game assets anywhere public.** No Valve or Turtle Rock Studios content (Half-Life,
   Counter-Strike, Condition Zero: maps, models, sounds, sprites, WADs, bot databases, chatter, hostage models and
   voices, navigation meshes made from their maps, configuration copied from their installations) may be in Git history
   (any branch or tag), release archives, container images, or any other package distributed publicly.
   Names, sizes, hashes and provenance records may be published; the bytes may not.
2. **Users bring their own files.** The release provides import and preparation tools that run on files the user supplies
   from their own installation, and builds everything else locally. That covers: finding the game folders; checking files
   against published hashes; building manifests and stages (`csrs-assets`); generating navigation meshes on the user's
   own reference server (`e2e/s4/navgen.sh`); and assembling the private profile folders. The tools do not download game
   content from anywhere.
3. **The optional profiles stay optional.** zBot (bot chatter) and the improved hostages (models, voices) stay separate
   rule lists (`crates/csrs-assets/rules/profile-*.txt`). Each builds a profile manifest on top of the standard one,
   and the profiles share objects with it. A normal session never downloads profile files (only the standard pointer
   is read). Server-only files (`rules/server-only.txt`: bot databases, meshes, `.cfg`) never enter a browser manifest.
4. **Audit by content, not by name.** Before a release, the whole Git history (every reachable and unreachable object,
   every branch and tag) and every generated artifact (archives, container image layers, wasm and native binaries,
   generated manifests and docs) are scanned for proprietary content. The scan does not trust file extensions:
   - every blob, layer file and archive member is hashed and compared with the hash lists of the user's own
     installation and of the pinned archives (`refs/upstream/*members.tsv`);
   - files are recognised by content (magic numbers of BSP, WAD, MDL, SPR, WAV, ZIP, gzip; RIFF headers), including
     inside compressed and nested archives;
   - embedded data is looked for in binaries (large high-entropy blobs, known asset hashes in data sections).
   `scripts/hygiene.sh` covers only staged files and known patterns; the release audit is a separate, recorded step
   with its own report.
5. **Authenticated access for the personal asset store.** The existing R2 store is personal. Its access is to be
   planned so that only the owner (and people they name) can fetch the files, instead of anyone with a URL. Options to
   weigh: Cloudflare Access on the asset host (an identity check, and a service token for the test scripts); or a
   Worker that checks a signed token before reading R2. The plan must cover: the browser client's asset loader
   (credentials or tokens on `fetch`, CORS with credentials); the cache rules; the test scripts' and probes' access;
   and the rollback. Nothing changes on the standard R2 assets or the access configuration without separate approval.
   Until then, no additional proprietary files go to R2 (the Condition Zero profile upload was reverted under D34).

**Dependencies.** Prefer small, well-known crates (`sha2`, `flate2`, `serde_json`, `tokio`, `tokio-tungstenite`, `libloading`, `libm`, `cc`). Record the license of each new
dependency in a table in `docs/dependencies.md`. LGPL crates (`xash3d-protocol`, `dem`, `xash3d-sdk`) are references, not dependencies, unless you decide otherwise (D1).

---

## 9. Risk register, ranked, with the cheapest early test

| # | Risk | Stage | Cheapest early test |
|---|---|---|---|
| 1 | pmove and prediction parity (f32, libm, x87 vs wasm) | S2 | Section S2 tasks 1-2 can run during S1: compare float flags and a few `AngleVectors` results |
| 2 | Size of the rules (86.5k lines) | S5 | Count lines already covered per feature; the plan allows stopping at a hybrid |
| 3 | Licensing (derivative work, HLSDK terms, per-file ReGameDLL headers) | all | `git blame` check before S4; NOTICE maintained per stage |
| 4 | Sign-on download timeout | A0 | A0.0 probe, half a day |
| 5 | HUD payload mismatch confuses or crashes the client | S1 | Golden payloads from S0.5 |
| 6 | Engine-function subset too big | S4 | S0.5 census |
| 7 | ~~Rust and C entities cannot share one world~~ *Retired by D35: confirmed by the R9 spike; S5 builds no mixed world* | S5 | ~~One trivial Rust entity next to ReGameDLL~~ |
| 8 | Decoding protocol from captures alone is incomplete | S3 | Capture proxy plus the first 20 packets of a session decoded by hand |
| 9 | Durable Object message rate | S6b | Local `workerd` flood test before deploying |
| 10 | A small hook API cannot replace stock plugins | S7 | List what the stock plugins actually do before designing |
| 11 | An upstream repo, tag or release asset disappears, and the reference server can no longer be rebuilt | all (oracle), S7 | UA.2: bundle the repositories and download the three release packs, checked against the Dockerfile's SHA-256 values (half a day) |

---

## 10. Status tracking

Keep `docs/STATUS.md` as the resume point: current stage, last commit, what is waiting on you, machine state created (images, folders), and the next action.
Update it at every stop. A session that crashes must be resumable from this file alone, as session 2 was not.

---

## 11. Working rules for the coding agent (copy into CLAUDE.md for the build phase)

- Work on one stage at a time. Read this plan's stage section first, then `STATUS.md`.
- Create the stage branch, write tests before the implementation where an oracle exists, commit small.
- Never run containers as root and never leave root-owned files in the repo; remove temporary images and containers you created and list them in STATUS.md.
- Never put asset bytes, captures, hostnames, project ids or credentials in the repo. Run the hygiene grep before each commit.
- Do not modify `~/code/csjs` or `~/code/csjs-wasm-server`. Loader work (A0.6) goes on a branch of the fork, and you hand the diff to the owner.
- Uploads to R2, DNS and Cloudflare changes, and require owner approval, present the commands, do not run them until approved.
- Report measured numbers against the plan's guesses. If a guess is off by 2x, say so and propose a re-plan.
- At the end of a stage: update STATUS.md and the stage results doc, commit, then **stop and ask**.

---

## 12. Decisions for you

| ID | Decision | My recommendation |
|---|---|---|
| D1 | FFI layer for the engine/game structs: depend on `numas13/xash3d-api` or own `csrs-abi` | Start with your own small `csrs-abi` for S1 (you learn the layouts, and your abi-layout experiment already checks them); compare with `xash3d-api` afterwards |
| D2 | After S4: pure-Rust rules (S5) or the early WebAssembly slice | Early slice first; it gives the WASM learning without the 80-200 day wait [proposal] |
| D3 | Include S0.5 spy shim | Yes: it removes three of the study's riskiest unknowns |
| D4 | Where the A0 loader lives | A branch of your CSJS fork; this repo keeps the CLI and docs |
| D5 | Order | A0, then S0.5, then S1 |
| D6 | Keep the `valve.zip` path as an A0 fallback | Yes for at least one release |
| D7 | License review point for ReGameDLL-derived code | Before S4 starts, with `git blame`. **Brought forward by D17: done 2026-12-08 for the movement code (`docs/licensing.md` section 4)** |
| D8 | Internet hosting (**decided 2026-12-07, owner**) | **No internet web services for now; running stably on the local machine is the goal.** S6b (Durable Objects) is dropped. A0.5 uses a local static server instead of R2/Cloudflare; the R2 plan and script are parked. The production-tunnel timeout check and the `do-tick-jitter` deploy are dropped. S6 (wasm build hosted by Node/wasmtime) is local and stays in the plan |
| D9 | R2 hosting for A0.5 (**decided 2026-12-07, owner; amends D8**) | **Back on, with the `cf` CLI** in the project's own zone, with your approval for each change. Names, account and zone IDs stay out of the repo. Local play stays the priority; S6b and `do-tick-jitter` stay dropped |
| D10 | `stored: gzip` (**decided 2026-12-07, owner**) | Keep it: 59.3 MB instead of 97 MB for a first `de_dust2` visit; the CDN does not compress these types by default |
| D11 | Game page host (**decided 2026-12-07, owner**) | The Rust version's game page goes on `<site-origin>` in the project zone (already allowed by the asset CORS rules) |
| D12 | S0.5 pmove record (**decided 2026-12-07, owner**) | Record every world query inside `PM_Init`/`PM_Move` (all `playermove_t` callbacks, their arguments, results and order, the entity lists, hull and surface information, randomness, time, side effects, game state carried between calls) in a versioned format (v2, `docs/pmove-format.md`), so movement can be tested deterministically without a BSP loader or collision engine and replay can detect divergence. v1 and the golden fixtures stay. Long term: interchangeable world-query backends (C engine through FFI, recorded replay, native Rust; `docs/world-query.md`). Replay is built in S2, and it does not replace map-based integration tests |
| D13 | Movement coverage before closing S0.5 (**decided 2026-12-07, owner**) | Record-and-replay architecture and the three interchangeable world-query backends approved. Close the recording gaps first: a coverage matrix, short targeted sessions (no long headless sessions), v2 validated against v1, gaps listed as confirmed or assumed, floating-point differences documented (strict bit-for-bit comparison kept; numerical-divergence diagnostic mode planned for S2), the hidden-counter verification for S2 documented. Replay itself and any Rust movement or collision code stay in S2. Done: `docs/movement-coverage.md`, `docs/float-determinism.md`, `docs/pmove-format.md` |
| D14 | Floating-point baseline for S2 (**decided 2026-12-07, owner**) | `csrs-pmove` adopts standard IEEE 754 semantics (no fast-math, no contraction, no x87 emulation unless testing shows a meaningful need), so that the native server and the wasm client can share one movement implementation. Three references are kept apart: the **x87 original** ReGameDLL (historical behaviour, all S0.5 goldens preserved), an **SSE2** ReGameDLL built with only the floating-point flags changed (strict bit-for-bit numerical target), and the **original wasm client** (prediction compatibility; parity with SSE2 not assumed until measured). Instructions and the run-time FP environment are verified, not assumed. Done: `refs/README.md`, `docs/float-determinism.md`, `scripts/build-ref.sh`, `scripts/pm-replay.sh` |
| D15 | S2 references and math functions (**decided 2026-12-07, owner**) | (1) Commit the S2 reference work. (2) Record C1-C4 with the SSE2 ReGameDLL **and** the SSE2 Xash3D engine; these recordings are the **primary strict numerical parity reference**, and every x87 recording is preserved. (3) Strict bit-for-bit comparison with numerical divergence diagnostics stays; no x87 emulation and no blanket floating-point tolerance exceptions. (4) The final `sinf`/`cosf` implementation waits for the client-parity experiment; preference: one deterministic implementation shared by the native Rust server and the wasm client. If an algorithm is ported, port the permissively licensed upstream Arm optimized-routines (MIT or Apache-2.0 with LLVM exception), not glibc (LGPL-2.1-or-later), keeping all attribution and licence notices. (5) Emscripten image approved, pinned by version and digest. Done: recordings `sse2full-cov-*`, `experiments/math-parity/`, `experiments/client-parity/`, findings and proposal in `docs/math-functions.md` (the `csrs-math` crate: approved, D16) |
| D16 | `csrs-math` and the S2 scope (**decided 2026-12-08, owner**) | `csrs-math` becomes the small shared deterministic math crate: the validated Rust port of Arm's `sinf`, `cosf`, `sincosf`, with the upstream licence notices, attribution and source revision kept. The exhaustive parity tests stay as reproducible validation tools, and a lightweight regression suite runs routinely. Results must be bit-for-bit equal on the supported native and wasm targets, with no compiler optimisation or platform implementation allowed to change them. `csrs-pmove` builds on it. `atan2f`, `acosf` and `powf` are deferred to the stages that need them; the scope is not expanded. The x87, SSE2 and wasm reference recordings are preserved. The client's prediction-only paths and cumulative movement drift are documented and handled in the client and integration test stages; they do not block S2. Proceed with the Rust movement code and the parity harness. Done: `crates/csrs-math`, `crates/csrs-pmove`, `crates/csrs-pmove-dll`, `docs/s2-results.md` |
| D17 | End of S2, start of S1 (**decided 2026-12-08, owner**) | (1) Canonical movement variant: the reference server's ReGameDLL as compiled; the SSE2 reference is the strict numerical baseline. (2) No FMA compiler flags; the math restrictions and cross-platform regression tests stay. (3) Commit sessions 9 and 10 after diff, test and hygiene checks. (4) Proceed to S1. (5) D1: own `csrs-abi`, built on the layout experiments, consolidating the existing ABI definitions where it fits. Also: S2 marked implementation complete with the live check pending; S1 task 6 amended (integrate `csrs-pmove` directly, C reference for diagnosis only); `docs/world-query.md` rewritten to the implemented interface; git workflow reconciled without rewriting history (section 2, rule 7); the ReGameDLL file-level licence review brought forward; the hidden-counter checks audited (`docs/pmove-format.md`); the original browser client stays the compatibility target, no Rust client rewrite. S1 stays focused: join, spawn, walk, jump, duck, basic HUD |
| D18 | End of S1, start of S3 (**decided 2026-12-08, owner**) | (1) S1 accepted, with the map-change check of about 10 s and headless testing as documented limits; S2's last criterion accepted; both closed. Measured prediction consistency (0 corrections) stays distinct from visual confirmation of no rubber-banding, which was not done. `TeamInfo` and `ScoreInfo` are documented as contextual differences, not as identical in every occurrence. (2) Merge `stage/s2` then `stage/s1` into `main` after checking ancestry, dependencies, the earlier A0 and S0.5 work and the merged test results; history preserved; no push. (3) Proceed to S3 as planned; S1 is not extended with weapons or rules. S3's reference captures come from the original ReGameDLL server with multiplayer, weapons, damage and round transitions; oracle first, byte-for-byte comparison, synthetic fixtures, private capture storage. (4) Clippy installed in the pinned toolchain image and run on the workspace (`scripts/clippy.sh`). The headless browser memory issue stays open and is investigated only if it blocks development or validation. Priorities: educational value and technical correctness over production readiness and exhaustive coverage |
| D19 | The netchan cookie and S3 task 3 (**decided 2026-12-09, owner**) | Implement `NET_EXT_NETCHAN_COOKIE` with the engine's negotiation, packet semantics, random first sequences and sequence arithmetic; support connections with and without it; separate the codec from the channel state; injectable randomness for tests; test valid, invalid, missing and previous-session cookies, wraparound, duplicates and fragment reassembly; verify every `cap2` packet and LZSS byte for byte; keep the bit serialization without unsafe uninitialized memory; protocol 49 only, not GoldSrc 48; the headless browser issue stays separate unless it blocks protocol coverage. **Done in session 13** (`docs/s3-results.md`, task 3) |
| D20 | End of S3, start of S4 (**decided 2026-12-11, owner**) | (1) S3 accepted and closed, with four documented limitations: the trailing pad bits, the indirect validation of captured entity frames (described as **partially verified**, not as direct C decoder parity on every captured frame), the 17 unmatched player commands and the unexplained client sequence gaps. The suspected legacy engine defects are not investigated further. (2) Merge `stage/s3` into `main` after checking ancestry, workspace tests, Clippy and hygiene; no push. (3) Keep the fuzzing infrastructure and regression tests, and the corpus locally if storage permits; the `csrs-fuzz` image may be removed if it can be rebuilt from the pinned versions. (4) Proceed to S4 on `stage/s4`, with these rules: the unmodified browser client and the original ReGameDLL stay the compatibility references; oracle first, above all for BSP parsing, collision and engine callbacks; the **SSE2 engine** is the strict numerical collision reference; reuse the S3 protocol crates, no duplicated networking; incremental, independently testable components; full-precision authoritative game state kept apart from quantized network state; C ABI compatibility and `unsafe` FFI isolated; engine functions implemented in the order of the observed ReGameDLL census; no S5 game-rule work. Priorities restated: learning, measurable correctness and manageable increments over production readiness |
| D21 | Native Rust game interface (**decided 2026-12-11, owner**) | (1) Tasks 2b and 2d accepted; proceed with task 3, `csrs-bsp`. (2) Develop a **native Rust game interface during S4**, and keep the original C ABI host as an **isolated compatibility adapter** for ReGameDLL (`csrs-gamedll`). The long-term aim is the whole server stack in Rust, even where that costs more development time, effort or tokens: this is a private educational project, and learning Rust-native engine architecture matters more than minimising effort. (3) Objectives: the engine is designed around safe native Rust interfaces, not permanently around the C ABI; the interface grows incrementally from measured engine and game-library needs; traits, typed state, explicit ownership and stable entity handles where they fit; legacy C structs, raw pointers, dynamic loading and the necessary `unsafe` stay inside the ABI and compatibility layers; ReGameDLL compatibility is kept through `csrs-gamedll`; the original ReGameDLL and Xash3D stay behavioural references and test oracles; native Rust game rules will later run through the Rust interface without C function pointers; native and WebAssembly execution are both design targets; the interface is validated with a small synthetic Rust game before it grows; `csrs-pmove`, `csrs-math` and the protocol crates are reused; the full S5 rules are not started in S4. (4) S4's milestones are unchanged: host the original ReGameDLL, support the unmodified browser client. (5) The superseded development recordings are kept. Oracle first, strict parity, Clippy and hygiene stay; commits without pushing |
| D23 | Task 6a accepted; the movement clock (**decided 2026-12-12, owner**) | (1) Checkpoint 6a is accepted and the random-draw investigation closed: the engine's own draws keep C's exact call order (qport at start, 16 salts at map load, one per real join, one per bot command before the clock gate), held by `csrs-game-synth/tests/bots.rs` and `csrs-spy`'s trace replay. (2) **Deliberate behavioural deviation:** the movement code's `Sys_FloatTime` (used only by `PM_CheckStuck`'s 0.05 s throttle) is simulation time, not the C engine's machine uptime rounded to float, whose decisions depend on how long the host has been up (96.5 % of 10,100 recorded decisions agree; `s4-results.md` 6a-2). Stuck-player behaviour is evaluated during manual playtesting (PT). (3) The synthetic game's spawn-point fix from S4-CF is taken into `stage/s4`. (4) Task 6 continues to the next review stop once the ReGameDLL adapter, entity storage, FFI pointer handling and nested callbacks exist and are exercised by integration tests. D22 (Cloudflare) is recorded on `exp/s4-cf` until that branch merges |
| D24 | The string pool belongs to the entity store (proposed 2026-12-13 in task 6b; **accepted 2026-12-13 by the owner, with the review's five modifications (D26), implemented in 6b-R**) | **Accepted with modifications:** (1) the C arena grows by blocks that never move, and a refused allocation stops the server instead of returning 0; (2) the arena and edict block are owned jointly with the adapter, and have process lifetime under a real library; (3) the memory a foreign `string_t` may name is specified, and non-UTF-8 text is never read as empty (it is handled losslessly, as bytes); (4) the string methods move out of `EntityStore` into their own small trait, and native string handles stay opaque, independent of the C representation; (5) the two-map test with the real library is part of acceptance. *Original proposal:* A store owns its strings (`EntityStore::alloc_string`, `string`, `clear_strings`), not the engine. For `CEdictStore` a `StrId` is the `string_t` itself: the offset from `pStringBase`, which points at the store's arena. Offsets outside the arena (ReGameDLL's `MAKE_STRING` of its own literals) resolve through memory the adapter knows: its private blocks, lent files, fixed blocks and the library's readable segments; anything else reads as empty and is counted. The native store keeps its own pool. Why: ReGameDLL keeps `string_t` values in its own objects, makes some itself (`MAKE_STRING`, a pointer difference on 32-bit, `dlls/qstring.h:89`) and tests them against zero (`iStringNull`, `:64`, `:98`), so a translation table between `StrId` and `string_t` would have to cover values the engine never handed out. Cost: on a 64-bit host a `string_t` reaches only ±2 GiB around the arena (host-side tests only; the library runs on i686). Evidence: M1, `s4-results.md` 6b-3 |
| D25 | Upstream archive storage and distribution (proposed 2026-12-13 with milestone UA; **approved 2026-12-13 by the owner, with conditions**) | (1) UA is approved. Commit `2323c10` is merged into `stage/s4`. (2) The primary archive lives outside the main repository, in `private/archives/`. (3) UA builds a portable, checksummed archive suitable for an off-machine backup on the owner's NAS. The owner manages that copy. (4) No archival material is uploaded to a cloud service or external repository without approval. (5) After the licence audit, vendored upstream source snapshots may go into a dedicated private reference repository. Source enters the main Rust repository only when a build or test requires it. (6) Release binaries, Git bundles, container images and toolchain archives stay outside the main Git history. (7) Open findings for UA.1 and UA.6: the Metamod-P source revision (or the original binary and closest verified source archived separately, with the uncertainty documented); the exact AMXX revision with every recursive submodule; Debian base images pinned by digest, with package versions and build dependencies kept for offline rebuilds; Metamod-P's GPL version. If GPL-2.0-only is confirmed, nothing from it is translated or included; the equivalent is implemented independently from documented interfaces and behaviour. (8) Archival dependencies, reference-server dependencies and final Rust runtime dependencies stay distinct. (9) UA runs in its own slot and does not interrupt 6b-R |
| D26 | The 6b review and task 6b-R (**decided 2026-12-13, owner**) | (1) The independent review is accepted ("approve with required corrections") and committed unchanged. (2) Task 6b-R comes before 6c (S4 task 6). It covers C1, C2, C3, H1, H2 and H3, implemented and verified. (3) Process-lifetime ownership is approved for memory the real library retains, with one hosting per process across all threads and no extra retention across map transitions. (4) H2's direction is approved: lend the engine context down and reborrow it through nested callbacks. The revised design and invariants are written before the code. Legacy callback machinery stays isolated from the permanent native architecture. Soundness is shown under Stacked and Tree Borrows. (5) D24 is accepted with the review's five modifications. (6) Fetching what i686 Miri and Valgrind need is approved, in disposable, version-pinned containers. (7) P1-P6 become regression tests; M1 and M2 are fixed before any real-client gameplay; M3 and M5 are done in 6b-R; M6 and M7 are fixed with D24 and H2. (8) Nothing is pushed, and nothing is deployed to Cloudflare, without approval |
| D27 | 6b-R and task 6c (**decided 2026-12-13, owner**) | (1) Task 6b-R and its remediation results are accepted. (2) `4be0b05` (`s4/task-6b-r`) is integrated into `stage/s4` by fast-forward, after checking that the untracked copy of the independent review is byte-identical to the committed one; that copy is kept as a backup, not deleted. (3) Task 6c is approved, with the acceptance criteria listed under S4 task 6 (6c). Loading the same map again does not close the distinct-map requirement. (4) The temporary legacy adapter stays separate from the permanent native engine; memory-safety requirements are not weakened for behavioural parity. (5) Same development model; commit without pushing and stop at the 6c review checkpoint. Cloudflare deployment still needs separate approval. (6) Before 6c: recheck VM memory and Windows commit after the host's move to a 16 GB WSL2 allocation, rerun the blocked browser join with the 8,000 MB guard kept, record the results and investigate any 6b/6b-R regression |
| D28 | 6c part 3 and the delta encoders (**decided 2026-12-13, owner**) | (1) The results of task 6c part 3 are accepted. (2) The engine clears the game's custom delta encoders at map load, as the original Xash3D does (`SV_SpawnServer` runs `Delta_Init` again; `docs/s4-results.md` 6c-13). (3) The Rust delta encoders and their verification tools are kept. Enabling them is recorded as a possible networking optimisation **after parity**, to be decided only with bandwidth, prediction and compatibility measurements. (4) The frames that re-encode differently from reconstructed values (16 of 950 in C's capture) are documented and kept as an open investigation. (5) The model-caching and cvar-synchronisation performance regression tests are kept. (6) The intermittent `csrs-capture` proxy test failure is investigated without weakening its assertions. (7) The browser script gets a library mode; the ReGameDLL browser join and its sign-on verification run when the Windows host has the commit to spare, and the 8,000 MB guard is never bypassed. (8) M2 is provisionally accepted and is not marked complete until the browser integration passes. (9) Same development model; commit locally, no push, no deployment |
| D29 | The re-encode explanation, events and room types (**decided 2026-12-13, owner**) | (1) The frame re-encoding explanation and the demonstrated semantic parity are accepted; the raw frame diagnostics and discrepancy tools are kept. (2) The two unexplained client-command cases are a nonblocking investigation (the client's raw wasm view angles if practical); gameplay work does not wait on redundant fields that decode identically. (3) `pfnPlaybackEvent` and `svc_roomtype` are implemented as the C engine behaves, with event precaching, parameters, flags, recipients, transmission and browser-side effects checked against C. (4) Integration reruns cover round expiry and normal completion, restarts and respawns, consecutive rounds, events and room acoustics, and prediction and snapshot consistency across round transitions. (5) The long-session headless browser degradation is measured (process memory, container limits, OOM events, wasm memory, frame rate, server tick timing) and compared with C before any attribution. (6) The 8 GB host safeguard and all verification assertions stay. Local commits only; stop at the M2 review. | 6c part 5 (`docs/s4-results.md` 6c-17) |
| D30 | M2 complete; M3 begins (**decided 2026-12-13, owner**) | (1) M2 is complete at `5a50f66`. (2) The `kill` client command stays. (3) The event, round lifecycle, prediction, networking and safety results of 6c part 5 are accepted; the diagnostic tools and the harness safeguards stay. (4) The Chromium memory investigation is deferred: the findings stay documented, routine short headless sessions use 4000 MB, 8000 MB stays an optional experimental setting; reopened if normal hardware-accelerated browser play degrades the same way or the issue prevents meaningful testing. (5) The spawn command encoding case and the small Valgrind retained-allocation variation stay documented as nonblocking. (6) Task 6c is integrated into `stage/s4` (fast-forward, `5a50f66`). (7) M3 next: `pfnTraceTexture`, weapon firing, combat, damage, hit registration, weapon prediction and multiplayer play, with strict C-reference parity, native Rust architecture, the FFI safety invariants and fail-stop on unsupported engine functions; prepare for interactive manual playtesting with live diagnostics once combat works. Local commits only; stop at the M3 review checkpoint. | M3 (`docs/s4-results.md` 6d) |
| D31 | M3 complete; the remaining S4 work (**decided 2026-12-14, owner**) | (1) M3 is complete at `8e498f8` after the third manual playtest: over 20 minutes and five round transitions with no stop, no disconnection, responsive movement and no noticeable prediction corrections; the restored buy-menu art and menu sounds, knife swings at empty space, HE, flashbang and smoke grenades, the bomb's plant and explosion, and positional audio confirmed. The crates' restoration and defusing with and without a kit were not tested by hand. (2) Radio voices cut short: investigated against the C server (channel, encoding, interruptions, duplicates, assets); nonblocking for M3, an outstanding S4 compatibility issue. (3) Uploading the updated asset manifest and its required assets to the existing private R2 bucket is approved, with integrity and completeness verified and the previous manifest kept for rollback; this does not extend to deploying the Rust server or making the repository public. (4) The M3 work is integrated into `stage/s4`, ancestry verified and commits preserved. (5) The remaining S4 requirements of this plan follow; same model; stop at the S4 completion review before S5. | M3, S4 (`docs/s4-results.md` 6e) |
| D32 | S4 provisionally accepted; bots; the final playtest (**decided 2026-12-15, owner**) | (1) The reported S4 technical exit criteria are provisionally accepted. S4 is not formally closed, and S5 does not begin, until the independent completion review is finished. (2) Uploading the radio-fix manifest `m/20261215T052114Z.json` and its required authorized assets to the existing private R2 bucket is approved, with checksums, availability and rollback verified, and the previous manifest and pointer kept (done, `docs/s4-results.md` 6e-13). (3) The final PT phase 2 manual playtest is prepared, including radio playback, blood effects and session recording (`docs/playtest-pt2.md`). (4) `s4/task-6e` is not integrated into `stage/s4` yet. (5) An audit of the bundled ReGameDLL's zBot, navigation, bot chatter and Condition Zero hostage AI against upstream, and of upstream's `bot_profiles.zip` and `host_improv.zip` against the private assets, with an integration plan that separates server-only from browser resources and uses optional staged delivery (`docs/zbot-audit.md`). The original CSJS reference configuration is preserved, with separate configurations for testing zBot and the improved hostage AI (`configs/`). ReGameDLL bot compatibility joins the remaining S4 work (task 9). Native Rust bot AI, navigation, chatter and the improved hostage AI join the S5 roadmap. Upstream versions and archive checksums are pinned (`refs/upstream/`). No additional resources go to R2 until reviewed and approved. (6) The current commits, reference captures, verification tools and test results are preserved; no pushes, no server deployments. | S4, S5, PT, A0 |
| D33 | S4 task 9 (**decided 2026-12-15, owner**) | (1) The R2 manifest verification, rollback arrangements and the zBot and Condition Zero audit are accepted. (2) Resources from the owner's own Condition Zero installation are preferred where available; the pinned ReGameDLL archives supply missing compatibility files only where permitted. Proprietary files stay out of Git and public packages; provenance, checksums and licensing distinctions are kept. (3) Task 9 proceeds: the C reference configuration unmodified; zBot and the improved hostages validated against C; meshes generated on the reference and pinned; the upstream loader fix preserved for reference; bots, human versus bot, and optional profile delivery tested; FFI safety, deterministic verification and fail-stop kept. (4) No native AI before S5; no bot or hostage files to R2 without separate approval. |
| D34 | Task 9 provisionally accepted; the profile upload reverted; public-release requirements (**decided 2026-12-16, owner**) | (1) Task 9 is provisionally accepted at `4383c87`. S4 is frozen pending the independent review. No integration, no S5, no push, no deployment. (2) The human-versus-bot browser test and the PT phase 2 sign-off stay outstanding; the 8 GB host memory guard is not overridden. (3) The Condition Zero profile was uploaded to R2 and, because access to the store is not authenticated, deleted again: 608 objects and its manifest. The original 4,887 objects and `m/latest.json` were kept. The local copies, the stage, the checksums, the provenance and the profile design are kept. (4) The public-release requirements in section 8 (*Public release: game assets*) apply. (5) No change to the standard R2 assets or the access configuration without separate approval. |
| D35 | The S4 completion review and S4-R (**decided 2026-12-16, owner**) | (1) The independent completion review (`docs/s4-independent-completion-review.md`) and its decision, approve with required corrections, are accepted; the review is committed unchanged in its own commit. (2) Milestone S4-R covers R1-R11 of review section 13, with the review's measurable acceptance criteria as requirements; any proposed departure is reported before it is implemented. (3) S5 is a pure-Rust game verified side by side against ReGameDLL; the playable hybrid server is kept throughout S5. (4) The limited mixed-entity grenade spike is run to verify the review's finding; no C++ object-layout compatibility layer is developed. (5) The native bot-command contract is adopted, with deterministic scheduling and no legacy hooks. (6) The S5 roadmap follows review section 15; S5.6 is the core native Counter-Strike completion milestone, followed by native navigation, bots, chatter and the improved hostage AI, which remain objectives. (7) Navigation-mesh verification protects the exact bytes the legacy library consumes, with no silent fallback to an unverified file. (8) Intentional security and correctness departures from inherited C bugs are explicit; parity does not require reproducing a denial of service. (9) Alongside R1: bounds on network queues, fragment reassembly, incomplete handshakes and closing connections, and local-only listening by default; the remaining network-security requirements (password enforcement, authentication, origin handling, resource-exhaustion protection) are documented as mandatory before exposure to untrusted clients. (10) Valgrind re-run on a real bot session; the full required-input suite separates executed from skipped tests. (11) The `csrs-fs-stdio` exception is accepted with the review's safety corrections. (12) The C reference and existing captures are preserved; tests are not weakened; unexplained discrepancies are not normalized; resource safeguards stay; corrections are committed incrementally; a remediation matrix maps every finding to its implementation, tests and evidence. (13) The PT phase 2 manual sign-off, browser play against bots, radio playback, blood effects and session replay stay outstanding for the owner. (14) No S5 gameplay work, no merge into `stage/s4`, no push, no deployment, no Cloudflare change; stop at the S4-R completion review checkpoint. | S4-R, S5 |
| D36 | S4-R checkpoint decisions; the interactive PT phase 2 session (**decided 2026-12-16, owner**) | (1) P1 (32 clients, the protocol maximum) and P2 (the 10 ms frame bound on the optimized build) are approved. (2) P3 stays outstanding. (3) P4 is provisionally accepted; the direct comparison of moving-target combat against C is not abandoned and stays a requirement of R3. (4) R9 is accepted (the spike's result, the S5 decision, the bot-command contract); R8 stays open. (5) A local interactive multiplayer session is prepared on `s4/r` (`docs/playtest-pt2.md`, `scripts/play-pt2.sh`): de_dust2, 8 bots split evenly with configurable count and difficulty, several people through separate browser profiles, $16,000, a short freeze time, the standard radio and the bot chatter served locally, lag compensation on, no duel placement; recording, live monitoring, hit and round logging in the report, resource monitoring, marks and the offline replay. Normal hardware-accelerated browsers, not headless Chromium; the 8 GB host memory safeguard is kept and now also guards this session. (6) No push, no deployment, no asset upload, no S5. | S4-R, PT |
| D37 | PT phase 2 completed manually; the movement anomaly (**decided 2026-12-16, owner**) | (1) PT phase 2 is recorded as manually completed. All 15 checklist items passed in session `20261216-020626-rust-local`: two people at once, bots, hit registration on moving targets, headshots, blood, radio and chatter, positional audio, 16 rounds, over 20 minutes without a crash, and the offline replay. (2) Outstanding: the intermittent forward teleport or turning speed-up. It is analysed in `docs/pt2-movement-anomaly.md`, and the C and lag-compensation comparison sessions are in `docs/playtest-pt2.md`. (3) Continue the R3 and R8 verification. Prepare the final S4-R remediation report. No merge, push, deployment or S5 work. |
| D38 | S4-R: PT phase 2 sign-off; R3 with simulated latency; R8 tracing (**decided 2026-12-16, owner**) | (1) The PT phase 2 sign-off and the investigation results are accepted. (2) R3 stays open. Configurable network latency in the capture proxy and an interpolation-aware test client are approved. Moving-target combat against C and Rust is required: 0 and 100 ms round trip (50 and 200 ms where practical), lag compensation on and off, at least 50 shots per required case, hit registration, hitgroups and damage compared, exact restoration checks, and a negative control. The difference between one-way delay and round trip is documented. (3) Targeted R8 tracing: the first divergent angle or animation-state update around respawn. (4) The three manual browser comparison sessions are prepared, with lightweight instrumentation and the unmodified client. Turning acceleration and forward displacement are investigated separately, with no attribution to Chromium without comparative evidence. (5) The latency infrastructure is kept for S5 weapon verification and S6 network testing. (6) Smoke coverage for the three Docker-network scripts. No merge, push, deployment or S5 work. Results: `docs/s4r-remediation.md` E17-E19 |
| D39 | S4-R: R3 accepted; R8 option (c) (**decided 2026-12-16, owner**) | (1) R3 is complete. The bit-exact rewind oracle (E12), the statistical moving-target comparisons against C (E17), the negative controls and the exact restoration checks are approved together as the alternative to the original shot-for-shot criterion (P4 approved). The remaining limits (hitgroups inferred from damage, one run per case, no jitter or packet loss) are recorded and carried into S5.3 and S6 as requirements. (2) R8: option (c) first. Test `TCP_NODELAY` on the probe and tell TCP buffering apart from the engines' transmission scheduling; compare C and Rust with equivalent probe settings, with a temporary experimental Rust mode that defers transmission as C does if needed. Measure command arrival and processing, spawn and `fixangle` transitions, blending and hitbox positions, headshot registration and the actual transmission latency, and check the unmodified browser client. Do not add a frame of latency permanently only to match C; prefer immediate transmission if equivalent gameplay correctness is shown. R8 stays open until the results support a decision. (3) Keep the prepared browser diagnostics for the movement anomaly. No merge, push, deployment or S5 work. Results: `docs/s4r-remediation.md` E20 |
| D40 | S4-R: R8 closed; immediate transmission kept (**decided 2026-12-17, owner**) | (1) R8 is closed on E20. Immediate transmission is the permanent Rust engine behaviour, documented as departure D7 with its measured latency benefit and its timing-dependent differences from C. (2) The head-aim comparison uses `TCP_NODELAY`; repeated-run comparisons, the bone-position diagnostics and the timing analysis tools stay. (3) `CSRS_EXPERIMENT_DEFER_SEND` and its implementation are removed; the results and commit history stay. (4) The limited sample sizes are documented; no statistical equivalence is claimed beyond the evidence. (5) The final regression suite runs after the removal. (6) The browser turning and forward-displacement investigations stay separate from R8. (7) The final implementation commit and an outstanding-items inventory are prepared for the targeted review. No merge, push, deployment or S5 work. Results: `docs/s4r-final-report.md` section 5 |
| D41 | S4-R accepted; S4 closed (**decided 2026-12-17, owner**) | (1) The targeted S4-R review (`docs/s4r-independent-review.md`, reviewed `d143759`) is accepted: approve with required corrections. It is committed as written. (2) R1-R11 are closed. R2 closes with its community-map round (P3) recorded as **not performed**; it is carried to S5.5. (3) C1 (`docs/game-interface.md` 17.5 and 18.2 superseded by D35) and C2 (`BUILD-PLAN.md` S5, "Prerequisites and scheduled findings") are made. No further premium review before S5. (4) Scheduled: the S5.1 harness, labelled draws and injected faults; the browser movement-anomaly comparison with C before S5.1 closes; bones and animation, `pow` and `acos`, and the five-fault rewind tests before S5.3; community maps in S5.5; the `csrs-pmove` unsafe split in S5.6; on-demand frame decoding before 32-player tests; N5, N6 and the rest of `docs/network-exposure.md` before untrusted exposure. N7 and N8 come first in S5.1 because later comparisons rely on them. (5) S4 is closed; `s4/r` is fast-forwarded into `stage/s4` with every commit kept. (6) A disk-usage and retention audit (`docs/disk-usage-and-retention-audit.md`) comes before S5. It is analysis only: nothing is deleted, pruned or compacted until the owner approves. No push, deployment, Cloudflare change or S5 work until the owner has reviewed it |
