# S1 results: a Rust game library, the unmodified client joins and walks

Status: **closed** (2026-12-08, D18). The exit criteria were measured in session 11 and the owner accepted them with
the two limits reported below:
- the map change is checked for about 10 seconds only (headless testing limit);
- "no rubber-banding" is **measured prediction consistency** (0 corrections logged by the client), **not a visual
  confirmation**: nobody watched the sessions.

S2's open criterion 3 is met in the same sense, as a measurement (S2 is closed too).

Claim tags: **verified** (read in code, ran, measured), **inherited**, **inferred**.

## What was built

- `crates/csrs-abi` (D1, own ABI crate). `#[repr(C)]` types and the three function tables, with generated compile-time
  size and offset assertions for i386 and wasm32: 711 assertions from clang record-layout dumps of the engine headers,
  and 51 constants checked against the headers by a C compiler (`crates/csrs-abi/layout/run.sh`). `csrs-pmove`'s
  `playermove_t` family moved into it, and `csrs-pmove` re-exports it. The crate has no `unsafe` code. [verified]
- `crates/csrs-game-thin`: the game library (`cdylib`, i686): 2,238 lines including tests.
  - Exports `GiveFnptrsToDll`, `GetEntityAPI`, `GetEntityAPI2` and `Server_GetPhysicsInterface`; all 50 `DLL_FUNCTIONS`
    slots are filled.
  - `unsafe` code is confined to `lib.rs` (the exports) and `engine.rs` (every engine call and every access to engine
    memory). `game.rs`, `msg.rs`, `net.rs` and `movement.rs` are safe Rust.
  - Movement is `csrs-pmove` (S2), called with the engine's own callbacks.
- Tools:
  - `scripts/build-game-thin.sh`: i686 tests and build.
  - `e2e/s1/run.sh`: a live session with either library.
  - `e2e/s1/golden-check.py`: compares the HUD messages of two spy recordings.
  - `e2e/s1/pm-segments.py`: movement per map from the spy's `pmove.bin`.
  - The A0 browser driver gained a prediction recorder (`PREDICTION=1`), screenshots, two-key holds, and debug verbs.

## Exit criteria

| Criterion | Result | Evidence |
|---|---|---|
| Unmodified engine with `-dll` the Rust library; the browser client joins `de_dust2`, spawns, walks, jumps, ducks | **Met** [verified] | Playable 7 s after page load in every run. Spy runs: on map 1, 3,545 units walked, 3 jumps, 155 ducked calls; the spy's coverage tags show `jump` 3, `jump:ducked` 1, `duck:held` 180, `path:air` 174 |
| HUD shows health; `status` lists the player | **Met** [verified] | Screenshots show health 100 and the radar. `status` lists `player` in every final run's server log |
| 5 minutes with `cl_showerror 1` near zero; corrections recorded; compared with ReGameDLL | **Met** [verified]: 0 corrections in 300 s, as in the ReGameDLL session | See "Prediction corrections" below |
| The eight golden HUD messages byte-identical, differences listed | **Met, with 2 contextual differences** [verified] | See "Golden messages": 6 messages identical in every occurrence; `TeamInfo` and `ScoreInfo` differ at HUD initialisation, because the join flow differs |
| "Client copes without the game delta encoders: yes/no" | **Yes** [verified] | See "Delta encoders" |
| S2 criterion 3: the same walk shows no rubber-banding with `csrs-pmove` in the server | **Met as a measurement** [verified]: 0 prediction errors and 0 teleports in 18,043 client frames of movement. **Not visually confirmed** (headless, unwatched) | Same session |

## Prediction corrections (task 7, task 9)

**How they are read.** With `cl_showerror 1` and `developer 1`, the client writes each correction to one of four
on-screen notify slots, not to its console (`engine/client/dll_int/cl_pmove.c:195-235`). Lines go to slots 10-13 in turn:
- "prediction error" for 0.5 to 64 units;
- "player teleported" above 64 units.

The recorder in `e2e/a0/drive.mjs` works without changing the client:
- it captures the wasm memory as the page instantiates it;
- it finds the slots after the first line, using an incremental scan of at most 13 ms per tick;
- it polls them every 10 ms and records each new line (a slot whose expiry time changed).

`burst4` counts polls with four new lines at once, when lines could have been overwritten. It was 0 in every run.

**Positive control, in every run [verified].** Before moving, the server lifts the player by 10 and then 100 units with
the engine's own entity tools (`ent_fire 1 moveup`, `sv_client.c:2710-2726`, enabled by `sv_enttools_enable 1`). The
client must report these as corrections, and it did in every run: one prediction error of 6 to 9.4 units and one teleport
(shown on two lines). Without this control, a count of zero could also mean the recorder was blind.

**Final runs** (one client, de_dust2, `fps_max 60`, the same scripted input for both libraries: ten 30-second cycles of
running, run-jumps, turns, duck-walking, strafing, standing jumps and duck-jumps):

| Segment | Rust library (`rust-final`) | ReGameDLL (`c-full`) |
|---|---|---|
| Join, settings | 651 frames: 0 errors, 0 teleports | 729 frames: 0, 0 |
| Control (10 and 100 units) | 1 error (9.0 units), 1 teleport (97.2) | 1 error (9.4), 1 teleport (98.0) |
| **Movement, 300 s** | **18,043 frames: 0 errors, 0 teleports** | **17,056 frames: 0 errors**, 1 teleport (366 units at 289.6 s) |
| After the level change | 251 frames: 1 teleport (the respawn, 2,506 units), 0 errors; then the browser was killed (see below) | 2,703 frames in the team menu: 9 teleports, each shown on two lines (spectator camera), 0 errors; then 424 frames of movement: 0, 0 |

- The ReGameDLL teleport during movement is a respawn [inferred]: ReGameDLL ends the 5-minute round and respawns the
  player. The Rust library has no rounds.
- Visible rubber-banding was **not judged by eye**: the session is headless and nobody watched it. With no correction
  above 0.5 units in 300 s, the client never smoothed or snapped the view, because it smooths only above 0.25 units and
  then only when a correction is logged [inferred from `cl_pmove.c:210-233`]. The screenshots show nothing unusual.
- Library builds:
  - `rust-final` ran build `a2406bb4…`, which differs from the committed build (`9874c7e6…`) only in how WeaponList's
    -1 bytes are passed to `pfnWriteByte` (the same bytes on the wire).
  - `rust-spy-final2` ran the committed build. Its movement segment was 1 cycle: 1,810 frames with 0 errors and 0 teleports.

## Golden messages (task 4)

`e2e/s1/golden-check.py e2e/s1/out/rust-spy-final2/spy e2e/s1/out/c-spy/spy private/s05/session4/spy private/s05/session5/spy`
(both libraries recorded through the spy; references: this session's one-player ReGameDLL run, and the two-player S0.5
sessions 4 and 5). Payloads are compared as the bytes the engine writes.

| Message | id (Rust / ref) | size | distinct Rust payloads | exact | same shape | mismatch | result |
|---|---|---|---:|---:|---:|---:|---|
| ResetHUD | 75 / 75 | 0 | 1 | 1 | 0 | 0 | pass |
| InitHUD | 76 / 76 | 0 | 1 | 1 | 0 | 0 | pass |
| Health | 66 / 66 | 1 | 1 | 1 | 0 | 0 | pass |
| CurWeapon | 62 / 62 | 3 | 1 | 1 | 0 | 0 | pass |
| WeaponList | 74 / 74 | -1 | 29 | 29 | 0 | 0 | pass: signon list identical, in order (by weapon id) |
| SetFOV | 91 / 91 | 1 | 1 | 1 | 0 | 0 | pass |
| TeamInfo | 82 / 82 | -1 | 3 | 2 | 1 | 0 | pass |
| ScoreInfo | 81 / 81 | 9 | 3 | 2 | 1 | 0 | pass |

All 84 user messages are registered in ReGameDLL's order, so every id is the reference id.

How to read the table: the check classes each **distinct** payload the Rust library sent (destination plus arguments).
"Exact" means the same destination and bytes also occur in a reference recording, "same shape" means the same field
layout with other values, "mismatch" means a different layout. "Pass" means no mismatch and every difference explained.
It does **not** mean that every occurrence is byte-identical.

- **Byte-identical in every occurrence** [verified]: `ResetHUD`, `InitHUD`, `Health`, `CurWeapon`, `WeaponList` (the
  29-entry signon list, in order) and `SetFOV`.
- **Contextual differences** [verified, 2026-12-08 from the two spy recordings]: `TeamInfo` and `ScoreInfo`. Each was
  sent 6 times by the Rust library (3 distinct payloads, once per map). 4 occurrences match a reference payload with the
  same destination. The other 2 are the `MSG_ONE` sent when the newcomer's HUD is initialised:

  | Message | Rust, at HUD init (ONE) | ReGameDLL, at HUD init (ONE) | Why |
  |---|---|---|---|
  | `TeamInfo` | `[1, "CT"]` | `[1, "UNASSIGNED"]` | the Rust library puts every player on CT at connect. In ReGameDLL the newcomer is unassigned until it picks a team in the menu |
  | `ScoreInfo` | `[1, 0, 0, 0, 2]` (team 2 = CT) | `[1, 0, 0, 0, 0]` | same cause: the team field |

  ReGameDLL sends the same `CT` / team-2 bytes too, but later and to ALL, after the team pick. The differences follow
  from the S1 scope (no team menu, D17). They are not encoding errors, and they go away when team selection is ported
  (S5).

Fixed during the session:
- The signon WeaponList is sent in weapon-id order: S0.5's table was alphabetical, the recording is by id.
- "No ammo" is passed as -1 instead of 255. The wire bytes were already equal.

## Delta encoders (task 5)

**The client copes without them: yes** [verified].
- `RegisterEncoders` registers nothing, and no run logged an error on either side.
- When `delta.lst` names a game encoder (`Entity_Encode`, `Player_Encode`, `Custom_Encode`) that was never registered,
  the engine marks every field active and sends whatever changed (`engine/common/net_encode.c:493-503`). That is a
  superset of what the encoders allow.
- Cost: possibly more bytes per entity update [inferred; not measured]. The ReGameDLL encoders exist to drop fields.

## Map change and the lifetime of state (task 6)

Two kinds of evidence. The end of the browser session is a harness limit, described further down.
- **Live** [verified], `rust-spy-final2`:
  - after `changelevel de_dust2` the client reconnects and is respawned (signon took 0.88-0.93 s in the runs that logged the full client console);
  - in the 10 s before its browser is killed it walks 676 units and jumps once: 488 `PM_Move` calls on map 2;
  - `map ready` lines show the second map loading the same 38 entities and 20 spawn points;
  - no panic or refused call appears.
- **Replay across the level change** [verified], `target/s1/replay/`:
  - the Rust session's recording (map 1 and map 2, 3,472 calls) replays exactly through the SSE2 C library: 3,472 of
    3,472 calls, every query at the same ordinal. That includes the hidden counters (stuck-check times, the wading step
    counter), which carry over the level change in both;
  - the ReGameDLL session's recording (`c-spy`, x87 library, 5,918 calls over two maps) gives identical per-call reports
    through the Rust library and through the SSE2 C library (`cmp` of the two reports). Its one logic difference
    (seq 1850, query 3) is the known x87 duck-completion signature (`docs/pmove-format.md`).
- **`PM_Init` runs once per process** [verified]: each recording has one `PM_Init`, and the engine does not call it again
  at a level change. The movement state is therefore built once and lives for the process, which matches the C statics.
  Per-player state (`Game::players`) is reset at `ServerActivate`, `ClientConnect` and `ClientDisconnect`.

**Harness limit: the browser after a level change** [verified].
- In every run with a level change, Rust and C alike, the headless browser stops producing frames 12-30 s after the
  change. The kernel's cgroup out-of-memory killer then stops `chrome-headless`: `journalctl -k` shows `Memory cgroup out
  of memory: Killed process ... (chrome-headless)`, with 1.9-2.3 GB anonymous memory.
- It also happened with a 7 GB cap, and with ReGameDLL when the player joined right after the change (`mapchange-c1`).
- The wasm heap stays at 256 MB. The growth is in the browser, as in `docs/headless-browser-memory.md`.
- It is not caused by the game library: it happens with ReGameDLL too. The ReGameDLL session with the full 45-second
  wait survived only because the player sat in the team menu.
- A longer map-change test needs a fix in the client or the headless setup, which is outside S1's scope.

## Server configuration through `GameInputs` (task 6)

- `GameInputs` is built for every `PM_Move` from the registered cvars, read live [verified]: `mp_flymove_method`,
  `mp_unduck_method`, `mp_freezetime_duck`, `mp_freezetime_jump`, `mp_jump_height`, `sv_autobunnyhopping` and
  `sv_enablebunnyhopping`, with ReGameDLL's defaults and flags.
- Player fields are a fresh player's: movement version 0.0.0, no per-player overrides. S1 has no freeze period.
- **Stamina** [verified]: `mp_stamina_restore_rate` above 0 is reset to 0 with an error message, at `GameInit`, at
  `ServerActivate` and once a second in `StartFrame`. `PM_Move` is always passed 0, so the unported `powf` path is never reached.
- **Engine movement cvars (found by this comparison)** [verified]:
  - ReGameDLL sets `sv_gravity 800`, `sv_maxspeed 900` and `sv_stepsize 18` at world spawn (`dlls/world.cpp:283-285`);
  - it holds `sv_accelerate 5`, `sv_friction 4` and `sv_stopspeed 75` at every round start and once a second
    (`dlls/multiplay_gamerules.cpp:1697-1700`, `:2566-2580`).
  - The first Rust runs had the engine defaults instead: `sv_accelerate 10`, `sv_stopspeed 100` and `sv_maxspeed 320`.
    Prediction was still clean, because the client takes its movevars from the server, but walking accelerated twice as
    fast as on the reference server (top speed 291 against 250).
  - The library now does the same as ReGameDLL. The recorded `movevars_t` equal the ReGameDLL server's in all 16 float
    fields, on both maps.

## Robustness at the C ABI (task 8)

Every `extern "C"` function was reviewed against the risks below [verified, by reading and unit tests]:

| Risk | Handling |
|---|---|
| Panic unwinding into C | Every entry point runs its body in `catch_unwind` (`guard` in `lib.rs`). A panic is reported once on the console and the entry returns a neutral value (0, -1, nothing). `GiveFnptrsToDll` and `Sys_Error` catch on their own. The release profile unwinds, so `catch_unwind` is effective |
| Re-entrant call (the engine calling back in while the library holds its state) | Game state and movement state use `try_lock`. A re-entrant call gets the neutral value instead of a deadlock |
| Null or foreign edict pointers | `Engine::edict` checks: non-null, on an `edict_t` boundary, below `maxEntities`. The index is computed in the library from the world edict's address, because `pfnIndexOfEdict` raises `Host_Error` (ends the map) for a pointer outside the array (`sv_game.c:3365-3373`). This covers `aiment` and `owner` read from entity fields |
| Player index out of range | `Game::player_mut` accepts 1..=`maxClients` (at most 32) only |
| Counts and indices in `playermove_t` | `movement::validate`: `player_index` 0..32, `numphysent` 1..600, `nummoveent` 0..64, `numvisent` and `numtouch` 0..600, `onground` -1..`numphysent`, `movevars` non-null. A bad struct is skipped and reported once per kind (unit-tested at every bound) |
| Strings from the engine or the network | Copied out at once with a 4 KiB cap and lossy UTF-8. Never used as a format string: `pfnAlertMessage` always gets `"%s"`. An interior NUL truncates |
| Strings handed to the engine that it keeps | `precache_*`, `set_model` and `reg_user_msg` take `&'static CStr` only; map brush models use the engine's own pooled string |
| Network-derived input | Client commands, user info and the connectionless packet are ignored in S1. `usercmd_t` reaches only the movement code, through the validated `playermove_t`. Entity-lump numbers parse to 0 on junk and reject NaN and infinities (unit-tested) |
| Registered cvars | Leaked `Box<cvar_t>`: the engine keeps the pointer for the life of the process |

Clippy (added after the review, D18): `scripts/clippy.sh` is clean with `-D warnings` on every workspace crate, for
the host and for i686. The fixes were idiomatic rewrites, and `VisSet` now types the engine's visibility-set pointer.
Each `#[allow]` carries its reason (C signatures mirrored as they are, upstream Arm idioms, opaque engine handles).
Unit tests, `test-pmove.sh`, `test-math.sh` and the S2 parity run are unchanged after the fixes [verified].

## Known differences from ReGameDLL (S1 scope, by design or deferred)

- No weapons, money, rounds, teams beyond CT, team or class menus, death, or other game rules (D17 scope). Players join
  as CT with the `gign` model at the next free `info_player_start`.
- Map entities: only brush `func_*` entities are kept (static and solid; doors don't open), plus `func_ladder` and
  `func_illusionary`: 38 of the 100 non-world entities on de_dust2. Spawn points are recorded and then freed, as are the
  other 62. Triggers, buy zones, lights and `light_environment` are dropped, so
  the sky colour and vector in `movevars_t` stay 0. The ReGameDLL server sends 197 197 129 [verified], which affects model
  lighting only.
- `AddToFullPack` has no PVS cache, group masks or player occlusion. `UpdateClientData` has no weapon state.
  `GetWeaponData` sends none.
- The light styles and `sv_zmax` (`MaxRange`) are set as in `world.cpp`.

## Run index (outputs gitignored, `e2e/s1/out/`)

| Run | Library | What |
|---|---|---|
| `rust-final` | Rust (`a2406bb4…`) | 10 cycles, 5 min, then the level change |
| `rust-spy-final2` | Rust (`9874c7e6…`, committed) | Spy, 1 cycle, level change: golden messages, map 2 movement, replay |
| `c-full` | ReGameDLL (image, `32da0f80…`) | 10 cycles, then the level change and 45 s in the menu |
| `c-spy`, `c-spy-quick` | ReGameDLL | Spy references: messages, movevars, replay |
| `smoke*`, `mapchange-*`, `rust-full`, `rust-spy*` | Rust, earlier builds | Bring-up and the map-change investigation (memory, frames, call stacks, browser log) |
