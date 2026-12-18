# S4 exit criteria: the updated report for independent review (D33)

Branch `s4/task-6e` (local; `stage/s4` is still at `e00b2bc` and is not integrated, as D32 and D33 instruct). S4 is not
closed and S5 is not begun: this report is the input to the independent completion review. Every line names its
evidence. **[verified]** means read in code, ran or measured; **[inferred]** means reasoned and not run. Detail is in
`docs/s4-results.md` (tasks 6c to 6e, and task 9 in its own section), the coverage in `docs/s4-coverage.md`, and the
plan's wording in `BUILD-PLAN.md` (S4).

## 1. The exit criteria

| # | Criterion (`BUILD-PLAN.md`, S4) | Status | Evidence |
|---|---|---|---|
| 1 | The Rust engine (32-bit build) loads the unmodified `cs_server.so`; the client accepts the map CRC | **met** [verified] | M1 (`tests/map_load.rs`, every call and fact against C, both malloc fills); the unmodified browser joins `csrs-server --game library` (6c-12, 6c-15, M3, M4) |
| 2 | Two browser clients over WebSocket buy, shoot each other and finish a round | **met** (M3, accepted D31) [verified] | 6d-7: two unmodified browsers, the duel arranged by the server, rounds finished; the owner's third manual playtest (over 20 minutes, five round transitions) |
| 3 | No prediction errors in 10 minutes (`cl_showerror 1`) | **met** (M4) [verified] | 6e-11: 12 min 22 s of walking, turning and jumping in the unmodified browser, no correction besides the controls |
| 4 | Coverage table of the 159 engine functions | **met**, regenerated for task 9 [verified] | `docs/s4-coverage.md` (`scripts/coverage.py` over 18 slot tables): 108 implemented, 95 called by the suite, 8 stubs and 43 missing (all fail-stop, none called), 0 unsupported or refused calls |
| 5 | *(D20)* `csrs-world` answers every recorded SSE2 world query and every random query bit for bit | **met** [verified] | Task 4: 483,034 movement and game-library queries on five maps, 0 differences |
| 5b | *(D20)* `unsafe` only in `csrs-gamedll` and `csrs-abi` | **met for the S4 crates**, with two notes [verified] | Every crate of the server runtime that `csrs-host` links has `#![forbid(unsafe_code)]`, except `csrs-abi` and `csrs-gamedll` (and `csrs-pmove`, below). Notes: `csrs-pmove` (S2) contains the C-harness `Callbacks` world, which uses `unsafe`; the server links the crate through `csrs-pmove-world` but never uses that module. `csrs-fs-stdio` (6e) is the game's file-system library, loaded by the C game as `filesystem_stdio.so`; it is FFI by nature, as `csrs-gamedll` is |
| 6 | *(D21)* `csrs-engine` depends on `csrs-game` and not on `csrs-abi`; `csrs-game-synth` builds for `wasm32-unknown-unknown` | **met** [verified] | `crates/csrs-engine/Cargo.toml` (no `csrs-abi`); `scripts/wasm-check.sh` |

## 2. The outstanding S4 requirements (owner, 2026-12-13; D31; D32; D33)

| Requirement | Status | Evidence |
|---|---|---|
| Hostages | **done** [verified] | 6e-6: rescue and kill in process, `cs_office` against C over the network. Task 9: the improved hostages in process (9-5) and against C (9-3: alone, and with bots rescuing them) |
| Hostage animation (`Mod_LoadCacheFile` for `hostage.mdl`'s sequence groups) | **not reached** [verified] | Classic hostages never load the external sequence groups (6e-6). The improved hostages' models carry all 67 sequences in the model itself (the `01` files are empty stubs; audit section 8). No session reached the slot. It stays fail-stop |
| Map changes | **done** [verified] | 6e-5: in process with two clients, and over the network against C |
| Bots | **done: task 9** [verified] | Section 3 below |
| The remaining unimplemented slots | **reported** [verified] | `docs/s4-coverage.md`: what reaches each, and every one fail-stop |
| The R2 copy of the staged manifest; the radio voices | **done** [verified] | 6e-2; the radio-fix manifest (6e-13, D32 accepted) |
| Defusing with and without a kit; the crates restored | **done in process** [verified] | 6e-4; `tests/melee.rs`, `tests/objectives.rs` |
| The pistol-pose head aim | **explained in part; the trigger open** | 6e-7, 6e-10: against C, the differences follow the victim's gait state after a respawn, timing-sensitive on both engines. No hitbox difference was found |
| PT phase 2 (manual playtest) | **prepared** (6e-15); **the owner's session pending** | `docs/playtest-pt2.md` |

## 3. Task 9: ReGameDLL's bots and the improved hostages (D32, D33)

*Done when* (`BUILD-PLAN.md`): no fail-stop on the bot paths; the call log's shape is C's; a manual session with bots
passes the PT phase 2 report.

| Requirement (D33) | Status | Evidence |
|---|---|---|
| Resources: the owner's Condition Zero installation where available, otherwise the pinned archives | **done** [verified] | Condition Zero is not installed (both Steam libraries listed). The archives supply the files: all 610 match `refs/upstream/regamedll-extra-members.tsv`. Expected CZ locations are recorded (9-1) |
| Proprietary resources outside Git and public packages; provenance, checksums and licensing distinctions | **done** [verified] | Private profile folders; names and hashes only in the repository; `rules/server-only.txt`; `scripts/hygiene.sh` |
| Preserve the unmodified C reference configuration | **done** [verified] | `configs/README.md` (the reference's SHA-256, unchanged); the profiles are mounted only when asked for by name |
| Validate zBot and the improved hostages against C | **done** [verified] | 9-3: four C sessions, every call in order and depth, and every fact both logs record, equal |
| Meshes generated on the reference, checksums pinned | **done** [verified] | `refs/upstream/nav-meshes.tsv`; C loaded exactly those bytes in every session |
| Preserve the upstream loader fix for reference | **done** [verified] | `refs/upstream/regamedll-extra.lock` `[nav-loader-fix]`; the patch kept privately (licensing note in 9-1) |
| Test navigation, purchasing, combat, radio, bomb objectives, hostage interactions | **done against C** [verified] | `dust2-2`: navigation over 13,019 frames; purchases during play (5 kevlar, an assault suit, an SG 552, an MP5, an AK-47: `CreateNamedEntity` after the first frame); 5 kills; the bomb planted and a defusal begun; radio. `office-bots-1`: bots touching (8) and rescuing (4) hostages, "All_Hostages_Rescued"; purchases (4 kevlar, 3 assault suits, 2 HE grenades, a UMP45, an MP5, an M4A1). In process: `tests/bots.rs` |
| Human versus bot | **over the network: see 9-7**; **in the browser: blocked by the host memory guard** | `e2e/s4/bots-net.sh` (headless players against bots, recorded and replayed). The browser session (`e2e/s4/browser.sh` with the bot profile and the profile manifest) is ready. It was refused three times at start because the host's free commit (6,822, 5,238 and 4,050 MB) was under the 8,000 MB floor; the guard was not overridden |
| Optional asset delivery through the profile manifest | **done locally** [verified] | 9-6: `csrs-assets profile`, `stage --overlay --shared`, `serve --objects`. ~~Nothing uploaded~~ *Corrected (S4-R R11, review M11):* true when written; later the Condition Zero profile was uploaded to R2 and, because access to the store is not authenticated, deleted again (608 objects and its manifest; D34) |
| FFI safety, deterministic verification, fail-stop | **kept** [verified] | The new slots follow section 20 of `docs/game-interface.md`; the bot paths are fail-stop where not implemented; the suite runs under both malloc fills |
| No native AI before S5; no R2 uploads of bot or hostage assets | ~~**kept**~~ **broken, then reverted** | No AI code in Rust; ~~nothing uploaded~~ *Corrected (S4-R R11, review M11):* true when written; later the Condition Zero profile was uploaded to R2 and, because access to the store is not authenticated, deleted again (608 objects and its manifest; D34) |

## 4. Known deviations from C, written down

- **Lag compensation is not implemented.** The engine asks the game whenever C does (9-3, item 2), so the calls match.
  The rewind is missing, and the engine says once per session when C would rewind. With bots alone, C never rewinds. ~~A
  player on a high-latency link would see hits judged without rewind [inferred].~~ *Corrected (S4-R R11, review H3):*
  not only on a high-latency link. C rewinds by the player's latency **plus the interpolation time**
  (`sv_pmove.c:680-875`); with the defaults (`cl_lc 1`, `ex_interp 0.1`, `sv_unlag 1`, and ReGameDLL always allowing it)
  even a player with no latency is rewound about 100 ms, about 25 units for a target at 250 units/s, more than a head
  box. Every human player's shots at moving targets can be judged differently from C [read; the size inferred]. S4-R R3.
  *Update (S4-R R3):* the rewind is implemented (`crates/csrs-engine/src/unlag.rs`), equal to C's own functions bit
  for bit on generated scenes; the live per-shot comparison with C is open (`docs/s4r-remediation.md`, R3 and P4).
- **`atan2f` from the platform.** It matches C on i686 (the same glibc). ~~It is not yet in `csrs-math`, so a wasm build
  would need it ported (`docs/math-functions.md`).~~ *Corrected (S4-R R11, review M4):* not only a wasm build: the native
  x86-64 build differed from the i686 reference too (the review measured about 16% of random inputs). Fixed by S4-R R7:
  the engine calls `csrs_math::atan2f` (`docs/math-functions.md` section 6).
- **The `.nav` loader is the bundled, unhardened one**, inside the reference library the engine hosts. ~~Only the pinned
  meshes are loaded.~~ *Corrected by S4-R R6 (2026-12-16; review M2): when this was written, nothing enforced the pins;
  any `maps/<map>.nav` was lent to the library. Since R6 the adapter checks the path, size and SHA-256 of the exact
  bytes it is about to lend against `refs/upstream/nav-meshes.tsv`, and refuses anything else before the library
  sees it (the library reads it as missing), unless the operator passes `--allow-unpinned-nav`
  (`csrs-gamedll/src/navpin.rs`; `docs/s4r-remediation.md` R6).* S5's native loader takes upstream's checks.
- Older deviations stay as recorded in `docs/s4-results.md`. These are the partial slots, each logged
  (`docs/s4-coverage.md`), and the portal-camera merge of `SV_CheckClientPVS` (6c).

## 5. Checks run for this report

Listed in `docs/s4-results.md` 9-8.

## 6. The browser session with bots, when the host has the memory

The host memory guard refused it three times (section 3). When the host's free commit is over 8,000 MB:

```sh
cd ~/code/csjs-rs
GAME_DATA=~/code/csjs/website/public/game-data VALVE_ZIP=~/code/csjs/website/public/valve.zip \
STAGE=$PWD/csrs-a0-stage-zbot ASSET_OBJECTS=$PWD/csrs-a0-stage GAME=library GAME_DIR=private/s9/game-zbot \
SERVER_CONSOLE="bot_join_after_player 0;bot_difficulty 1;bot_chatter normal;bot_add_t;bot_add_t" \
RECORD=1 METRICS=1 QUERY_EXTRA="audio=1" DEADLINE=200 \
ACTIONS="wait:4 shot:joined shot:team-menu key:Digit2 wait:2 shot:class-menu key:Digit1 wait:3 shot:spawned con:+forward wait:5 con:-forward shot:walked con:+attack wait:1 con:-attack wait:25 shot:t40 wait:30 shot:t70 wait:30 shot:t100 mark:done" \
e2e/s4/browser.sh s9-bots1
```

What to read afterwards: `assets.log` (the chatter objects fetched from the profile stage), `server.log` (the bots and
the player in the game log), `replay.json` (0 differing steps), S3's three verifiers, and the screenshots.
The owner's manual session with bots (the task's *done when*) uses the PT phase 2 runbook (`docs/playtest-pt2.md`)
with the profile: `SERVER=rust PLAY_GAME_DIR=private/s9/game-zbot STAGE=$PWD/csrs-a0-stage-zbot
ASSET_OBJECTS=$PWD/csrs-a0-stage scripts/play-local.sh local`, then `scripts/play-console.sh "bot_join_after_player 0"`
and `scripts/play-console.sh "bot_add_t"` (or `bot_add_ct`). The new options were checked with `bash -n` only.

## 7. Not done here, by instruction

No integration into `stage/s4`; no push; no deployment; no upload; S4 not closed; S5 not begun.
