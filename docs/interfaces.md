# Interfaces that must stay compatible

Date checked: 2026-11-28. Tree: `~/code/csjs` at commit `16f4dbc` ("Initial commit", the only commit). Paths are
relative to `~/code/csjs/game/` unless they start with `~`. Tags: **[verified]** read or measured this session,
**[inherited]** from the wasm study, **[inferred]** reasoning only.

The compatibility target is the **unmodified browser client**, which is built from the **same Xash3D tree**
(`engine/`, compiled with Emscripten, `client/Dockerfile:1-12`) plus the cs16-client `cl_dll` (`client/Dockerfile:14-26`)
[verified]. A Rust server therefore has to match this tree's engine protocol and the cs16-client's expectations, not
historical GoldSrc.

## 1. Engine to game library API (HLSDK-style)

### How the engine finds the game library [verified]
- The server is started with `-dll <path>` (Dockerfile `ENTRYPOINT`, which today points at `metamod.so`).
- `engine/engine/server/sv_game.c:5231-5245` resolves four symbols by name with `COM_GetProcAddress`: `GetEntityAPI`,
  `GetEntityAPI2`, `GetNewDLLFunctions`, `GiveFnptrsToDll`.
- `engine/engine/server/sv_phys.c:2105` resolves the Xash extension `Server_GetPhysicsInterface`, and
  `engine/engine/common/mod_studio.c:1256` resolves `Server_GetBlendingInterface` (both optional).
- **Entity classes are found by symbol name.** When the engine creates an entity of class `foo`, it looks up an exported
  function called `foo` (`SV_GetEntityClass`, used at `sv_game.c:1102`). If that is missing, it calls
  `physics_interface_t::SV_CreateEntity` if the game installed one (`sv_game.c:1104-1108`; also `sv_client.c:2913-2917`).
  A Rust library can therefore export **one** physics-interface hook instead of one `#[no_mangle]` function per classname.

### The tables [verified, counted mechanically from `engine/engine/eiface.h`]
| Table | Direction | Lines | Function pointers | Version |
|---|---|---|---|---|
| `enginefuncs_t` | engine -> game (`GiveFnptrsToDll`) | `eiface.h:104-285` | **159** | none |
| `DLL_FUNCTIONS` | game -> engine (`GetEntityAPI2`) | `eiface.h:411-493` | **50** | `INTERFACE_VERSION` **140** (`eiface.h:22`) |
| `NEW_DLL_FUNCTIONS` | game -> engine (`GetNewDLLFunctions`) | `eiface.h:500-509` | **5** | `NEW_DLL_FUNCTIONS_VERSION` 1 (`eiface.h:498`) |
| `physics_interface_t` | game -> engine (`Server_GetPhysicsInterface`) | `engine/physint.h:121-` | `int version` then pointers | `SV_PHYSICS_INTERFACE_VERSION` **6** (`physint.h:21`) |
| `globalvars_t` | shared data, pointer passed with `GiveFnptrsToDll` | `engine/progdefs.h` | data | |

No `#if` lines appear inside the `enginefuncs_t` body, so the count does not depend on build flags [verified].
(A naive regex finds 161 names: two of them, `conditionalencode` and `function`, are function-pointer *parameters*.)

**`enginefuncs_t` (159) grouped by job** [verified names, grouping mine]:
| Group | Count | Examples |
|---|---|---|
| Entities, edicts, private data, movement helpers | 36 | `pfnCreateEntity`, `pfnSetOrigin`, `pfnSetModel`, `pfnPvAllocEntPrivateData`, `pfnFindEntityInSphere`, `pfnCreateFakeClient`, `pfnRunPlayerMove` |
| Tracing and visibility | 12 | `pfnTraceLine`, `pfnTraceHull`, `pfnTraceModel`, `pfnPointContents`, `pfnSetFatPVS`, `pfnCheckVisibility` |
| Precache, models, files, map | 19 | `pfnPrecacheModel`, `pfnModelIndex`, `pfnLoadFileForMe`, `pfnIsMapValid`, `pfnForceUnmodified` |
| Network messages, sounds, events, delta | 26 | `pfnMessageBegin` / `pfnWrite*` / `pfnMessageEnd`, `pfnRegUserMsg`, `pfnEmitSound`, `pfnPlaybackEvent`, `pfnDelta*`, `pfnSetGroupMask` |
| Cvars, commands, printing | 22 | `pfnCVarRegister`, `pfnCvar_DirectSet`, `pfnServerCommand`, `pfnCmd_Argv`, `pfnServerPrint`, `pfnAlertMessage` |
| Players, info keys, voice, auth | 21 | `pfnGetInfoKeyBuffer`, `pfnSetClientKeyValue`, `pfnGetPlayerAuthId`, `pfnVoice_SetClientListening` |
| Strings, math, random, CRC, tutor, misc | 23 | `pfnAllocString`, `pfnSzFromIndex`, `pfnMakeVectors`, `pfnRandomLong`, `pfnCRC32_*`, `pfnTime`, tutor-message calls |

**`DLL_FUNCTIONS` (50)** in declaration order (slot index matters for any table-filling code) [verified]:
0 `GameInit`, 1-9 per-entity callbacks (`Spawn`, `Think`, `Use`, `Touch`, `Blocked`, `KeyValue`, `Save`, `Restore`,
`SetAbsBox`), 10-14 save/restore, 15-24 client lifecycle (`ClientConnect` 15 ... `ServerActivate` 21 ... `PlayerPostThink` 24),
25-27 frame and level parms, 28 `GetGameDescription`, 29 `PlayerCustomization`, 30-32 spectator, 33 `Sys_Error`,
34-36 pmove (`PM_Move`, `PM_Init`, `PM_FindTextureType`), 37-42 networking of entities (`SetupVisibility`, `UpdateClientData`,
`AddToFullPack`, `CreateBaseline`, `RegisterEncoders`, `GetWeaponData`), 43-44 `CmdStart`/`CmdEnd`,
45 `ConnectionlessPacket`, 46 `GetHullBounds`, 47 `CreateInstancedBaselines`, 48 `InconsistentFile`, 49 `AllowLagCompensation`.

**`NEW_DLL_FUNCTIONS` (5)**: `OnFreeEntPrivateData`, `GameShutdown`, `ShouldCollide`, `CvarValue`, `CvarValue2` [verified].

### What a minimal Rust game library must actually implement [inferred, partly tested]
- Must export: `GiveFnptrsToDll`, `GetEntityAPI2` (or `GetEntityAPI`), and in practice `Server_GetPhysicsInterface`
  for the `SV_CreateEntity` fallback. `GetNewDLLFunctions` may return 0.
- Must handle `KeyValue` and mark `classname` handled, or map load fails with `Host_Error` (`engine/server/sv_game.c:4919-4920`) [verified]. The stub in `experiments/rust-gamedll-stub/` does this and loads `de_dust2`.
- For a client to join and move: `ClientConnect`, `ClientPutInServer`, `PM_Move`/`PM_Init` (shared pmove),
  `AddToFullPack`, `CreateBaseline`, `UpdateClientData`, `GetHullBounds`, `SetupVisibility`, plus registering the
  user messages the cs16 HUD needs (section 5).

### ABI facts [verified unless tagged]
- The server build is **32-bit x86**: `./waf configure ... -4 --dedicated` and `-m32` for the cs16 build
  (`~/code/csjs/server/Dockerfile`). Struct layouts are the i386 System V layouts. The wasm study recalls `double`
  alignment differs between i386 and wasm32 [inherited, not checked]; `experiments/abi-layout/` measures it.
- Calling convention is cdecl on Linux i386 for all table entries [inferred from the absence of `__stdcall` on Linux builds].
- `edict_t`, `entvars_t` (embedded in `edict_t` as `v`), `globalvars_t`, `playermove_t`, `entity_state_t`,
  `clientdata_t`, `weapon_data_t`, `usercmd_t` are shared by pointer, so a Rust implementation must use `#[repr(C)]`
  mirrors with identical layout (generated with bindgen or checked with layout tests).
- `AMX Mod X` is patched to read `sv_client_t::edict` at the hard-coded offset `0x64b40`
  (`~/code/csjs/server/amxx-xash.patch:50`), guarded by a `_Static_assert` in the Dockerfile. This is an engine-internal
  layout, not part of the game API, and it is the clearest example of a contract a Rust engine would *not* keep.

## 2. Network protocol
See `protocol.md`.

## 3. Player movement and prediction (pmove) [verified unless tagged]
- The server runs pmove inside the game library: the engine calls `DLL_FUNCTIONS::pfnPM_Move` (slot 34). ReGameDLL's
  copy is `cs16-client/3rdparty/ReGameDLL_CS/regamedll/pm_shared/pm_shared.cpp` (3,581 lines).
- The client runs its own copy for prediction: `cs16-client/cl_dll/cdll_int.cpp:210-212` (`HUD_PlayerMove` calls `PM_Move`),
  source `cs16-client/pm_shared/pm_shared.cpp` (3,248 lines).
- The engine provides the collision side to both: `engine/engine/common/pm_trace.c` and `pm_surface.c` (hull and
  clipnode traces through the `playermove_t` function pointers), and `movevars` sent by `svc_deltamovevars`.
- **The two copies already differ today.** ReGameDLL is compiled with `REGAMEDLL_FIXES`, `REGAMEDLL_ADD`, `REGAMEDLL_API`
  (`regamedll/CMakeLists.txt:380-382`), and its `pm_shared.cpp` has 32 `REGAMEDLL_*` conditional blocks, some gated on a
  per-player `m_MovementVersion` (e.g. around lines 1638 and 1928). The client copy defines `REGAMEDLL_FIXES` and
  `REGAMEDLL_ADD` itself (`pm_shared.cpp:43-44`) and has 6 such blocks. So "match the client" means matching the cs16-client
  copy closely enough that the current amount of misprediction does not grow. Whether today's differences cause visible
  misprediction was **not tested**.
- **What a Rust version must match** [inferred]: the same float operations in the same order (f32 arithmetic, the same
  friction, accelerate and clip-velocity steps, the same stair-step and duck timing), the same hull sizes (sent in svc_serverdata
  as player mins and maxs, `sv_client.c:1506-1511`), the same trace results against the same clipnode hulls, and the same
  `random_seed` use in `CmdStart`. **What goes wrong if it doesn't:** the client predicts one position and the server sends
  another, so the client snaps back (rubber-banding), most visibly on stairs, ladders, ducking, jumping and surf/slide
  surfaces. Weapon prediction (`GetWeaponData`, `weapon_data_t`) has the same problem for spread and recoil.

## 4. Maps and data formats: what the dedicated server reads [verified unless tagged]
| Format | Server use | Can ignore |
|---|---|---|
| BSP (v29, v30, BSP2) | Everything for collision and visibility: planes, nodes, clipnodes, leafs, models, entities lump, vis. Map CRC over lumps 1-14 (`common/mod_bmodel.c:4000-4067`). The texture lump is parsed for names. | Lighting and texture pixels (`#if !XASH_DEDICATED` around image loading, e.g. `mod_bmodel.c:2626-2777`) |
| WAD | Only to find which WAD holds each texture name and count usage (`mod_bmodel.c:2838`, `pic` = NULL when dedicated) | Pixel data |
| MDL (studio) | `Mod_LoadStudioModel` (`common/mod_studio.c:1126`): sequences, bones and hitboxes for hitbox traces and sequence info (`server/sv_world.c:112-126`) | Textures |
| SPR | Loaded, but frames are skipped and `numframes` set to 0 on dedicated (`common/mod_sprite.c:300-304`) | Almost everything |
| `.res` | `maps/<map>.res`, the extra resource list sent to clients (`server/sv_init.c:355`) | |
| `delta.lst` | Required: the delta-field descriptions (`common/net_encode.c:27`, `:853-854`, `Sys_Error` if missing) | |
| `.cfg`, `gameinfo.txt`, `mapcycle.txt` | Server config and game description; the wasm study saw `server.cfg`, `mapcycle.txt`, `gameinfo.txt` opened [inherited] | |
| Sounds (WAV) | Precache names only (sent to clients); the wasm study saw sound files opened [inherited] | Sample data [inferred] |

The wasm study measured 598 files and 236 MB opened under `/data` for `de_dust2` [inherited].

## 5. What the cs16-client expects from the server [verified unless tagged]
**User messages.** The server sends user messages by *name registration*: each `REG_USER_MSG` gets an id above
`svc_lastmsg` (59, `engine/common/protocol.h:82`), sent to the client during sign-on (`SV_SendUserReg`, `sv_client.c`
inside `SV_SendServerdata`). The HUD hooks messages by name (`HOOK_MESSAGE`, `cs16-client/cl_dll/cl_util.h:33-37`).
- ReGameDLL registers **83** user messages (`regamedll/dlls/client.cpp`, `player.cpp`).
- The cs16-client HUD hooks **79** names. **73** of them are registered by ReGameDLL, for example `ResetHUD`, `InitHUD`,
  `Health`, `CurWeapon`, `WeaponList`, `AmmoX`, `Money`, `DeathMsg`, `ScoreInfo`, `TeamInfo`, `TextMsg`, `SayText`,
  `RoundTime`, `StatusIcon`, `BarTime`, `Radar`, `VGUIMenu`, `ShowMenu`.
- 7 client hooks have no server counterpart in ReGameDLL (`Concuss`, `Rain`, `Snow`, `WeatherPos`, `ReqState`,
  `SecAmmoIcon`, `SecAmmoVal`). 10 server messages have no HUD hook (`ScreenFade`, `ScreenShake`, `HLTV`, the tutor and
  `CZCareer*` messages); the engine handles screen fade and shake itself [inferred].
- **Contract for a Rust game library:** register at least the HUD-hooked names the client needs for the slice
  (`ResetHUD`, `InitHUD`, `Health`, `CurWeapon`, `WeaponList`, `SetFOV`, `TeamInfo`, `ScoreInfo`), with the **same payload
  layouts** ReGameDLL writes. A wrong payload is read by the HUD as garbage or past the end of the message, so each one
  needs a byte-level test against what ReGameDLL sends. Names and the order of registration need not match, because ids are
  sent by name [inferred from the registration mechanism].

**Entity state.** Entities, the local player's `clientdata_t`, `weapon_data_t`, `usercmd_t` and events are
delta-encoded using field lists from `delta.lst` (the engine refuses to start without it, `net_encode.c:853-854`). Two copies
exist: the game-data one (Valve asset, not to be copied into this repo) and ReGameDLL's MIT copy
`ReGameDLL_CS/dist/delta.lst`. Both have 215 `DEFINE_DELTA` lines and differ on 26 lines (not analysed). `delta.lst` names three
**conditional encoders that live in the game library**: `Entity_Encode`, `Player_Encode`, `Custom_Encode`. A Rust library must
register them through `pfnDeltaAddEncoder` in `RegisterEncoders` (slot 41), or show that the engine copes without them (untested).
The client reads fields such as `origin`, `angles`, `modelindex`, `sequence`, `frame`, `body`, `team`, `playerclass`,
`weaponmodel`, `gaitsequence` from `entity_state_t` [inferred from the HLSDK-style delta layout, not traced in `cl_dll`].

**Weapon prediction.** The client predicts weapons locally (`CLIENT_WEAPONS` is defined for ReGameDLL,
`regamedll/CMakeLists.txt:385`), using `weapon_data_t` filled by `GetWeaponData` (slot 42). If a Rust library sends no weapon
data, the client predicts nothing for weapons, and that is acceptable for a movement-only slice [inferred].
