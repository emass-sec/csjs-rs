# Movement coverage (S0.5)

Status: **measured** 2026-12-07 from the recordings named below. Tags are **inferred** from recorded state and queries by the
rules in `crates/csrs-spy/src/coverage.rs`, which follow ReGameDLL `pm_shared/pm_shared.cpp:3130-3378` (`PM_PlayerMove`). Callback
counts are exact (counted in the stream). Line numbers below are in `pm_shared.cpp` unless a file is named.

The question: which movement behaviours, `playermove_t` callbacks and `PM_PlayerMove` code paths do the S0.5 recordings exercise,
and which do they not. Answer in short: every top-level dispatch branch except the water jump, the dead player, train driving (`FL_ONTRAIN`) and the
`NONE`/`TOSS`/`BOUNCE` movetypes; 19 of the 20 callbacks ReGameDLL's movement code references (the 20th is unreachable); 0 of the 10 it does not reference.

## How the targeted sessions work

Long browser sessions are not used: they are slow, they cannot place a player on a ladder or in deep water, and the browsers run
out of memory after firing (`docs/headless-browser-memory.md`, a separate defect that does not block this work). Instead the spy
has a **director** (`crates/csrs-spy/src/director.rs`, engine side `ffi_director.rs`), active only when `CSRS_SPY_SCENARIO` names a
scenario file:

- **Players.** Fake players are created with the engine's `pfnCreateFakeClient`, then join through the game's normal path:
  `ClientConnect`, `ClientPutInServer`, then the `jointeam` and `joinclass` client commands half a second later, as a client sends
  them from the menus (the game's joining state machine, `CBasePlayer::JoiningThink` in `dlls/player.cpp`, must leave its first
  state first; verified: sending them at once left the player a spectator). The director answers the game's `Cmd_Argv`/`Cmd_Args`/
  `Cmd_Argc` for those commands; the spy's `ClientCommand` wrapper records them like any other.
- **Input.** Each server frame, from `StartFrame`, the director calls the engine's `pfnRunPlayerMove` for each player, exactly as
  ReGameDLL's own bots do (`game_shared/bot/bot.cpp`, `CBot::ExecuteCommand`). That runs `SV_RunCmd`, the same function the
  engine runs for a network client's command (verified, Xash `engine/server/sv_game.c:3795-3820`), so the movement code cannot tell
  the difference. Commands are 10 ms long, several per server frame when the server runs slower (this dedicated server ran at about
  24 frames per second in the container), as a 100 fps client sends them. Movement buttons (`IN_FORWARD` and so on) are set from the
  move values as a client does: the ladder code reads only the buttons (`PM_LadderMove`, :2276-2292; verified: without them the
  player stayed at the foot of the ladder).
- **Placement and events.** `tp` moves a player with `pfnSetOrigin` (velocity zeroed) to its spawn, a position, a point relative
  to another player, under the ceiling above it, or next to / on top of / inside a brush entity found by class or `targetname`
  (`TraceHull` with the standing hull rejects blocked spots unless an overlap is intended). `push` sets the velocity once (like a
  blast). `base` holds a base velocity with `FL_BASEVELOCITY`, which is what a conveyor or `trigger_push` does (Xash
  `sv_phys.c:170-172`; without the flag the engine folds it into the velocity before the move, `sv_pmove.c:505-509`). `use` calls
  the game's `Use` on an entity (doors, elevators). `cmd kill` calls the game's `ClientKill`, as the engine's `kill` command does.
  These change the state **between** calls, as game events do; the movement code then runs unmodified, and the recording shows the
  changed state in the call's state before.
- **Segments.** `mark` writes a label into the v2 stream (chunk `MARK`, `docs/pmove-format.md`), so coverage can be reported per
  scenario step.
- **Why not ReGameDLL's bots** (checked first): on a dedicated server the bot commands are registered only if `bot_enable` is
  set before the first map (`dlls/util.cpp:1681-1688`, `dlls/bot/cs_bot_manager.cpp:262-275`); there are no `.nav` files or bot
  profile in the game data, so bots would first spend minutes generating navigation (`dlls/bot/cs_bot_init.cpp:337-352`); and they
  cannot be steered onto a ladder or into water.

Run one session with `e2e/s05/scenario.sh e2e/s05/scenarios/<name>.scn <map> <name>` (no browser, no network, about a minute of game time or less;
output in `e2e/s05/out/<name>/`, gitignored). Report with `spy-report <out dir> --coverage-only [--coverage-tsv <file>]`.

## Sessions

| Id | Map | Scenario | Players | `PM_Move` calls | Stream (v2) | Validation |
|---|---|---|---:|---:|---:|---|
| run 5 | `de_dust2` | browser clients, `e2e/s05/run.sh` (walk, buy, jump, duck, shoot, three rounds) | 2 | 12,427 | 45 MB | valid, v1 = v2 in every call (`docs/s05-results.md`) |
| C1 | `de_dust2` | `basics.scn`: walk, turn, duck-walk, jumps, bunny hop, air strafe, crouch jump, fall, players colliding, standing on a player, stuck in a player, stuck in the floor, jump speed cap, velocity above the maximum and NaN, base velocity, death | 2 | 12,036 | 45 MB | valid; v1 = v2 in all 12,036; 42,299 trace entity indices valid |
| C2 | `de_nuke` | `ladders.scn`: the four ladders, up, down, sideways, ducking, jumping off | 1 | 2,118 | 32 MB | valid; v1 = v2 in all 2,118; 7,576 indices valid |
| C3 | `as_oilrig` | `oilrig.scn`: drop into deep water, swim under and at the surface, riding the elevator, a ladder over water, a fall | 1 | 3,170 | 24 MB | valid; v1 = v2 in all 3,170; 12,983 indices valid |
| C4 | `de_aztec` | `shallow-water.scn`: entering shallow water, wading, stuck in the riverbed | 1 | 3,919 | 38 MB | valid; v1 = v2 in all 3,919; 27,340 indices valid |

"Valid": `pmq::validate` (calls bracketed, sequence numbers consecutive, query ordinals 0..n, nesting only for the filter
callback). "v1 = v2": the state before, command and state after in format v2 equal the independently written v1 record of the same
call, byte for byte. Each C session is one server process from map load, so the stream also has its `PM_Init` call. Recordings
stay private (`e2e/s05/out/`, gitignored): they hold game data such as texture names.

## Matrix: code paths and behaviours (calls per session)

`path:*` tags are exclusive (one per call, in dispatch order); the others can occur together. `-` means none.

| tag | run 5 | C1 | C2 | C3 | C4 |
|---|---:|---:|---:|---:|---:|
| `calls` | 12427 | 12036 | 2118 | 3170 | 3919 |
| `path:spectator` | 85 | 628 | - | - | - |
| `path:stuck-return` | - | 1085 | - | - | 195 |
| `path:noclip` | 555 | 100 | 50 | 50 | 50 |
| `path:ladder` | - | - | 1033 | 111 | - |
| `path:waterjump` | - | - | - | - | - |
| `path:swim` | - | - | - | 1259 | - |
| `path:walk` | 11640 | 8459 | 702 | 1286 | 3573 |
| `path:air` | 147 | 1764 | 333 | 464 | 101 |
| `path:dead` | - | - | - | - | - |
| `path:other` | - | - | - | - | - |
| `stuck:detected` | - | 1088 | - | - | 195 |
| `stuck:touch` | - | 158 | - | - | 28 |
| `stuck:time` | - | 1088 | - | - | 195 |
| `stuck:too-soon` | - | 930 | - | - | 167 |
| `stuck:freed` | - | 3 | - | - | - |
| `stuck:player-search` | - | 1 | - | - | - |
| `stuck:nudged` | - | 1 | - | - | - |
| `jump` | 2 | 22 | - | - | - |
| `jump:chained` | - | 13 | - | - | - |
| `jump:speed-capped` | - | 2 | - | - | - |
| `jump:ducked` | - | 1 | - | - | - |
| `jump:ladder-off` | - | - | 1 | - | - |
| `duck:held` | 125 | 486 | 100 | 95 | - |
| `duck:in-progress` | 28 | 123 | 41 | - | - |
| `duck:full` | 97 | 370 | 59 | 95 | - |
| `duck:unduck` | 2 | 4 | 1 | 1 | - |
| `duck:in-air` | - | 119 | - | 95 | - |
| `air:strafe` | - | 355 | - | - | - |
| `air:gain` | 9 | 647 | 3 | 95 | 2 |
| `land` | 28 | 38 | 12 | 4 | 5 |
| `fall:punch` | 1 | 9 | 3 | 2 | - |
| `fall:hard` | - | - | 1 | - | - |
| `step:up` | 136 | 34 | - | - | 103 |
| `step:stairs` | 1 | 1 | - | - | 1 |
| `slope:ramp` | 2991 | 109 | - | - | 1623 |
| `slope:steep` | - | 369 | - | - | - |
| `water:enter` | - | - | - | 2 | 6 |
| `water:under` | - | - | - | 808 | - |
| `water:jump-check` | - | - | - | 434 | - |
| `basevelocity` | - | 341 | - | - | - |
| `ontrain` | - | - | - | - | - |
| `ground:pusher` | - | - | 1 | 680 | - |
| `ground:player` | - | 342 | - | - | - |
| `ground:entity` | - | - | - | - | - |
| `velocity:clamped` | - | 1 | - | - | - |
| `hit:player` | - | 744 | - | - | - |
| `hit:entity` | - | - | 2 | 680 | 73 |
| `touch` | 2025 | 1880 | 511 | 1183 | 1743 |
| `moveents` | - | - | 1779 | 329 | - |
| `usehull:ducked` | 97 | 370 | 59 | 95 | - |
| `sound:step` | 86 | 34 | 9 | 6 | 21 |
| `sound:ladder` | - | - | 8 | 3 | - |
| `sound:water` | - | - | - | 4 | 19 |
| `sound:other` | - | - | - | - | - |
| `velocity:nan` | - | 1 | - | - | - |

Rules, in short (full text in `spy-report --coverage-only` and `coverage.rs`): `path:*` follows the dispatch at :3136-3378;
the ground state is read from `PM_CategorizePosition`'s own trace 2 units down, because the engine sets `onground` to -1 before every
multiplayer call (Xash `sv_pmove.c:549`); `jump:speed-capped` compares with the clamped `maxspeed` after the call, because the value
before is the engine's `sv_maxspeed` (900) until `PM_CheckParameters` clamps it (both verified in the recordings).

## Callbacks (queries per session)

| callback | run 5 | C1 | C2 | C3 | C4 |
|---|---:|---:|---:|---:|---:|
| `COM_FreeFile` | 1 | 1 | 1 | 1 | 1 |
| `COM_LoadFile` | 1 | 1 | 1 | 1 | 1 |
| `Con_DPrintf` | - | 1 | - | - | - |
| `Con_Printf` | - | 1 | - | - | - |
| `PM_GetModelBounds` | - | - | 1034 | 111 | - |
| `PM_GetModelType` | - | - | 1779 | 329 | - |
| `PM_HullForBsp` | - | - | 1779 | 329 | - |
| `PM_HullPointContents` | - | - | 1779 | 329 | - |
| `PM_Info_ValueForKey` | 2 | 22 | - | - | - |
| `PM_PlaySound` | 86 | 35 | 17 | 13 | 40 |
| `PM_PlayerTrace` | 41506 | 30874 | 5508 | 9863 | 23471 |
| `PM_PointContents` | 23750 | 20499 | 5184 | 12002 | 11673 |
| `PM_StuckTouch` | - | 158 | - | - | 28 |
| `PM_TestPlayerPosition` | 11790 | 11623 | 2069 | 3120 | 3897 |
| `PM_TraceModel` | - | - | 1034 | 111 | - |
| `PM_TraceTexture` | 88 | 52 | 17 | 9 | 37 |
| `RandomLong` | 86 | 35 | 17 | 13 | 44 |
| `Sys_FloatTime` | - | 1088 | - | - | 195 |
| `memfgets` | 788 | 788 | 788 | 788 | 788 |

Of the 30 callbacks in `playermove_t`:
- **20 are referenced** by ReGameDLL's movement code (`grep pmove->` over `pm_shared/*.cpp`; list in `coverage.rs`,
  `REFERENCED_BY_REGAMEDLL`). **19 were called** in at least one session. `PM_Particle` is the 20th: its only callers are the debug
  drawing functions in `pm_debug.cpp`, and their only call site is commented out (:3148), so it is unreachable in this build
  (verified by reading).
- **10 are never referenced** by this movement code, so no session with this game library can exercise them: `Con_NPrintf`,
  `PM_TruePointContents`, `PM_TraceLine`, `RandomFloat`, `COM_FileSize`, `PM_PlaybackEventFull`, `PM_PlayerTraceEx`,
  `PM_TestPlayerPositionEx`, `PM_TraceLineEx`, `PM_TraceSurface` (and so the filter callback, id 31, never runs). The recorder still
  hooks them; a Rust world interface needs them only for other game libraries or the client.
- File access (`COM_LoadFile`, `memfgets`, `COM_FreeFile`) happens once per process, in `PM_Init` (`materials.txt`).

## Confirmed and assumed coverage

- **Confirmed by queries**: the branch makes a callback that nothing else makes, and the stream has it. Stuck handling
  (`Sys_FloatTime`, `PM_StuckTouch`, the player grid search's many `PM_TestPlayerPosition` queries), ladders (`PM_GetModelType`,
  `PM_HullForBsp`, `PM_HullPointContents`, `PM_TraceModel`, `PM_GetModelBounds`), velocity clamping (`Con_DPrintf`), NaN repair
  (`Con_Printf`), jumps (`PM_Info_ValueForKey`, :2755, asked once per jump that leaves the ground: its counts equal the `jump` tag's in every session, 2 in run 5 and 22 in C1, which also checks the jump rule), footsteps by surface (`PM_PlaySound` sample names: concrete,
  metal, duct, grate, ladder, wade), skipped wading steps (a step roll with no sound).
- **Confirmed by state**: the branch is the only one that produces the recorded change. `path:ladder` (movetype `FLY` after the
  call, set only by `PM_LadderMove`, :2234), `path:swim`, `path:spectator`, `path:noclip`, `path:walk`/`path:air`, jumps, landings,
  ducking states, ramps and steep slopes (ground plane normal), water levels, ground entity type (player, pusher), base velocity.
- **Assumed**: helpers that run inside a confirmed branch but leave no separate trace, and whose inner branches are not checked:
  `PM_Friction`, `PM_Accelerate`, `PM_AirAccelerate`, `PM_ClipVelocity`, the bump loop of `PM_FlyMove` (several planes, the crease
  case), `PM_AddCorrectGravity`/`PM_FixupGravityVelocity`, `PM_ReduceTimers`, `PM_CheckParameters`, `PM_DropPunchAngle`,
  `PM_CheckWater`, `PM_CatagorizeTextureType`. `step:up` and `step:stairs` are heuristics (a trace raised by the step size, then a
  rise of 0.5-18 units on the ground); `air:strafe` only says the yaw changed while strafing in the air, not that speed was gained
  that way.
- **Format and counters**: confirmed for every recorded call (validator and v1/v2 equality above). The reconstruction model for the
  two unreadable statics is confirmed against the recordings (`docs/pmove-format.md`, "Hidden counters").

## Not exercised

S2 (2026-12-08): the Rust port's handling of every path below was compared with the C by reading, statement by statement
(`docs/s2-results.md`, "Paths the recordings do not reach"). That is a check by reading, not a recording; the plans below
still stand.

| What | Where | Why not | Plan |
|---|---|---|---|
| Water jump (`PM_WaterJump`; `path:waterjump`) | :3265, check at `PM_CheckWaterJump` | `PM_CheckWaterJump` ran (434 calls in C3) but never found a ledge: needs a wall at waist height with free space at eye height at the water surface. Tried: open water on `as_oilrig`, the channel on `de_survivor` (placements blocked, scenario dropped), shallow water on `de_aztec` | S2: find a ledge with a map scan (water leaves next to walkable faces) and add a segment; until then, assumed from code reading |
| Riding a train (`FL_ONTRAIN`) | :3183, :3201 | needs a `func_tracktrain` and its controls; no free spot on the only train found (`de_survivor`) | low priority: the branch only skips movement |
| Dead player; `NONE`, `TOSS`, `BOUNCE` movetypes | :3183, :3201, :3222, :3229 | after `kill`, the player became an observer at once (C1: 628 spectator calls right after, no call with `dead` set) | assumed not reachable in this game's flow; not verified |
| Standing on a non-moving brush entity (`ground:entity`) | `PM_CategorizePosition` | no session stood on a `func_wall` or similar | add to a later session; same code as world ground |
| Unduck blocked by a low ceiling; `PM_FixPlayerCrouchStuck` | `PM_UnDuck`, :2183 | not set up; the tags do not detect a blocked unduck | add a segment under a low ceiling |
| Surfaces: dirt, tile (with its fifth-sound roll, :251), snow, slosh | `PM_PlayStepSound` | maps and spots used had no such textures | any session on those surfaces |
| Client-side branches: `server = 0` (the client's own unstick loop, :1736-1759), `runfuncs = 0` (re-prediction: no sounds, `iStepLeft` still toggles) | various | only the browser client's own copy of the movement code runs them; server recordings never do | record the client's movement for S4 prediction parity |
| Non-default settings: `cl_pmove_version` (movement-version branches, :1639 and :1929), `sv_enablebunnyhopping 1`, `mp_footsteps 0`, `freezetime_jump`, `iuser3` jump/climb blocks, long jump (`slj`) | various | every session used defaults; no client sent `cl_pmove_version` | record when a feature needs them |
| `PM_Particle`; the 10 unreferenced callbacks | above | unreachable or unused by this game library | none needed |

## Remaining risk

The matrix shows breadth, not depth: one ladder climb exercises the ladder branch but not every ladder geometry. Replay tests in S2
use these recordings for movement; the collision code is tested separately on whole maps (`docs/world-query.md`, "What replay is
not"). Floating-point differences between the original 32-bit build and Rust are covered in `docs/float-determinism.md`.
