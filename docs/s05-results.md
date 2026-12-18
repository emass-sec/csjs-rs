# S0.5 results: spy shim, census and PM_Move corpus

Status: **verified** (measured 2026-12-07). Branch `stage/a0`, crate `crates/csrs-spy`. Golden payloads: `docs/golden-messages.md`.

## What ran

- **Spy:** `crates/csrs-spy`, a Rust cdylib for i686 Linux (`scripts/build-spy.sh`). It exports `GiveFnptrsToDll`, `GetEntityAPI2`
  and `GetEntityAPI`. The engine's other lookups on the game library's handle (entity class names, `sv_game.c:1064`;
  `GetNewDLLFunctions`; `Server_GetPhysicsInterface`) fall through to ReGameDLL. This works because the spy has `cs_server.so` as a
  `DT_NEEDED` dependency: the build links against an empty placeholder of that name, with rpath `/csjs`, and no game binary is copied.
  - Engine table: all 159 entries pass through generated counting trampolines (assembly: add one to a counter, jump to the engine's
    function; no change to arguments or stack, so variadic entries work too).
  - Message hooks: `pfnMessageBegin`, `pfnMessageEnd`, the eight `pfnWrite*` and `pfnRegUserMsg` are typed hooks on top of the counter.
  - Game table: `PM_Move`, `StartFrame` (flushes every 100 frames) and `ServerDeactivate` are wrapped; everything else is ReGameDLL's own pointer.
- **Server:** the unmodified engine of the `csjs-public-server` image, `-dll` pointing at the spy: engine -> spy -> ReGameDLL, no
  Metamod, no AMX Mod X. `de_dust2`, `maxplayers 4`, `mp_roundtime 1`, `mp_freezetime 2`, `mp_startmoney 16000`.
- **Clients:** two headless Chromium instances running the A0 test page (the fork's browser client with on-demand assets), one T, one
  CT, on an internal Docker network (`e2e/s05/run.sh`). Actions: team and class choice, buy (rifle, armor, ammo), walk, jump, duck,
  strafe, shoot, reload.
- **Result of run 4:**
  - both players joined and bought (AK-47 at 44.0 s, M4A1 at 49.4 s, server time);
  - three rounds ended by time (`#Target_Saved` at 100.8 s, 167.9 s, 234.9 s), each followed by a new round;
  - 11,849 `PM_Move` records.
  - Logs are in the gitignored `private/s05/session4/` (spy output, server and client logs; no browser profile).

## Census: engine functions ReGameDLL called (run 4, whole session: map load, 3 rounds, disconnects)

Calls made by ReGameDLL through the engine table (the spy's own calls are not counted). The census covers several full rounds, which is
more than the plan's "one round".

slots used at least once: 75 of 159; total calls: 1109273

| slot | calls |
|---|---:|
| 71 `pfnIndexOfEdict` | 285027 |
| 126 `pfnCheckVisibility` | 228085 |
| 72 `pfnPEntityOfEntIndex` | 225054 |
| 70 `pfnEntOffsetOfPEntity` | 93966 |
| 74 `pfnGetModelPtr` | 70945 |
| 148 `pfnIsCareerMatch` | 70815 |
| 90 `pfnRandomLong` | 51723 |
| 19 `pfnMakeVectors` | 21287 |
| 3 `pfnModelIndex` | 13949 |
| 57 `pfnCVarGetFloat` | 10949 |
| 121 `pfnGetPhysicsInfoString` | 6930 |
| 124 `pfnSetFatPVS` | 6930 |
| 125 `pfnSetFatPAS` | 6930 |
| 142 `pfnVoice_SetClientListening` | 5852 |
| 48 `pfnWriteByte` | 2242 |
| 31 `pfnTraceLine` | 2004 |
| 46 `pfnMessageBegin` | 1403 |
| 47 `pfnMessageEnd` | 1403 |
| 1 `pfnPrecacheSound` | 431 |
| 51 `pfnWriteLong` | 405 |
| 50 `pfnWriteShort` | 281 |
| 0 `pfnPrecacheModel` | 238 |
| 67 `pfnAllocString` | 202 |
| 54 `pfnWriteString` | 192 |
| 36 `pfnTraceTexture` | 180 |
| 63 `pfnPvAllocEntPrivateData` | 166 |
| 29 `pfnEmitSound` | 155 |
| 56 `pfnCVarRegister` | 127 |
| 5 `pfnSetSize` | 122 |
| 61 `pfnAlertMessage` | 117 |
| 2 `pfnSetModel` | 114 |
| 123 `pfnPlaybackEvent` | 95 |
| 14 `pfnFindEntityByString` | 89 |
| 28 `pfnSetOrigin` | 85 |
| 75 `pfnRegUserMsg` | 84 |
| 22 `pfnRemoveEntity` | 72 |
| 23 `pfnCreateNamedEntity` | 63 |
| 138 `pfnForceUnmodified` | 63 |
| 83 `pfnCmd_Argv` | 46 |
| 44 `pfnDecalIndex` | 42 |
| 53 `pfnWriteCoord` | 40 |
| 122 `pfnPrecacheEvent` | 37 |
| 107 `pfnInfoKeyValue` | 36 |
| 131 `pfnCanSkipPlayer` | 32 |
| 16 `pfnFindEntityInSphere` | 28 |
| 59 `pfnCVarSetFloat` | 21 |
| 120 `pfnSetPhysicsKeyValue` | 20 |
| 106 `pfnGetInfoKeyBuffer` | 17 |
| 49 `pfnWriteChar` | 16 |
| 91 `pfnRandomFloat` | 15 |
| 43 `pfnLightStyle` | 14 |
| 113 `pfnGetPlayerUserId` | 13 |
| 116 `pfnCVarGetPointer` | 13 |
| 60 `pfnCVarSetString` | 11 |
| 143 `pfnGetPlayerAuthId` | 11 |
| 84 `pfnCmd_Argc` | 10 |
| 92 `pfnSetView` | 10 |
| 69 `pfnPEntityOfEntOffset` | 9 |
| 95 `pfnLoadFileForMe` | 8 |
| 58 `pfnCVarGetString` | 6 |
| 96 `pfnFreeFile` | 5 |
| 112 `pfnPrecacheGeneric` | 5 |
| 115 `pfnIsDedicatedServer` | 5 |
| 140 `pfnAddServerCommand` | 5 |
| 10 `pfnVecToAngles` | 4 |
| 109 `pfnSetClientKeyValue` | 4 |
| 129 `pfnDeltaAddEncoder` | 3 |
| 26 `pfnDropToFloor` | 2 |
| 39 `pfnServerCommand` | 2 |
| 40 `pfnServerExecute` | 2 |
| 102 `pfnSetClientMaxspeed` | 2 |
| 81 `pfnServerPrint` | 1 |
| 99 `pfnGetGameDir` | 1 |
| 108 `pfnSetKeyValue` | 1 |
| 157 `pfnCheckParm` | 1 |

**Not called in this session (84 slots).** These slots are candidates for stubs in S4, but a slot unused here can still matter
in situations this session didn't cover: bomb plant and defuse, hostages, deaths, chat, vote, spectator commands.

4 `pfnModelFrames`, 6 `pfnChangeLevel`, 7 `pfnGetSpawnParms`, 8 `pfnSaveSpawnParms`, 9 `pfnVecToYaw`, 11 `pfnMoveToOrigin`, 12 `pfnChangeYaw`, 13 `pfnChangePitch`, 15 `pfnGetEntityIllum`, 17 `pfnFindClientInPVS`, 18 `pfnEntitiesInPVS`, 20 `pfnAngleVectors`, 21 `pfnCreateEntity`, 24 `pfnMakeStatic`, 25 `pfnEntIsOnFloor`, 27 `pfnWalkMove`, 30 `pfnEmitAmbientSound`, 32 `pfnTraceToss`, 33 `pfnTraceMonsterHull`, 34 `pfnTraceHull`, 35 `pfnTraceModel`, 37 `pfnTraceSphere`, 38 `pfnGetAimVector`, 41 `pfnClientCommand`, 42 `pfnParticleEffect`, 45 `pfnPointContents`, 52 `pfnWriteAngle`, 55 `pfnWriteEntity`, 62 `pfnEngineFprintf`, 64 `pfnPvEntPrivateData`, 65 `pfnFreeEntPrivateData`, 66 `pfnSzFromIndex`, 68 `pfnGetVarsOfEnt`, 73 `pfnFindEntityByVars`, 76 `pfnAnimationAutomove`, 77 `pfnGetBonePosition`, 78 `pfnFunctionFromName`, 79 `pfnNameForFunction`, 80 `pfnClientPrintf`, 82 `pfnCmd_Args`, 85 `pfnGetAttachment`, 86 `pfnCRC32_Init`, 87 `pfnCRC32_ProcessBuffer`, 88 `pfnCRC32_ProcessByte`, 89 `pfnCRC32_Final`, 93 `pfnTime`, 94 `pfnCrosshairAngle`, 97 `pfnEndSection`, 98 `pfnCompareFileTime`, 100 `pfnCvar_RegisterVariable`, 101 `pfnFadeClientVolume`, 103 `pfnCreateFakeClient`, 104 `pfnRunPlayerMove`, 105 `pfnNumberOfEntities`, 110 `pfnIsMapValid`, 111 `pfnStaticDecal`, 114 `pfnBuildSoundMsg`, 117 `pfnGetPlayerWONId`, 118 `pfnInfo_RemoveKey`, 119 `pfnGetPhysicsKeyValue`, 127 `pfnDeltaSetField`, 128 `pfnDeltaUnsetField`, 130 `pfnGetCurrentPlayer`, 132 `pfnDeltaFindField`, 133 `pfnDeltaSetFieldByIndex`, 134 `pfnDeltaUnsetFieldByIndex`, 135 `pfnSetGroupMask`, 136 `pfnCreateInstancedBaseline`, 137 `pfnCvar_DirectSet`, 139 `pfnGetPlayerStats`, 141 `pfnVoice_GetClientListening`, 144 `pfnSequenceGet`, 145 `pfnSequencePickSentence`, 146 `pfnGetFileSize`, 147 `pfnGetApproxWavePlayLen`, 149 `pfnGetLocalizedStringLength`, 150 `pfnRegisterTutorMessageShown`, 151 `pfnGetTimesTutorMessageShown`, 152 `pfnProcessTutorMessageDecayBuffer`, 153 `pfnConstructTutorMessageDecayBuffer`, 154 `pfnResetTutorMessageDecayData`, 155 `pfnQueryClientCvarValue`, 156 `pfnQueryClientCvarValue2`, 158 `pfnPEntityOfEntIndexAllEntities`.

Reading notes:
- The four heaviest entries are entity-index conversions and visibility checks: `pfnIndexOfEdict`, `pfnPEntityOfEntIndex`,
  `pfnEntOffsetOfPEntity` and `pfnCheckVisibility`. These are cheap lookups that a Rust engine core can serve directly from its entity array.
- `pfnIsCareerMatch` is called about 70,000 times, many times per frame: ReGameDLL asks it everywhere, and it is always false here.
- `pfnWriteAngle` and `pfnWriteEntity` were never called. Of the `Write*` family, this session used byte, char, short, long, coord and string.

## PM_Move corpus (`pmove.bin`)

File: an 8-byte magic `CSRSPM01`, a 32-bit record size, then fixed records of 1,772 bytes (little-endian, i386 layout). Offsets come from
the engine headers, measured by `crates/csrs-spy/layout/run.sh` (clang to LLVM IR, nothing runs); `playermove_t` is 325,072 bytes on i386.

Each record holds:
- sequence number, the `server` argument, server time;
- the first 592 bytes of `playermove_t` before the call: all player state up to the physics-entity list (origin, angles, velocity,
  flags, hull, ground entity, water level, move type, speeds, and so on);
- `usercmd_t` (52 bytes), `nummoveent`, `numvisent`, `physinfo` (256 bytes), the `movevars_t` the pointer refers to (160 bytes), the hull
  sizes (96 bytes);
- the same 592 bytes after the call, and `numtouch` after the call.

Not recorded in v1: the physics-entity arrays and the world queries. Format v2 (`pmove-v2.bin`, next section and
`docs/pmove-format.md`) records both. v1 is kept unchanged.

record size 1772 B, 11849 records, 0 trailing bytes

| measure | value |
|---|---:|
| records for player index 0 | 5539 |
| records for player index 1 | 6310 |
| origin changed by the call | 1328 |
| airborne after the call (onground = -1) | 638 |
| ducked hull after the call (usehull = 1) | 97 |
| player dead before the call | 0 |
| commands with msec = 0 | 1 |
| union of cmd.buttons | 0x261f |
| highest horizontal speed after the call | 242.2 |

Buttons 0x261f = attack, jump, duck, forward, back, move left, move right and reload (bits 0-4, 9, 10, 13; `common/const.h:643-656`).

## World queries (format v2, run 5)

You asked (2026-12-07, decision D12) for the movement record to include every world query. Format v2 (`pmove-v2.bin`) does this.
The format is specified in `docs/pmove-format.md`, the backend design in `docs/world-query.md`. Run 5 repeated the run 4 script with
the v2 recorder: both players bought (AK-47 at 44.3 s, M4A1 at 48.8 s), and rounds ended by time at 101.9 s, 169.0 s and 236.0 s.
Logs are in `private/s05/session5/`, which holds the v1 and v2 streams. The golden messages stay from run 4.

How it records:
- Around each `PM_Init` and `PM_Move` call, the spy replaces the 30 callback pointers in the engine's `playermove_t`, and puts them
  back after the call.
- Each hook takes an ordinal on entry, calls the engine's function and records arguments and result. Pointers are recorded as list
  and index, or as model name, hull handle or identity.
- The three variadic console callbacks go through assembly stubs that record the format string and pass the call on unchanged.
- The `*Ex` traces get a wrapped game filter, so the engine's calls back into the game are recorded as nested queries.
- Client commands are recorded between calls.
- ReGameDLL's `rgStuckLast` is exported, so it is captured before every call.

45162583 bytes; structure valid: calls bracketed, sequence numbers consecutive, query ordinals 0..n in every call.

| measure | value |
|---|---:|
| PM_Init calls | 1 |
| PM_Move calls | 12427 |
| callback invocations (queries) | 78098 |
| of which nested (engine calling the game's filter) | 0 |
| most queries in one call | 790 |
| entities recorded (phys / move / vis) | 12512 / 0 / 34257 |
| game-state checkpoints | 12428 |
| client commands | 22 |

| id | callback | class | calls |
|---:|---|---|---:|
| 1 | `PM_Info_ValueForKey` | Utility | 2 |
| 3 | `PM_TestPlayerPosition` | WorldQuery | 11790 |
| 9 | `PM_PointContents` | WorldQuery | 23750 |
| 12 | `PM_PlayerTrace` | WorldQuery | 41506 |
| 14 | `RandomLong` | Nondeterministic | 86 |
| 21 | `COM_LoadFile` | Utility | 1 |
| 22 | `COM_FreeFile` | Utility | 1 |
| 23 | `memfgets` | Utility | 788 |
| 24 | `PM_PlaySound` | SideEffect | 86 |
| 25 | `PM_TraceTexture` | WorldQuery | 88 |

Files loaded through the movement callbacks:

| file | bytes | sha256 |
|---|---:|---|
| `sound/materials.txt` | 11064 | `0d35d708cb3737fc99caf50e41ae32680e197218d2a51488489ecb7561b3ab6c` |

Client commands by first word: `VModEnable` 8, `ak47` 1, `joinclass` 2, `jointeam` 2, `m4a1` 1, `primammo` 2, `specmode` 2, `vban` 2, `vesthelm` 2

Cross-checks:

- v2 vs v1: 12427 PM_Move calls in v2, 12427 records in v1; state before, command and state after identical in 12427, different in 0.
- trace results (PM_PlayerTrace, PM_TestPlayerPosition): 53293; entity index -1 or inside the call's physents: 53293; outside: 0.

- game_state.rgStuckLast=found, 256 bytes before each call

What the numbers say:
- ReGameDLL's movement code uses only 10 of the 31 callbacks in this session. Most calls are `PM_PlayerTrace` (41,506),
  `PM_PointContents` (23,750) and `PM_TestPlayerPosition` (11,790).
- The model and hull callbacks (`PM_GetModelType`, `PM_HullForBsp`, `PM_HullPointContents`, `PM_GetModelBounds`,
  `PM_TraceModel`) belong to ladder code: `PM_Ladder` (`pm_shared.cpp:2344-2365`) only asks when the move-entity list holds a
  ladder, and `PM_LadderMove` (`:2218-2246`). `nummoveent` was 0 in every call: `de_dust2` has no `func_ladder` entity (checked
  in its entity lump, 2026-12-07).
- `Sys_FloatTime` and `PM_StuckTouch` belong to `PM_CheckStuck` (`:1711-1777`): nobody got stuck.
- Randomness appears only in step sounds: 86 `RandomLong`, 86 `PM_PlaySound`.
- The recorder handles these paths, but this corpus does not exercise them. The targeted coverage sessions below close that gap.
- No `*Ex` callback, so no nested filter calls, and no `cl_pmove_version` command: the extension fields stayed at their defaults.
- The cross-checks show that the v2 recorder adds no drift and records consistent references.

## Movement coverage sessions (C1-C4)

Run 5 covered walking, jumping and ducking on `de_dust2` only. Four short targeted sessions followed, with no browser. The spy's
director creates fake players and drives them through the engine's `pfnRunPlayerMove`, the same `SV_RunCmd` path as a network
client's command (`e2e/s05/scenario.sh`, scenarios in `e2e/s05/scenarios/`). Full method, matrix, confirmed and assumed coverage
and the remaining gaps: `docs/movement-coverage.md`.

| Session | Map | Content | `PM_Move` calls | Validation |
|---|---|---|---:|---|
| C1 | `de_dust2` | walking, ducking, jumps, bunny hop, air strafe, crouch jump, fall, players colliding and standing on each other, stuck in a player and in the floor, jump speed cap, velocity clamp and NaN repair, base velocity, death and observer | 12,036 | valid; v1 = v2 in every call |
| C2 | `de_nuke` | four ladders: up, down, sideways, ducking, jumping off (one hard fall) | 2,118 | valid; v1 = v2 |
| C3 | `as_oilrig` | deep water (swim under and at the surface), the elevator, a ladder over water | 3,170 | valid; v1 = v2 |
| C4 | `de_aztec` | shallow water: entering, wading, stuck in the riverbed | 3,919 | valid; v1 = v2 |

All trace results' entity indices are inside their call's entity list in every session. Each session took about a minute of
server time or less (C1, the longest, 63 s).

Result:
- Every top-level branch of `PM_PlayerMove` is now exercised except the water jump, the dead player, train driving
  (`FL_ONTRAIN`) and the `NONE`/`TOSS`/`BOUNCE` movetypes.
- 19 of the 20 callbacks ReGameDLL's movement code references were called. The 20th, `PM_Particle`, is unreachable in this build.
  The other 10 callbacks are never referenced by it.
- The two hidden counters were rebuilt from the recordings and predict every recorded use (`docs/pmove-format.md`, "Hidden
  counters").

What I tried that did not work:
- `de_torn`'s conveyors are decorative brushes, and no free spot was found on its doors.
- No free spot was found on `de_survivor`'s train, and its water channel blocked every placement.
- ReGameDLL's own bots are not usable here (`docs/movement-coverage.md`).

The headless-browser defect did not affect these sessions, because they use no browser.

## Run history (all on 2026-12-07)

| Run | What happened | Fixed by |
|---|---|---|
| load test | no clients; the spy loads and wraps both tables; 43 of 159 slots used during map load | - |
| 1 | joined, but no input reached the server: `cmd.buttons` always 0. `CSJS_ConsoleEdit` returns early while the console is closed (`engine/client/console.c:1797-1799`), and the driver reported success anyway | movement and attack as real key and mouse input; `con:` opens the menu and console for console commands and reports whether the console was open |
| 2 | input works (10,740 records); the CT bought, but the T's buy came before the "Game Commencing" restart, which reset its money and inventory; both browsers killed by the memory limit after about 3 minutes | buys moved later |
| 3 | 12,236 records; both buys rejected: the players had walked out of the buy zone (the `buyzone` status icon went off); `fps_max_30` reached the server as `fps max 30` (the driver turns `_` into spaces) | buy before moving; `%` URI escapes in commands |
| 4 | **all criteria met** (above); the golden messages come from this run | - |
| 5 | same script with the v2 recorder: all criteria met again, v2 stream valid and identical to v1 (above). One browser was OOM-killed; the other hung in an input call and kept the script waiting until its 900 s timeout | the driver now has a hard deadline; browser containers are named and stopped on any exit |
| probes | director development on `de_nuke`, `de_torn`, `de_survivor`: fake players stayed spectators when the join commands came before the joining state machine moved on (fixed with a 0.5 s delay); the ladder needs movement buttons, not just move values (fixed); the server ran about 24 frames per second, so commands are now split into 10 ms ones; `kill` is an engine command (now calls the game's `ClientKill`); base velocity needs `FL_BASEVELOCITY` (now set) | see `docs/movement-coverage.md` |
| C1-C4 | targeted coverage sessions (above) | - |

## Harness observation (client side, not the spy)

In every run with firing, the headless browsers slow down after the first shot and are OOM-killed a few minutes later. The server is
not affected. This has its own document: `docs/headless-browser-memory.md`.
