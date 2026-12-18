# The native game interface (`csrs-game`): design from measurement

S4 task 5a (D21). Status: **accepted 2026-12-11, decisions G1-G8 approved** (G5 implemented as its own crate, see
section 13). **Task 5b implemented** (section 17): `csrs-game`, a minimal `csrs-engine`, `csrs-pmove-world` and
`csrs-game-synth`, with the rules this design left open now fixed in code and tests (F1, timing, handles across maps,
the C boundary, S5 coexistence, layering, determinism). Sections 1-16 are the design as reviewed; where 5b changed or
sharpened it, section 17 says so.

Claim tags: **verified** (read in code, ran, measured), **inherited** (from the wasm study), **inferred** (a design
conclusion or a reading not yet tested). Code blocks are **sketches for review**, not the final API: their job is to make
ownership and borrowing concrete enough to criticise.

Contents:
1. What this decides, in one page
2. Inputs
3. What the engine and ReGameDLL actually do (requirements from measurement)
4. Principles
5. Ownership: who holds which state
6. Entity handles, lifetime and stale references
7. Borrowing and re-entry
8. Engine services (game to engine)
9. Game events (engine to game)
10. The spike: one engine core, two kinds of game
11. `csrs-gamedll`: translating between the native interface and ReGameDLL
12. `csrs-game-synth`: native Rust execution without ReGameDLL
13. Changes this needs in existing crates
14. Task 5 implementation steps, refined (PVS/PAS and the `csrs_pmove::World` adapter placed)
15. Decisions for review
16. Open coverage items carried forward
17. Task 5b: the first native slice, and the rules it fixed

---

## 1. What this decides, in one page

The C interface is 159 engine functions, 50 game functions and 5 newer ones, plus `globalvars_t`, `playermove_t` and the
blending interface. The native interface is **not** a translation of those tables. It is shaped by what the measured
sessions use and by Rust's ownership rules:

1. **One engine core, generic over where entity fields live** (`EntityStore`). A native game's entity fields are typed Rust
   records in a `Vec` owned by the engine. ReGameDLL's are the C `entvars_t` in edict memory owned by `csrs-gamedll`,
   where ReGameDLL writes them directly. Either way there is **exactly one authoritative copy**, and the engine reads it
   where it lives. The spike shows the same engine code driving both kinds of game to the same state and the same call
   structure (section 10) [verified, ran].
2. **Entity state is split by owner** (section 5):
   - the shared fields: the store;
   - slot bookkeeping (free flag, serial, free time, area links, visibility leafs): the engine;
   - private game state: the game;
   - resources and simulation state: the engine;
   - per-client network frames: the engine, derived and never written back.
3. **Stable handles** `EntityId { index, serial }`. The index is also the protocol's entity number. The serial is the
   engine's `serialnumber`, bumped on free. A stale handle never resolves. The engine's slot reuse rule is kept
   (section 6).
4. **Three kinds of engine-to-game call** (section 7):
   - *events*, at the engine's top level, with the game's `&mut self`;
   - *hook data*, which the engine evaluates itself during its own services, so no game code runs nested: a per-entity
     abs-box rule, published bone inputs;
   - *notifications*, delivered later at top level (an entity freed by the engine).

   A native game is therefore never re-entered while one of its callbacks runs. That is the measured shape
   `SetOrigin > SetAbsBox`, `RemoveEntity > OnFreeEntPrivateData`, `TraceLine > SetupBones`, redesigned. ReGameDLL keeps
   the nested C calls through the adapter, where they are measured and needed.
5. **Globals become parameters.** `globalvars_t` is an input and output channel today (time, the trace of a touch,
   `v_forward`, `trace_flags`). Natively these become arguments and return values; the adapter projects them into the C
   globals at single choke points.
6. **Typed services** for collision, resources, sounds, messages, time, randomness, cvars, commands, clients and
   visibility (section 8). Each maps onto measured C slots. 77 of the 159 slots were ever called; 4 of them are index
   conversions that disappear natively.
7. **`csrs-game` knows nothing of the C ABI, the OS or the transport.** It depends only on pure Rust crates.
   `csrs-gamedll` is the one place with `unsafe`, edict memory, `string_t`, `dlopen` and the 159-slot table (section 11).
8. **`csrs-game-synth`** proves the interface in native Rust, without any C, on native and `wasm32-unknown-unknown`, before
   the adapter exists (section 12).

---

## 2. Inputs

All local, read or run on 2026-12-11 [verified]:
- **Census**, the S0.5 browser session `session4` (`docs/s05-results.md`): 75 of 159 engine slots used, 1.1 M calls,
  covering map load, three rounds and disconnects.
- **Call logs** (`docs/calllog-format.md`, `docs/s4-results.md` task 2b): `calllog-dust2-v3` (54,063 lines, 864 frames,
  66 slots) and `calllog-oilrig-v3` (33,966 lines, 965 frames, 67 slots). The union of the three runs is **77 slots**:
  the census's 75, plus `EmitAmbientSound` and `ModelFrames` on `as_oilrig`.
- **Nesting analysis** of the two call logs (scripts in the session scratch space; results below). It finds, for every
  game function, the stack it was called from, and for every re-entrant call what it called in turn.
- **Engine source** (`~/code/csjs/game/engine`, read-only): the frame (`sv_main.c`), physics (`sv_phys.c`), edicts
  (`sv_game.c`), linking (`sv_world.c`), commands (`sv_pmove.c`), the client frame (`sv_frame.c`), studio
  (`mod_studio.c`), visibility (`mod_bmodel.c`).
- **ReGameDLL source** (`~/code/csjs/game/cs16-client/3rdparty/ReGameDLL_CS/regamedll`, read-only), for what its
  callbacks do.
- **Task 4** (`csrs-world`, `docs/s4-results.md` 4a-4g): the collision API that the services wrap, and the `Bones` trait.
- **Existing crates:**
  - `csrs-pmove`, its `World` trait (`crates/csrs-pmove/src/world.rs:40-66`);
  - `csrs-abi`, the C layouts;
  - `csrs-game-thin`, the S1 Rust game behind the C ABI;
  - `experiments/rust-gamedll-stub`.

---

## 3. What the engine and ReGameDLL actually do (requirements from measurement)

### 3.1 Calls each way

Engine to game: **29 of the 55 game functions** ran in the two call logs [verified]:
- `GetGameDescription`, `GameInit`, `GetHullBounds`, `PM_Init`, `RegisterEncoders`, `ResetGlobalState`;
- `KeyValue`, `Spawn`, `CreateBaseline`, `CreateInstancedBaselines`, `ServerActivate`, `StartFrame`;
- `ClientConnect`, `ClientPutInServer`, `ClientUserInfoChanged`, `ClientCommand`;
- `CmdStart`, `PlayerPreThink`, `AllowLagCompensation`, `PM_Move`, `PlayerPostThink`, `CmdEnd`;
- `SetAbsBox`, `Touch`, `Think`, `Use`;
- `ServerDeactivate`, `OnFreeEntPrivateData`, `GameShutdown`.

The browser sessions add the per-client network path, which fake clients skip (`docs/s4-results.md`, 2b coverage):
`SetupVisibility`, `AddToFullPack`, `UpdateClientData`, `GetWeaponData`, `ClientDisconnect`. Separately, the
blending interface's `SV_StudioSetupBones` runs during hitbox traces (`mod_studio.c:400`, task 4g).

ReGameDLL leaves `ShouldCollide`, `CvarValue` and `CvarValue2` null (`dlls/cbase.cpp:57-64`). It exports no
`Server_GetPhysicsInterface` (grep of `dlls/`, no match) [verified].

Game to engine: the 77 slots group into these services [verified counts: `session4`, then the call logs]:

| Service | Slots (calls in `session4`) |
|---|---|
| Index conversions (C only) | `IndexOfEdict` 285,027, `PEntityOfEntIndex` 225,054, `EntOffsetOfPEntity` 93,966, `PEntityOfEntOffset` 9 |
| Entities | `CreateNamedEntity` 63, `RemoveEntity` 72, `PvAllocEntPrivateData` 166, `SetModel` 114, `SetSize` 122, `SetOrigin` 85, `DropToFloor` 2, `FindEntityByString` 89, `FindEntityInSphere` 28, `SetView` 10 |
| Collision | `TraceLine` 2,004, `TraceTexture` 180 (and in 2c: `TraceHull`, `TraceModel`, `PointContents`) |
| Visibility | `CheckVisibility` 228,085, `SetFatPVS` 6,930, `SetFatPAS` 6,930 |
| Resources | `GetModelPtr` 70,945, `ModelIndex` 13,949, `PrecacheSound` 431, `PrecacheModel` 238, `PrecacheEvent` 37, `PrecacheGeneric` 5, `DecalIndex` 42, `ModelFrames` (`as_oilrig`), `LoadFileForMe` 8, `FreeFile` 5, `GetGameDir` 1 |
| Sound, events, light | `EmitSound` 155, `EmitAmbientSound` (`as_oilrig`), `PlaybackEvent` 95, `LightStyle` 14 |
| Messages | `MessageBegin`/`MessageEnd` 1,403 each, `RegUserMsg` 84, `WriteByte`/`Char`/`Short`/`Long`/`Coord`/`String` 3,176 together |
| Strings | `AllocString` 202 |
| Cvars | `CVarGetFloat` 10,949, `CVarRegister` 127, `CVarGetPointer` 13, `CVarSetFloat` 21, `CVarSetString` 11, `CVarGetString` 6 |
| Commands | `AddServerCommand` 5, `ServerCommand` 2, `ServerExecute` 2, `Cmd_Argv` 46, `Cmd_Argc` 10 |
| Clients | `GetPhysicsInfoString` 6,930, `Voice_SetClientListening` 5,852, `InfoKeyValue` 36, `CanSkipPlayer` 32, `SetPhysicsKeyValue` 20, `GetInfoKeyBuffer` 17, `GetPlayerUserId` 13, `GetPlayerAuthId` 11, `SetClientKeyValue` 4, `SetClientMaxspeed` 2, `SetKeyValue` 1, `ForceUnmodified` 63 |
| Math | `MakeVectors` 21,287, `VecToAngles` 4 |
| Randomness | `RandomLong` 51,723, `RandomFloat` 15 |
| Environment, logging | `IsCareerMatch` 70,815, `IsDedicatedServer` 5, `CheckParm` 1, `ServerPrint` 1, `AlertMessage` 117 |
| Delta | `DeltaAddEncoder` 3 |

Three observations shape the design:
- **The heaviest calls are C artefacts.** Index conversions are 54 % of all calls. `IsCareerMatch` is a constant
  question (always false). `GetModelPtr` returns the engine's raw studio header so that the game can read it. A
  native interface has handles and typed model data, so none of these exists there [inferred from the counts].
- **`CheckVisibility` is the hot path of the network frame** (228,085 calls), inside `AddToFullPack`. PVS has to be fast
  and exact.
- **`RandomLong` sits inside per-frame player code** (5,306 calls inside `PlayerPostThink` on `de_dust2`). The engine's
  random stream is part of the game's observable behaviour.

### 3.2 Callback nesting and re-entry [verified, both call logs]

Every game callback that ran while a game-to-engine call was still active, with counts on `de_dust2` / `as_oilrig`:

| Stack (outermost first) | `de_dust2` | `as_oilrig` |
|---|---:|---:|
| `Spawn > RemoveEntity > OnFreeEntPrivateData` | 60 | 52 |
| `Spawn > SetModel > SetAbsBox` | 42 | 51 |
| `Spawn > SetOrigin > SetAbsBox` | 0 | 15 |
| `PlayerPreThink > SetSize / SetOrigin / SetModel > SetAbsBox` | 19 | 8 |
| `CmdEnd > SetSize > SetAbsBox` | 9 | 0 |
| `ClientPutInServer > SetModel / SetOrigin / SetSize > SetAbsBox` | 10 | 4 |
| `ClientCommand > SetModel / SetSize > SetAbsBox` | 5 | 1 |
| `Think > SetOrigin > SetAbsBox` | 0 | 1 |

Facts that follow:
- **Only two game functions are ever re-entered:** `SetAbsBox` (from every relink, `sv_world.c:636`) and
  `OnFreeEntPrivateData` (from every free, `sv_game.c:953-954`).
- **Neither of them calls the engine.** Zero nested calls under either, in both logs [verified].
  - ReGameDLL's `SetAbsBox` is `SetObjectCollisionBox` (`dlls/cbase.cpp:612-620`, `:783-829`): a pure function of the
    entity's fields. Three classes override it with fixed offsets from the origin (`CBasePlayerItem`, `CWeaponBox`,
    `CArmoury`; `dlls/weapons.cpp:451-455`, `:2471-2475`, `:2847`).
  - ReGameDLL's `OnFreeEntPrivateData` (`dlls/cbase.cpp:1617-…`) runs the C++ destructor. Under `REGAMEDLL_FIXES` it
    also removes a freed item from its owner's inventory, so it **writes another entity's private state**.
- **From source, not in the logs:**
  - **Hitbox traces call back into the game.** `TraceLine` against a player's hitboxes calls `SV_StudioSetupBones`
    (`mod_studio.c:400`), which reads private player state (task 4g). The same happens from movement's hitbox traces
    (usehull 2).
  - **Touch from linking.** `SV_LinkEdict(…, true)` calls `Touch` (`sv_world.c:562`), but only from physics and
    movement. The services the census uses all relink with `false`: `SetSize` and `SetModel` through `SV_SetMinMaxSize`
    (`sv_game.c:165-183`), `DropToFloor` (`:1868`), `SetOrigin` (`:1918`). `WalkMove` and `MoveToOrigin` would touch from inside a game call. They are
    never called (0 in the census).
- **Top-level callbacks that themselves call the engine:**
  - `Touch` does messages, sounds, strings and random numbers;
  - `Think` does `SetOrigin` and sounds;
  - `PlayerPreThink` and `PlayerPostThink` call almost everything;
  - `PM_Move` calls the `playermove_t` callbacks: traces, contents and, through hitboxes, bones. These are not
    `enginefuncs_t` calls, so the call log does not show them; the `pmove-v2.bin` recordings do.

### 3.3 Entity lifecycle [verified, source and logs]

- **Allocation** (`SV_AllocEdict`, `sv_game.c:1027-1052`):
  - The first free slot after the players is taken if it was freed during the first 2 s of server time, or more than
    0.5 s ago. Otherwise a new slot is added; at `max_edicts` the server stops (`Host_Error`).
  - The slot is cleared (`SV_InitEdict`, `:969-982`): the fields are zeroed except the four controllers (0x7F) and the
    back pointer.
- **Class creation** (`SV_AllocPrivateData`, `:1078-1130`): the class name is looked up as an exported symbol (`dlsym`).
  The class function calls `PvAllocEntPrivateData` (`:2923`), which is why that call appears at depth 0, right after the
  `classname` key/value. An unknown class frees the slot at once.
- **Freeing** (`SV_FreeEdict`, `:990-1018`), in this order:
  1. unlink from the area tree;
  2. `OnFreeEntPrivateData`, then free the private memory (`:947-961`);
  3. record the free time;
  4. **bump the serial** ("invalidate EHANDLEs");
  5. clear a dozen fields and mark the slot free.

  The memory stays readable, so a C pointer to a freed edict still reads plausible values.
- **Deferred freeing:**
  - `FL_KILLME` frees the entity at the end of its physics step (`sv_phys.c:1750`), but only once the server is active.
  - It also suppresses touches (`:287`) and thinks (`:237-243`).
  - `MakeStatic` sets it (`sv_game.c:1807`ff.).
  - A player's `FL_KILLME` is cleared instead (`:270-271`).
- **Never freed:** the world (0) and the client slots (1..=maxclients) (`pfnRemoveEntity`, `:1774-1789`).
- **Measured churn:**
  - Map load: 48 `CreateNamedEntity` and 60 `RemoveEntity` inside `Spawn`, ReGameDLL precaching weapon classes by
    creating and removing them. One slot went through **50 serials** during the map load, on both maps, because of the
    2-second rule.
  - During the frames: 6 entities created and 1 freed by the engine (`de_dust2`).
  - Session end: 96 freed after `ServerDeactivate`.
  - No call ever passed a freed entity to the engine (0 `!free` arguments in both logs).

### 3.4 Simulation order [verified, source; the shapes match the call logs]

- **Map load** (`sv_game.c:5231-5341`, `sv_init.c:598`):
  - `GetGameDescription`, `GameInit`, `GetHullBounds` ×4, `PM_Init`, `RegisterEncoders`, `ResetGlobalState`;
  - per entity of the lump: the class first (`dlsym`, private data), then `KeyValue` for each key, then `Spawn`;
  - then `ServerActivate`, `CreateBaseline` per entity, and `CreateInstancedBaselines`.
- **A server frame** (`Host_ServerFrame`, `sv_main.c:754`ff.):
  1. **`SV_ReadPackets`.** Each client's commands run as their packets are read (`SV_RunCmd`, `sv_pmove.c:878`). Per
     command, in order: `CmdStart`, the player's think (`SV_PlayerRunThink`, `:946`), `PlayerPreThink`,
     `AllowLagCompensation` once per other player, `PM_Move` (`:956`), the relink and touches of the moved player,
     `PlayerPostThink`, `CmdEnd` (`:996-997`).
  2. **`SV_RunGameFrame` → `SV_Physics`** (`sv_phys.c:1780`ff.): `StartFrame`, then every slot in index order except
     the clients. The bound is re-read on every step, so an entity created during the frame runs in it. Per entity:
     base velocity, then the move type's physics with its think (`Think`, `Touch`, `Blocked`), then the `FL_KILLME`
     free.
  3. **`SV_SendClientMessages`** (`sv_frame.c:811`ff.): per client, `SetupVisibility` (`:85`) and `AddToFullPack` per
     candidate entity (`:122`), then `UpdateClientData` (`:559`) and `GetWeaponData` (`:581`).
- **Time:**
  - `sv.time` is a double. The game sees `globals->time` as a float, set before `StartFrame` and before every impact
    (`sv_phys.c:1784`, `:285`).
  - With `sv_fps` the physics can run several fixed steps per host frame (`sv_main.c:678-709`). The call logs show
    0.0099 s frames at 100 fps (`docs/s4-results.md`, 2b).

### 3.5 Globals as a hidden channel [verified]

`globalvars_t` carries values both ways:
- `time` and `frametime` in;
- the trace of the current touch (`SV_CopyTraceToGlobal` before `Touch`);
- `v_forward`, `v_right` and `v_up` out of `MakeVectors`;
- `trace_flags` **in**: ReGameDLL sets `FTRACE_BULLET` or `FTRACE_FLASH` before some traces
  (`dlls/cbase.cpp:1063`, `:1209`, `:1369`; `dlls/combat.cpp:45`). The engine reads only `FTRACE_SIMPLEBOX` from it
  (`sv_world.c:296`) and resets it to 0 after every trace (`sv_game.c:204`, `:290`);
- `msg_entity`, `force_retouch`, `found_secrets`, `maxClients`, `mapname`, `startspot` and more.

The C game writes them and the engine reads them, or the other way round, with no call marking the moment.

---

## 4. Principles

- **P1. Engine and game are separate.**
  - General machinery is the engine's: collision, visibility, physics move types, scheduling, networking, resources,
    cvars, commands.
  - Counter-Strike behaviour is the game's: classes, rules, damage, animation, what a touch means.
  - Where the C engine calls game code in the middle of its own work (bones, abs box), the native interface asks the
    game for **data** in advance, not for code at that moment.
- **P2. One authority per piece of state** (section 5). A derived structure (area links, visibility leafs, the studio
  hull cache, network frames) is legitimate only if the engine itself derives it at defined points, exactly as the C
  engine does. It is never a second place where a game-visible value lives.
- **P3. Typed values instead of C conventions:**
  - `EntityId`, not `edict_t *`;
  - `StrId` or `&str`, not `string_t`;
  - `ModelIndex` and `SoundIndex`, not `int`;
  - enums for `solid`, `movetype` and message destinations;
  - `Result` where the engine stops the server (`Host_Error`).
- **P4. Explicit context.** Every service is a method on a context the engine lends to the callback. There are no
  globals, no thread-locals in the native path, and no hidden channels.
- **P5. No C ABI, no OS, no transport** in `csrs-game` and `csrs-engine`. `unsafe` stays in `csrs-gamedll` and
  `csrs-abi` (D20).
- **P6. Native and wasm32 are both first-class.** The interface is single-threaded and synchronous, takes time from the
  scheduler, and does no I/O of its own (files come through a resource service that the host fills).
- **P7. Grown from measurement.** A service or event enters `csrs-game` when a measured need (census, call log,
  milestone) or the synthetic game needs it. Everything else stays a logged stub in the adapter.

---

## 5. Ownership: who holds which state

| State | Authority | Where it lives | Who writes | How others see it |
|---|---|---|---|---|
| **Shared entity fields** (the `entvars_t` role: origin, angles, velocity, bounds, solid, movetype, flags, model, animation, render, think time, owner, …) | the **entity store** | native: a `Vec` of typed records owned by the engine (`csrs-engine`); C: edict memory in the C layout, owned by `csrs-gamedll` | the game during its callbacks; the engine in its services and physics | read where they live, at the moment of use; never cached (O2) |
| **Slot bookkeeping**: free flag, serial, free time, area link, visibility leafs and headnode, `num_leafs` | the **engine** | `csrs-engine` (slots), `csrs-world` (area tree, leafs) | the engine only | handles resolve through it; the game cannot write it |
| **Private game state** (the `CBaseEntity` objects, player inventory, round state) | the **game** | native: the game's own storage keyed by `EntityId`; C: `pvPrivateData`, allocated through the adapter for ReGameDLL | the game only | the engine never reads it; bones and abs box get what they need as published data (section 7) |
| **Resources**: precache tables (models, sounds, events, generic), model data (BSP, studio), decal list, user messages, string pool | the **engine** | `csrs-engine`, with `csrs-bsp` and `csrs-world` for model data | the engine, at the game's request (precache, register) | typed indices; read-only views of model data |
| **Simulation state**: server time, frame time, tick count, random generator, cvars, light styles, `force_retouch`, the map name | the **engine** | `csrs-engine` | the engine; cvars also by the game through the service | parameters of the callbacks, or service calls |
| **Client slots**: connection, netchan, userinfo, physics info, command queue, voice masks | the **engine** | `csrs-engine` with the S3 crates | the engine; the game through client services | `ClientId`; the player entity is `EntityId` index = slot + 1 |
| **Network state**: the per-client `entity_state_t` frames, `clientdata`, weapon data, baselines | the **engine** | `csrs-engine`, encoded by `csrs-delta` | filled by the game's network events, quantized only when encoded | derived; **never written back** into the shared fields (D20) |
| **Movement state** for one command (`playermove_t`) | the **engine**, for the duration of the call | built by the engine from the shared fields and client state (`SV_SetupPMove`, `sv_pmove.c:515`), copied back after `PM_Move` as the C engine does | the game's movement code during `player_move` | an explicit argument, not a store |

Rules:
- **O1. One record per slot**, of one type per configuration. Records implement neither `Clone` nor `Copy`, so a second copy
  cannot be made by accident. The spike does this (section 10).
- **O2. No cached copies of shared fields.** The engine reads a field when it needs it. This matters for ReGameDLL, which
  writes `pev` fields directly at any point of its callbacks; the engine sees such a write the next time it reads the
  field. The spike's first fake C game lost an abs box by doing just that (section 10).
  - The values the engine derives at link time (the area tree's copy of the abs box, the visibility leafs) are the
    **engine's own state**. The C engine has them too (`SV_LinkEdict`), with the same staleness rules.
  - **This changes `csrs-world`.** `SvWorld` today keeps a `Body` per entity, a copy of the collision fields, set by
    `set_body`. It must read through a view of the store instead (section 13).
- **O3. Projections for C are one-way and happen at one choke point each** (adapter only):
  - `globalvars_t`: written before each call into ReGameDLL, its inputs (`trace_flags`, `msg_entity`) read at the
    service that consumes them;
  - the `cvar_t` structs ReGameDLL holds pointers to: written whenever the engine changes the cvar;
  - the string base: the engine's pool in C-addressable memory.

  None of these is an authority. Each is written from the engine's value and read back only where the C engine reads
  it.
- **O4. Private data is never the engine's business.** The C engine allocates and frees ReGameDLL's private memory
  (`PvAllocEntPrivateData`, `SV_FreePrivateData`). Natively, the game owns its objects outright. The engine only reports
  that a slot was freed (section 7).

---

## 6. Entity handles, lifetime and stale references

```rust
/// Sketch. The slot (= the protocol's entity number) and its serial at the time the handle was made.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EntityId { index: u16, serial: u32 }   // index < max_edicts (≤ 4096 in the protocol)
pub struct ClientId(u8);                          // slot 0..maxclients; player entity index = slot + 1
```

- **Resolution.** `cx.resolve(e)` returns the slot if it is in use and has the same serial, else `None`. Every service
  that takes an `EntityId` resolves first.
  - A stale handle is a defined outcome: `None`, an error, or no effect, per service. It is never another entity's
    data.
  - The C engine has no such check (`SV_IsValidEdict` tests only the free flag). That is a deliberate deviation for
    native games and is invisible to ReGameDLL (below).
- **Index stability.** The index is the wire entity number (`svc_packetentities`, `MSG_ONE` targets, events), so it is
  kept as the engine assigns it: world 0, clients `1..=maxclients`, then the reuse rule of section 3.3. That includes the
  2-second relaxation, which produces the measured 50 serials on one slot.
- **Entity references inside the shared fields** (`owner`, `aiment`, `groundentity`, `enemy`, …):
  - Natively they are `Option<EntityId>` with serials, so a stale owner is detectable.
  - In the C store they are edict pointers without serials. The C store presents them with the slot's current serial,
    which reproduces C behaviour: a pointer is never stale-checked.
  - So the same engine code (collision filters on `owner`, `FOLLOW` on `aiment`) is exact for ReGameDLL and safe for
    native games [inferred; the spike covers handles, not reference fields].
- **Freeing:**
  - `cx.remove(e)` frees at once (unlink, serial bump, clear), as `pfnRemoveEntity` does. Later handles to the slot are
    stale at once.
  - `FL_KILLME` keeps its deferred meaning (freed at the end of the entity's physics step, touches and thinks
    suppressed), because ReGameDLL depends on it and native games need a "remove after this frame" too.
- **The world and the clients** cannot be removed (refused, logged, as at `sv_game.c:1780-1786`).
- **During iteration** the engine walks slots by index, re-reading the bound, as `SV_Physics` does (section 3.4). An
  entity freed during the frame is skipped when reached. One created during the frame runs in that frame. The spike
  tests both [verified, ran].
- **Native private data and stale handles.** The game keys its objects by `EntityId`, serial included. A notification
  about a freed slot names the old handle, so the game drops exactly the object that belonged to it.
- **ReGameDLL's `EHANDLE`** compares a stored serial with the edict's own `serialnumber`. The C store keeps
  `edict_t.serialnumber` equal to the engine's slot serial, so EHANDLEs keep working (adapter, section 11).

---

## 7. Borrowing and re-entry

### 7.1 The shape

```rust
// Sketch. The server owns the engine parts; the game is a separate value the server never stores.
pub struct Server<S: EntityStore> { engine: Engine<S>, /* scheduler, transport, … */ }
impl<S: EntityStore> Server<S> {
    pub fn tick<G: Game<S>>(&mut self, game: &mut G, now: SimTime, inbox: &mut Inbox) { /* … */ }
}
// Each game call borrows the engine's services for exactly that call.
pub struct Cx<'a, S: EntityStore> { /* &'a mut Engine<S> parts: store, slots, world, resources, rng, out messages */ }
```

- The engine never holds a reference to the game, and the game never stores a reference to the engine. Each callback
  gets `(&mut self, &mut Cx)`, so both mutable borrows are distinct and the borrow checker accepts them. There is no
  `Rc<RefCell<…>>` in the core.
- **The record-across-call rule enforces itself.** Every service that can run hooks, or change links or slots, takes
  `&mut Cx`. A record reference borrowed from the context therefore cannot be held across such a call: it does not
  compile. The spike hit exactly this (`E0503`) while being written (section 10). In the native path, holding a record
  reference while another part of the engine changes the record is ruled out by the type system, not by convention.

### 7.2 Every measured re-entry, and its native treatment

| C re-entry (section 3.2) | Native interface | ReGameDLL through `csrs-gamedll` |
|---|---|---|
| `SetOrigin`/`SetSize`/`SetModel` → `SetAbsBox` | **Hook data.** Each record carries an `AbsBoxRule`, set by the game at spawn: `Standard`, the HLSDK `SetObjectCollisionBox` with its rotated-BSP branch (`dlls/cbase.cpp:783-826`), or `Offsets { mins, maxs }` from the origin, which covers all three ReGameDLL overrides. The engine computes the box itself during the relink, and no game code runs | the nested C call to `SetAbsBox`, as measured, with the context withdrawn (7.3) |
| `RemoveEntity` → `OnFreeEntPrivateData` | **Nothing nested.** The game asked for the removal, so it tidies its own objects before or after calling `remove`. Frees the engine starts itself (`FL_KILLME`, map end) are reported as a top-level notification, `entity_freed(old_id)`, after the physics step | the nested C call, as measured. Its inventory fix-up (writes to the owner's private data) stays inside C |
| `TraceLine` (hitbox) → `SV_StudioSetupBones` | **Hook data and a pure function.** The game publishes bone inputs in the record (`frame`, `sequence`, `controller`, `blending`, `gamestate` exist today; ReGameDLL's private pitch, yaw and gait fields become an `anim` block of the record). Bone setup is a stateless `Bones` object the game gives at init (`csrs_world::studio::Bones`, task 4), called with read access to the store only | the C `SV_StudioSetupBones`, called through the blending interface the adapter got from `Server_GetBlendingInterface` |
| `SV_LinkEdict(…, true)` → `Touch`, from inside a service (`WalkMove`, `MoveToOrigin`; unused) | **Not offered as such.** A native movement service returns the contacts, and the game dispatches them itself. Added only when a measured need appears | slots stay logging stubs until a session calls them (P7) |
| `PM_Move` → `playermove_t` callbacks → bones | **Explicit.** `player_move(&mut self, cx, client, &mut PlayerMove)`. The game runs `csrs_pmove::pm_move` with a `World` that the context lends (section 14, 5b). Bones go through the same `Bones` object | the C `PM_Move` with C callbacks: adapter trampolines over the same engine world |

The result: **a native game is never re-entered**. Everything the C engine does by calling game code in the middle of a
service is either data the game published earlier or a notification delivered at top level. This follows the measured
fact that both re-entered C functions are pure or local (3.2), and it is what makes `&mut self` callbacks possible
without interior mutability.

### 7.3 Rules

- **R1.** No engine reference to a record lives across a call into game code, hooks included. Natively the borrow checker
  enforces this. In the adapter it is the rule that makes C writes through raw pointers sound (section 11).
- **R2.** Native services never call game events. Results come back to the caller.
- **R3.** Hooks, where they run code at all (`Bones`), get read access to the store and to model data only. They cannot
  reach mutating services: the type of their context does not offer them.
- **R4.** *(Superseded 2026-12-13 by section 20, D26.)* Was: in the adapter, a C hook that tries to call the engine is
  refused. Now: the context is **lent down**. A C hook gets a reborrow of the engine's context, published for that call
  only; a trampoline takes it while in use. ReGameDLL's source does call the engine from `OnFreeEntPrivateData`
  (review H2), and 6c needs `pfnRunPlayerMove`.
- **R5.** Notifications (`entity_freed`) are queued and delivered at the next top-level point, in the order they
  happened, before the next event for any entity.
- **R6.** The engine iterates slots by index and re-checks each slot after every game call. It never holds an iterator
  over the store across a game call.

---

## 8. Engine services (game to engine)

All are methods on `Cx`, grouped in sub-objects so signatures stay short. Each line names the C slots it replaces
(section 3.1). Names are sketches.

**Entities**
```rust
fn create(&mut self, class: ClassId) -> Result<EntityId, Full>;       // SV_AllocEdict + class (native: game's factory)
fn remove(&mut self, e: EntityId);                                     // RemoveEntity
fn ent(&self, e: EntityId) -> Option<&S::Rec>;  fn ent_mut(&mut self, e: EntityId) -> Option<&mut S::Rec>;
fn set_origin(&mut self, e: EntityId, o: Vec3); fn set_size(&mut self, e: EntityId, mins: Vec3, maxs: Vec3);
fn set_model(&mut self, e: EntityId, m: ModelIndex);                   // SetModel: also sets bounds from the model
fn drop_to_floor(&mut self, e: EntityId) -> DropResult;                // DropToFloor
fn find_by_field(&self, after: Option<EntityId>, f: StrField, v: &str) -> Option<EntityId>; // FindEntityByString
fn find_in_sphere(&self, after: Option<EntityId>, c: Vec3, r: f32) -> Option<EntityId>;     // FindEntityInSphere
```
`IndexOfEdict`, `PEntityOfEntIndex`, `EntOffsetOfPEntity` and `PEntityOfEntOffset` have no native counterpart: a handle is
already the index.

**Collision** (wrapping `csrs_world::SvWorld`, task 4)
```rust
pub struct TraceOptions { pub ignore: IgnoreMonsters, pub skip: Option<EntityId>, pub simple_box: bool, pub game_flags: u32 }
fn trace_line(&mut self, from: Vec3, to: Vec3, o: TraceOptions) -> Trace;          // TraceLine
fn trace_hull(&mut self, from: Vec3, to: Vec3, hull: HullKind, o: TraceOptions) -> Trace; // TraceHull
fn trace_model(&mut self, from: Vec3, to: Vec3, hull: HullKind, e: EntityId) -> Option<Trace>;
fn trace_texture(&self, e: EntityId, from: Vec3, to: Vec3) -> Option<TextureName>;
fn point_contents(&self, p: Vec3) -> Contents;                                    // PointContents
// Trace { all_solid, start_solid, in_open, in_water, fraction, end, plane, hit: Option<EntityId>, hitgroup }
```
- `trace_flags` becomes `TraceOptions`. `simple_box` is the engine's `FTRACE_SIMPLEBOX`. `game_flags` carries
  ReGameDLL's own bits, which the engine ignores (3.5) but keeps for the adapter's projection.
- These take `&mut self` because a hitbox trace updates the studio hull cache and calls `Bones`.

**Visibility** (new in `csrs-world`, step 5c)
```rust
fn fat_pvs(&mut self, org: Vec3) -> VisSet;  fn fat_pas(&mut self, org: Vec3) -> VisSet;  // SetFatPVS, SetFatPAS
fn check_visibility(&self, e: EntityId, set: &VisSet) -> bool;                          // CheckVisibility
```
`VisSet` is an engine-owned bit set with a lifetime or a generation, not a raw `byte *`.

**Resources**
```rust
fn precache_model(&mut self, path: &str) -> Result<ModelIndex, PrecacheError>;   // PrecacheModel (load phase only)
fn precache_sound(&mut self, path: &str) -> Result<SoundIndex, PrecacheError>;   // PrecacheSound
fn precache_event(&mut self, path: &str) -> Result<EventIndex, PrecacheError>;   // PrecacheEvent
fn precache_generic(&mut self, path: &str) -> Result<(), PrecacheError>;         // PrecacheGeneric
fn model_index(&self, path: &str) -> Option<ModelIndex>;                         // ModelIndex
fn model_info(&self, m: ModelIndex) -> ModelInfo;                                // ModelFrames, bounds, type
fn studio(&self, m: ModelIndex) -> Option<&StudioModel>;                         // GetModelPtr, typed
fn decal_index(&self, name: &str) -> Option<DecalIndex>;                         // DecalIndex
fn load_file(&self, path: &str) -> Option<Arc<[u8]>>;                            // LoadFileForMe / FreeFile
```
- The phase rule of the C engine (precache only during load) becomes a `Result`.
- `load_file` reads through the host's resource provider, so wasm and native hosts supply files their own way (P6).
- `StudioModel` grows from `csrs-world`'s subset parser as the game needs fields (sequences, events, attachments).

**Sound, events, light**
```rust
fn emit_sound(&mut self, e: EntityId, ch: Channel, s: SoundIndex, vol: Volume, attn: Attenuation, f: SoundFlags, pitch: Pitch);
fn ambient_sound(&mut self, at: Vec3, s: SoundIndex, vol: Volume, attn: Attenuation, f: SoundFlags, pitch: Pitch);
fn playback_event(&mut self, ev: EventArgs);      // PlaybackEvent, typed args instead of 12 positional ones
fn light_style(&mut self, style: u8, pattern: &str);
```
The C slots take sample names; the adapter maps names to indices with the precache table, as the engine does.

**Messages**
```rust
pub enum Dest { All, AllReliable, One(ClientId), OneUnreliable(ClientId), Pvs(Vec3), Pas(Vec3), PvsReliable(Vec3), PasReliable(Vec3), Init, Spec }
fn register_message(&mut self, name: &str, size: MsgSize) -> UserMsgId;           // RegUserMsg
fn send(&mut self, dest: Dest, msg: UserMsgId, payload: &MsgBuf);                 // MessageBegin..Write*..MessageEnd
fn send_engine(&mut self, dest: Dest, msg: EngineMsg, payload: &MsgBuf);          // svc_* the game may send (temp entities, …)
```
- The payload is the protocol's byte layout (the client decodes it), built with a writer that reuses `csrs-msg`. It is
  protocol, not transport. The engine routes by `Dest` and the transport never appears.
- Typed message structs (`TextMsg`, `Money`, …) belong to the game's own crate.

**Time and randomness**
```rust
fn time(&self) -> f32;  fn frame_time(&self) -> f32;  fn tick(&self) -> u64;       // globals->time, ->frametime
fn random_long(&mut self, lo: i32, hi: i32) -> i32; fn random_float(&mut self, lo: f32, hi: f32) -> f32;
```
- Simulation time is the tick count times the interval (`legacy-to-modern.md` rows 5 and 12). The wall clock is only
  for scheduling.
- The engine's generator follows Xash3D's algorithm (`common.c`, seeded from `time(NULL)` on first use,
  `docs/calllog-format.md`), with an explicit seed instead of the clock. The game sees the same distribution, and runs
  are reproducible in tests [inferred: the algorithm is to be ported and checked against the call log's results in 5c].

**Cvars and commands**
```rust
fn cvar_register(&mut self, def: CvarDef) -> CvarId;   fn cvar(&self, id: CvarId) -> CvarValue;  // CVarRegister, CVarGet*
fn cvar_set(&mut self, id: CvarId, v: CvarValue);      fn cvar_find(&self, name: &str) -> Option<CvarId>;
fn add_server_command(&mut self, name: &str, cmd: CommandId);   // AddServerCommand: the engine calls game.server_command(cmd)
fn server_command(&mut self, line: &str);                       // ServerCommand / ServerExecute
```
`Cmd_Argv` and `Cmd_Argc` disappear: `client_command` and `server_command` events receive the parsed arguments (a
`&[&str]` made with `csrs-text`'s tokenizer).

**Clients**
```rust
fn userinfo(&self, c: ClientId, key: &str) -> Option<&str>;   fn set_userinfo(&mut self, c: ClientId, key: &str, v: &str);
fn physinfo(&self, c: ClientId) -> &str;  fn set_physinfo(&mut self, c: ClientId, key: &str, v: &str);
fn user_id(&self, c: ClientId) -> i32;    fn auth_id(&self, c: ClientId) -> &str;
fn set_max_speed(&mut self, c: ClientId, v: f32); fn set_view(&mut self, c: ClientId, e: EntityId);
fn voice_listen(&mut self, rx: ClientId, tx: ClientId, on: bool); fn can_skip(&self, c: ClientId) -> bool;
```
- `GetInfoKeyBuffer`, `InfoKeyValue`, `SetKeyValue` and `SetClientKeyValue` collapse into the two userinfo calls.
- `ForceUnmodified` (consistency checks) becomes a resource flag.

**Environment and logging.**
- `is_dedicated()` is always true.
- `IsCareerMatch` is answered by the adapter as a constant and is not offered natively.
- `CheckParm` reads the server's own options.
- `ServerPrint` and `AlertMessage` become `log(level, …)`.

**Math.** `MakeVectors` and `VecToAngles` are pure functions from `csrs-math` and need no engine. The adapter still
writes `v_forward`, `v_right` and `v_up` into `globalvars_t`.

---

## 9. Game events (engine to game)

```rust
// Sketch. The trait a game implements; every method has the engine's context.
pub trait Game<S: EntityStore> {
    // Load and lifecycle
    fn init(&mut self, cx: &mut Cx<S>);                                        // GameInit, RegisterEncoders, PM_Init
    fn hull_bounds(&self, hull: HullKind) -> Option<(Vec3, Vec3)>;             // GetHullBounds (pure)
    fn create(&mut self, cx: &mut Cx<S>, class: &str) -> Option<ClassId>;      // dlsym on the class name, natively a factory
    fn key_value(&mut self, cx: &mut Cx<S>, e: EntityId, key: &str, value: &str) -> bool;
    fn spawn(&mut self, cx: &mut Cx<S>, e: EntityId) -> SpawnResult;
    fn activate(&mut self, cx: &mut Cx<S>, max_clients: u8);                   // ServerActivate
    fn deactivate(&mut self, cx: &mut Cx<S>);  fn shutdown(&mut self);         // ServerDeactivate, GameShutdown
    // Simulation
    fn start_frame(&mut self, cx: &mut Cx<S>);
    fn think(&mut self, cx: &mut Cx<S>, e: EntityId);
    fn touch(&mut self, cx: &mut Cx<S>, e: EntityId, other: EntityId, contact: &Trace); // trace was a global
    fn use_(&mut self, cx: &mut Cx<S>, e: EntityId, activator: EntityId);
    fn blocked(&mut self, cx: &mut Cx<S>, e: EntityId, other: EntityId);
    fn entity_freed(&mut self, cx: &mut Cx<S>, old: EntityId);                 // notification (7.2)
    // Clients
    fn client_connect(&mut self, cx: &mut Cx<S>, c: ClientId, name: &str, addr: &PeerLabel) -> Result<(), Reject>;
    fn client_put_in_server(&mut self, cx: &mut Cx<S>, c: ClientId);
    fn client_disconnect(&mut self, cx: &mut Cx<S>, c: ClientId);
    fn client_command(&mut self, cx: &mut Cx<S>, c: ClientId, args: &[&str]);
    fn userinfo_changed(&mut self, cx: &mut Cx<S>, c: ClientId);
    fn server_command(&mut self, cx: &mut Cx<S>, cmd: CommandId, args: &[&str]);
    // One user command (order of section 3.4)
    fn cmd_start(&mut self, cx: &mut Cx<S>, c: ClientId, cmd: &UserCmd, seed: u32);
    fn pre_think(&mut self, cx: &mut Cx<S>, c: ClientId);
    fn allow_lag_compensation(&self) -> bool;
    fn player_move(&mut self, cx: &mut Cx<S>, c: ClientId, pm: &mut PlayerMove);
    fn post_think(&mut self, cx: &mut Cx<S>, c: ClientId);
    fn cmd_end(&mut self, cx: &mut Cx<S>, c: ClientId);
    // Network frame: the game's own state may change, the simulation may not (NetCx: queries only)
    fn setup_visibility(&mut self, cx: &mut NetCx<S>, viewer: ClientId) -> ViewPoint;
    fn add_to_full_pack(&mut self, cx: &mut NetCx<S>, viewer: ClientId, e: EntityId, vis: &VisSet) -> Option<EntityState>;
    fn client_data(&mut self, cx: &mut NetCx<S>, c: ClientId) -> ClientData;
    fn weapon_data(&mut self, cx: &mut NetCx<S>, c: ClientId) -> Option<WeaponData>;
    fn baseline(&mut self, cx: &mut NetCx<S>, e: EntityId) -> Option<EntityState>; // CreateBaseline, CreateInstancedBaselines
    fn description(&self) -> &str;                                            // GetGameDescription
}
```

Of the 55 C game functions:
- **Kept:** the 29 measured ones and the 5 browser-only ones, merged where they always run together (`GameInit` with
  `RegisterEncoders` and `PM_Init`; the two baseline calls).
- **Dropped:**
  - `SetAbsBox` and `OnFreeEntPrivateData`, replaced by hook data and the notification;
  - save and restore (single-player only);
  - `Sys_Error`;
  - `ShouldCollide`, `CvarValue`, `CvarValue2` (null in ReGameDLL);
  - the spectator and `ConnectionlessPacket` functions;
  - `PM_FindTextureType` (internal to movement);
  - `InconsistentFile`.

  Any of them comes back if a measurement shows a need (P7).
- **Network events cannot change the simulation.** `AddToFullPack` and the other network events get a `NetCx`: reads
  of the shared fields, visibility, and collision queries, but no service that changes the simulation (no field
  writes, no create or remove, no messages, no random numbers). They keep `&mut self`, because ReGameDLL's need it
  [verified, `dlls/client.cpp`]:
  - `AddToFullPack` keeps a per-client "recently in PVS" table in the game's own memory (`MarkEntityInPVS`, `:4551`,
    called at `:4754-4762`);
  - with the `player_occlusion` cvar on, it traces lines to decide whether a player is hidden (`IsPlayerOccluded`,
    `:4657`ff., through `FVisible`);
  - with a viewer `groupinfo`, it sets the engine's group trace mask (`UTIL_SetGroupTrace`, `:4775`; `SetGroupMask`
    was never called in the census).

  The network frame therefore depends on the simulation state and the game's own state, and changes nothing the next
  tick reads except those. In the adapter, C is unchecked; the call log of a browser session (task 6) shows whether
  ReGameDLL writes shared fields there.
- **A default implementation** of the network events, the HLSDK's mapping from shared fields to `EntityState`, lives in
  `csrs-game` as library code, so a simple native game need not write it.

---

## 10. The spike: one engine core, two kinds of game

`experiments/game-interface-spike/` (README there) answers the riskiest assumption D21 added: one interface serving a C
game that writes into C memory and a native game with typed state, without copying every entity every frame.

**What it is:**
- An engine core generic over `EntityStore`, with no `unsafe`: slots, serials, the reuse rule, services, and a frame
  that thinks in slot order.
- A native game: typed records in a `Vec`, private state keyed by handle, pure hooks.
- A C-style game: `extern "C"` tables, raw record pointers, private data keyed by address, fields written in place,
  re-entry through the engine table.
- The adapter between the C-style game and the engine: a fixed-capacity C-layout store, the active context published
  as a scoped raw pointer during C calls, trampolines, and hooks run with the context withdrawn.

**Results** (2026-12-11) [verified, ran]:
- **The two games end equal.** 6 of 6 tests pass on x86_64 and i686, and Clippy is clean on both with `-D warnings`.
  The library builds for `wasm32-unknown-unknown`. The same engine code drives both games to the same final state and
  the **same call structure**: depth and service of every engine step, including the measured shapes
  `think > set_origin > abs_box` and `think > remove > on_free`.
- **One copy.** Records are not `Clone`; the engine reads fields where they live.
- **The borrow checker enforces R1.** Writing the native game, `cx.time` could not be read while a record from
  `cx.ent_mut` was held (`E0503`). The fix was to read first and borrow second: the discipline the C engine follows by
  convention.
- **Handles.**
  - Stale handles never resolve, also after the slot is reused.
  - Reuse follows the engine's rule: at once during the first 2 s, else after 0.5 s.
  - An entity created in a frame thinks in that frame.
- **Re-entry from a hook is refused.** A C abs-box hook that calls the engine is refused and counted (R4).

**What it taught:**
1. **The C store must be fixed-capacity.** C keeps record pointers, so records may never move. The adapter allocates
   `max_edicts` records once, as Xash3D does. Only the native store may grow.
2. **Direct field writes are invisible until the next read.** That is why O2 is a rule. The first fake C game wrote
   `mins`/`maxs` directly instead of calling `SetSize` and never got an abs box.
3. **The adapter's soundness argument is small.** C writes through raw pointers derived from the store's base. Rust
   references to records exist only between C calls. The context is reached from trampolines only while the adapter
   call that published it is on the stack.

**Limits:**
- The "C" game is Rust with `extern "C"` functions, not the i386 ReGameDLL. Task 6 and M1 test the real one.
- Not run under Miri in 5a. **Run in 5b** (G8 approved): Miri found undefined behaviour in the adapter's store
  pointer, now fixed (section 17.4, `experiments/miri/`).
- The spike does not cover entity references inside fields, messages or traces: those are mechanical extensions,
  checked in 5b.

---

## 11. `csrs-gamedll`: translating between the native interface and ReGameDLL

*As built after task 6b-R, section 20 supersedes this section where they differ: records cover `entvars_t` only,
the memory is a jointly owned `CHeap`, the context is lent down to nested hooks instead of withdrawn, the game's
`SetAbsBox` and `OnFreeEntPrivateData` run through `CGame::legacy_hooks()` rather than store hooks, and D24 is
accepted with modifications (20.5). The table below is the 6b design.*

`csrs-gamedll` implements the native traits **towards the engine** (`EntityStore` as `CEdictStore`, `Game`, the bones
hook) and the C tables **towards ReGameDLL**. The engine sees only the native side (D21 exit criterion: `csrs-engine`
does not depend on `csrs-abi`).

| Native concept | C side in the adapter |
|---|---|
| `EntityStore` | `CEdictStore`: `max_edicts` × `edict_t` in one fixed allocation (i386 layout from `csrs-abi`). Accessors read and write `entvars_t` fields in place. `EntityId` ↔ `edict_t *` by index arithmetic. `edict_t.serialnumber` and `free` mirror the engine's slot, written at alloc and free |
| `EntityId` in fields (`owner`, …) | edict pointers; read as the slot with its current serial (section 6) |
| `StrId` | `string_t`, an offset from `pStringBase` (D24, proposed): the store keeps the string pool in an arena that `pStringBase` points at, and a `StrId` is the offset itself. `MAKE_STRING` offsets into the game's own data also work, because only the adapter turns them into text, through the library's readable segments [verified in task 6b: ReGameDLL defines `USE_QSTRING` (`regamedll/CMakeLists.txt:386`), which on 32-bit makes `string_t` an unsigned offset and `MAKE_STRING` a pointer difference (`dlls/qstring.h:34-41`, `:76-89`); M1 reads every such name] |
| `Game` events | calls through `DLL_FUNCTIONS`/`NEW_DLL_FUNCTIONS`, each wrapped in the scoped-context pattern of the spike |
| `create(class)` | `dlsym` of the class name in `cs_server.so`, then `PvAllocEntPrivateData` from inside the class function (3.3) |
| hook data: `AbsBoxRule` | not used: the C `SetAbsBox` is called on every relink, nested, context withdrawn |
| notification `entity_freed` | not used: `OnFreeEntPrivateData` is called nested inside the free, as measured |
| `Bones` | `Server_GetBlendingInterface` (`dlls/animation.cpp:527`), the C `SV_StudioSetupBones`; the adapter supplies the engine studio API and the rotation and bone matrices it asks for |
| `TraceOptions` | built from `globalvars_t.trace_flags` at the trace; the global is reset to 0 after it (3.5) |
| `Touch(…, contact)` | the contact written into the `trace_*` globals before the call |
| time, frame time, map name, … | written into `globalvars_t` before every call into C (O3) |
| `CvarId` | `cvar_t` structs in adapter memory, which ReGameDLL holds pointers to (`CVarRegister`, `CVarGetPointer`), written whenever the engine's value changes (O3) |
| `send(dest, msg, payload)` | `MessageBegin`, the 8 `Write*` and `MessageEnd` collected into one payload, then one call |
| `studio(m)` | `GetModelPtr`: the raw `.mdl` bytes kept alive at a stable address, because ReGameDLL reads them directly (`BUILD-PLAN.md` S4 risks) |
| `player_move` | `playermove_t` in adapter memory (325,072 bytes on i386), filled from the engine's `PlayerMove`. Its callbacks are trampolines into the engine's `PmWorld`; ReGameDLL's own `PM_Move` runs, and the result is copied back |
| unused slots | logging stubs that fail loudly and return zero. Measured in 6b: **62 of 159** implemented, 42 of them called during M1's map load, 97 stubs (none called) |
| index conversions, `IsCareerMatch` | answered inside the adapter, never reaching the engine |

**Soundness rules for the adapter** (from the spike):
- edict memory is never behind a Rust `&mut` while C runs;
- the active context is a scoped raw pointer, restored on return, null during hooks;
- one thread.

The real adapter adds:
- `catch_unwind` at every trampoline, because a panic must not unwind into C;
- a check that every pointer ReGameDLL passes in falls inside the edict block.

The adapter runs only in the i686 process that can load `cs_server.so`. It is never part of the wasm build.

---

## 12. `csrs-game-synth`: native Rust execution without ReGameDLL

**Purpose.** Prove the interface by using it, in Rust only, before the adapter exists, and keep proving it after. It is a
test game, not a rules port (D21: no S5 work).

**Contents** (each item exercises one part of the interface):

| Item | Exercises |
|---|---|
| a `worldspawn` and `info_player_start` from a real map's entity lump (`csrs-bsp`) | load order, `create`/`key_value`/`spawn`, `StrId`, precache phase |
| a player that joins, spawns and walks, ducks and jumps through `csrs-pmove` | clients, the command sequence, `player_move` with the `World` adapter (5b), user messages |
| a `func_door` (`MOVETYPE_PUSH`) opened by `use_` | push physics, `think` timing, `blocked`, brush-model collision |
| a dropped item (`MOVETYPE_TOSS`) with `AbsBoxRule::Offsets` (the `CWeaponBox` rule) | toss physics, touch, hook data, `remove`, stale handles |
| a trigger (`SOLID_TRIGGER`) that counts touches | area tree, touch dispatch with the contact |
| a precache list (models, sounds, an event) | resources, indices, the load-phase rule |
| a hitbox target with published bone inputs and a stateless `Bones` | bones as hook data, hitgroups (task 4 code reached natively) |
| an entity that removes itself in `think`, and one freed by `FL_KILLME` | removal paths, `entity_freed` |

**Tests:**
- **Scripted scenarios** with an in-memory transport: inputs (commands at ticks) in, a deterministic record out (state
  hashes per tick, the event sequence). The same seed gives the same record [inferred design; the spike's tests are the
  model].
- **Call-structure comparison with ReGameDLL.** The engine writes its own call log in `csrs-calllog` form (event and
  service names, depth). For the shared shapes (map-load order, the per-command sequence, a removal during `Spawn`),
  the synthetic game's structure is compared with the recorded ReGameDLL logs. A shape test, not a value test, since
  the games differ.
- **Interface invariants as tests:**
  - stale handles never resolve;
  - no re-entry into the native game (a debug assertion in the engine);
  - notification order;
  - created-in-frame runs in frame.
- **Native and wasm32.** The scenario runs natively and as `wasm32-unknown-unknown` under Node, with equal per-tick
  hashes (the `experiments/world-wasm` method).
- **Movement parity.** The synthetic player's `pm_move` calls go through the engine's `World` adapter. The S2 `pm-replay`
  corpus run through the same adapter gives the same bits as through the recorded callbacks.
- **Fuzzing.** One target feeds random command streams and entity actions (create, remove, set fields) through the
  interface and checks the invariants.

`csrs-game-synth` depends on `csrs-game`, `csrs-pmove` and `csrs-math` only. No C, no `unsafe`, no OS.

---

## 13. Changes this needs in existing crates

1. **`csrs-world`: read entity fields through the store, drop the `Body` copy** (O2).
   - Today `SvWorld` owns `bodies: Vec<Option<Body>>`, set by `set_body` (`crates/csrs-world/src/sv.rs:26-53`,
     `:227-237`).
   - It becomes a trait the store implements (`BodyView`: the 20 fields `Body` has today, read on demand), passed to
     every query and link.
   - `SvWorld` keeps only what the engine derives: the area tree, the studio hull cache, the settings.
   - `world_parity` implements the trait over decoded snapshots, so the 483,034-query oracle runs unchanged before and
     after the change. That is the check.
2. **`csrs-world`: PVS/PAS.**
   - The PAS (PHS) derivation at load (`Mod_CalcPHS`, `mod_bmodel.c:3651`).
   - The point leaf, fat PVS/PAS (`Mod_FatPVS`, `:1203-1227`, with its merge and `fullvis` flags), the entity leafs
     and headnode at link time (`SV_FindTouchedLeafs`, `sv_world.c:581`), and `CheckVisibility`
     (`sv_game.c:4297`ff.).
   - Bit for bit, oracle first (section 14).
3. **`csrs-world::studio::Bones`: an `EntityId` and a read view.** The request carries `edict: Option<u32>`
   (`crates/csrs-world/src/studio.rs`). It becomes `Option<EntityId>` and gets read access to the store, so a native
   `Bones` can read the published bone inputs.
4. **`csrs-pmove::World`: kept, with a pointer-free path added later if needed.**
   - The trait passes the C struct (`PlayerMove` is `playermove_t`) and raw pointers (`HullRef.ptr`, model
     `*mut c_void`, `load_file`'s buffers), and its `Callbacks` implementation is the crate's only `unsafe`
     (`crates/csrs-pmove/src/world.rs`).
   - The native adapter needs no `unsafe`: it encodes model and hull references as integer tokens in those pointer
     fields (`ptr::without_provenance_mut`) and never dereferences them [inferred; checked in 5b by the `pm-replay`
     corpus].
   - A cleaner, pointer-free trait is a later refactor that needs the S2 parity rerun; it is not needed for task 5.
5. **Where the `World` adapter lives:** not in `csrs-world`. **As built in 5b: in its own crate, `csrs-pmove-world`**,
   not in `csrs-engine` as first proposed, because D21's exit criterion forbids `csrs-engine` to depend on
   `csrs-abi`, and `csrs-pmove` brings it in. The engine reaches movement only through the game's `player_move`
   event; the game crate that wants `csrs-pmove` depends on `csrs-pmove-world` (section 17.6). The reasons below
   still hold for keeping it out of `csrs-world`:
   - The adapter needs `csrs-pmove`, which brings in `csrs-abi`. `csrs-world`'s rule is "no C ABI here"
     (`crates/csrs-world/src/lib.rs`).
   - Building `PlayerMove` from the shared fields and client state (`SV_SetupPMove`) is engine work anyway.
   - This moves one line of the `BUILD-PLAN.md` crate table, which put "a native `csrs_pmove::World` backend" in
     `csrs-world`; recorded as a decision for review (section 15).

---

## 14. Task 5 implementation steps, refined (PVS/PAS and the `csrs_pmove::World` adapter placed)

Each step ends with a measured check, a commit, and the docs updated. Oracle first wherever the C engine defines the
answer.

**5b. `csrs-game` and `csrs-game-synth`, first slice.** *Done 2026-12-11; results in section 17 and
`docs/s4-results.md`, task 5b.*
- **`csrs-game`**: handles, the `EntityStore` and record traits, the native typed record, `Cx` with entity, collision,
  resource and time services, the `Game` trait with the load, frame and entity events. Grown only as the synthetic game
  needs it (P7).
- **A minimal `csrs-engine`**: slots with the reuse rule, the store, a load sequence and the physics frame for
  `NONE`/`NOCLIP`/`TOSS`/`PUSH`. The scheduler and transport come in 5c.
- **`csrs-world` refactor** (section 13, items 1 and 3): `BodyView` instead of `Body`; `Bones` with `EntityId`.
  - Check: `world_parity` on the five `-bones` sessions, still 483,034 equal and 0 deferred.
- **The `csrs_pmove::World` adapter in `csrs-engine`** over `csrs_world::PmWorld`.
  - Check: the S2 `pm-replay` corpus through the adapter instead of the recorded callbacks, bit for bit, and the
    `sse2full-cov-*` movement queries through it.
- **Check:** the synthetic game loads a real map's lump, spawns, runs a scripted walk and a door, natively and on
  `wasm32-unknown-unknown`, with equal per-tick hashes. The interface invariants are tests. A shape comparison with the
  ReGameDLL call log for map load and removal during `Spawn`. No `unsafe` in `csrs-game`, `csrs-engine` or
  `csrs-game-synth`.

**5c. Engine core, complete for M1 and M2.** *In progress (2026-12-11), in committed parts; results in `docs/s4-results.md`, task 5c.
Part 1, PVS/PAS oracle first, is done: `csrs_world::vis`, strict parity on five maps, `Context::fat_set` and
`Context::check_visibility`.*
- **Engine parts:**
  - the `Server` with strings, precache tables, cvars and commands;
  - the scheduler `tick(now, inbox)` with an accumulator (tick rate 100 unless measurement says otherwise), simulation
    time as tick count × interval;
  - `Transport` with an in-memory backend and WebSocket (`/ws`, binary frames, `/healthz`, the 60 s idle rule);
  - client slots on the S3 crates; the command sequence of 3.4.
- **Entity physics** for the move types CS uses: `TOSS`/`BOUNCE`, `PUSH`, `FOLLOW`, `NOCLIP`, checked against the call
  log's `SetAbsBox` lines (they carry origin and velocity after every relink).
- **The random generator** ported from Xash3D's and checked against the call log's `RandomLong`/`RandomFloat` results
  once seeded the same. *Done early, in 5b (section 17.7).*
- **PVS/PAS in `csrs-world`, oracle first:**
  1. Extend the spy's random-query driver (2c) to ask `pfnSetFatPVS`, `pfnSetFatPAS` and `pfnCheckVisibility` at
     generated points, and to record each linked entity's leafs and headnode next to `AREA_LINKS`.
  2. Port `Mod_CalcPHS`, `Mod_FatPVS` with its merge and `fullvis` rules, `SV_FindTouchedLeafs` and `CheckVisibility`.
  3. Strict parity on the five maps, plus a fuzz case and a wasm32 build check.

  This comes before M2 because `AddToFullPack` (228,085 `CheckVisibility` calls in `session4`) and the `MSG_PVS`/`PAS`
  destinations depend on it.
- **Check:** the synthetic game played by one scripted in-memory client, then by the unmodified browser client over
  WebSocket (sign-on, spawn, walk). The capture passes the S3 verifiers. This is M2's shape on the native path, before
  the adapter.

**6. `csrs-gamedll`** (unchanged in aim; the design is section 11).
- `CEdictStore`, the scoped context, the 77 measured slots in census order, the rest as logging stubs, the blending
  interface, `playermove_t` trampolines.
- Check: M1 (the call log of a Rust-hosted map load matches the C engine's), then M2-M4 as planned.

---

## 15. Decisions for review

*All eight approved on 2026-12-11. G5 is implemented as a separate crate (section 13, item 5); G8 was done in 5b
rather than task 6, on the spike.*

| # | Question | Recommendation |
|---|---|---|
| G1 | Engine generic over the store (static dispatch, two instantiations) or `dyn EntityStore`? | **Generic.** Field access is the hottest path, and only two stores exist. `dyn` stays possible later for tools |
| G2 | Native record: one flat struct with the `entvars_t` fields the engine uses, or several component structs (kinematics, collision, render, animation)? | **One flat record first**, with typed fields and grouped accessors. Split only if the synthetic game shows a reason. Components bring no gain while the engine reads them all in one place |
| G3 | Re-entry: hook data plus notifications (no native re-entry) as in section 7, or allow nested events with interior mutability? | **Hook data and notifications.** Measured re-entry is pure or local (3.2), so nothing is lost, and the borrow checker then guards the whole core |
| G4 | Stale handles: checked natively (`None`), unchecked for C (current serial)? | **Yes**, as section 6 |
| G5 | The `csrs_pmove::World` adapter in `csrs-engine` instead of `csrs-world` (changes one row of the crate table)? | **Yes** (section 13, item 5) |
| G6 | `csrs-game` dependencies: types from `csrs-math` and `csrs-world` (traces, contents, studio types) rather than its own copies? | **Yes.** Both are pure Rust with no C ABI. Avoiding duplicate trace types matters more than a zero-dependency interface crate |
| G7 | Engine random generator: the Xash3D algorithm with an explicit seed? | **Yes**, so ReGameDLL sees the same distribution and tests are reproducible |
| G8 | Miri on the adapter's pattern (the spike, later `csrs-gamedll`'s tests)? It needs `rustup component add miri` inside a container, with the network | **Recommended for task 6.** It is a toolchain component in a container, not a system package, but it needs the network and your approval |

---

## 16. Open coverage items carried forward

- **Shield-equipped players** (task 4g). No recording has a player with a shield, so the shield branch of the
  hitbox rule (all 21 hitboxes traced) is untested against the engine. It stays open until a session with a shield
  (M3, or a scripted buy) can be recorded with the bones oracle.
- **Warm studio cache** (task 4g). Accepted as documented. The engine's hitbox cache may hold entries from before a
  recording; the replay's ordering check allows one extra bone call per earlier unseen request.
- **Browser-only paths** (2b). `SetupVisibility`, `AddToFullPack`, `UpdateClientData`, `GetWeaponData`, `ModelIndex`,
  `PlaybackEvent`, `TraceTexture` and `SetFatPVS`/`PAS` are typed in the call log but recorded only by browser
  sessions. The PVS oracle of 5c covers the engine side; M2 covers the rest.
- **Shared-field writes in ReGameDLL's network events** (section 9). Its game-private writes are known; whether it
  writes shared fields there is checked in task 6, with the call log on a browser session.

---

## 17. Task 5b: the first native slice, and the rules it fixed

Implemented 2026-12-11 after review. Measurements and checks are in `docs/s4-results.md`, task 5b; this section
records the rules the code now follows, one per requirement of the review, with where each is enforced and tested.

### 17.1 Direct field writes: spatial index, bounds, relinking, caches (rule F1) [verified, code and tests]

A record setter is a plain write: it takes effect at the next read of that field, by anyone, and does nothing
else. This is the C engine's behaviour (ReGameDLL writes `pev` fields all the time; the engine sees them when it next
reads them), stated instead of left implicit (`crates/csrs-game/src/record.rs`, module doc):

| What | When it changes |
|---|---|
| the field itself | at once; the next read sees it |
| `absmin`/`absmax` | only at a link, computed from the record's `AbsBoxRule` and the fields **of that moment** (`SV_LinkEdict` calls `SetAbsBox` there, `sv_world.c:625`ff.) |
| the area-tree placement | only at a link: `set_origin`, `set_size`, `set_model`, `link`, the physics step, a movement command. Until then the entity stays in the node its last link chose |
| collision queries | read `origin`, `angles`, `mins`, `maxs`, `solid`, `skin`, `owner`, `flags`, the model and the bone inputs from the record **at the query** (`csrs-world`'s `Entities` view; `crates/csrs-engine/src/view.rs`), so a write is seen by the next trace of an entity the area tree already reaches |
| the studio hull cache | never invalidated, keyed (`Mod_HullForStudio`): model, frame, sequence, angles, origin, size, controllers, blending, compared exactly. `gamestate` and private bone state are not in the key, as in C (`docs/s4-results.md` 4f item 7), so a native `Bones` must derive bones from published fields only |
| touch dispatch | only at the engine's own links with touch (physics and commands), never from a service (17.2) |

Test: `direct_field_writes_follow_rule_f1` (`crates/csrs-game-synth/tests/lifecycle.rs`) moves a solid box by a plain
write, checks that its abs box and area placement wait for a link (a trace at the new place misses before the link
and hits after it), then changes the `AbsBoxRule` and checks it is read at the next link only.

### 17.2 Deferred notifications and precomputed inputs keep the simulation's timing [verified, code and tests]

G3 replaces the C engine's nested calls into the game with data the engine evaluates itself and notifications it
delivers later. Each replacement is placed so that no state the game or engine can observe moves in time:

- **Abs box rule** (replaces `SetOrigin > SetAbsBox`): evaluated inside the link, at the same point in the link
  where C calls `SetAbsBox`, from the fields as they are then. Same inputs, same moment, no game code.
- **Bone inputs** (replaces `TraceLine > SV_StudioSetupBones`): `frame`, `sequence`, `controller`, `blending`,
  `gamestate` are record fields read by the hitbox trace at the trace, the moment C would call into the game. The
  `Bones` object is stateless and reads only the store.
- **`entity_freed`** (replaces `RemoveEntity > OnFreeEntPrivateData`): queued when the **engine** frees an entity
  (`FL_KILLME` after think or physics, `FreeOldEntities` at activation, every slot at deactivation) and delivered
  before the next event the engine sends, at top level (rule R5; `Engine::event` drains the queue first). In C the
  nested call runs during the free; it is measured to touch only the game's private state and to call the engine
  0 times on both maps (3.2), so nothing the engine or another entity can observe happens between the free and the
  delivery. The game's own `cx.remove` is not notified (it knows), and neither are the load-path frees the game
  decided itself (an unknown class, a rejected `Spawn`).
- **Services never call events** (rule R2): `link` no longer takes a "touch triggers" flag; trigger touches happen
  only in the engine's physics step and commands, which are top-level engine code. Test:
  `services_never_call_the_game`; the engine's `debug_assert` on nested events would fire otherwise.
- **The game's clock is `globals->time`, set exactly where C sets it**, not the engine's `sv.time`
  (`crates/csrs-engine/src/lib.rs`, `globals_time`): `sv.time` at load, activation, deactivation, `StartFrame`,
  touches and impacts, pusher thinks; `max(nextthink, time)` before `Think`; the client's `timebase` around a command;
  frame time once per frame and the command length after `PostThink`. Between those points it keeps its last value,
  as in C, so a game reading time inside a touch sees what ReGameDLL would.

Tests: `engine_frees_are_notified_in_order_at_top_level`, `killme_set_by_the_game_is_freed_after_the_event_and_notified`,
`an_entity_created_during_a_frame_thinks_in_that_frame`, `a_pusher_that_cannot_move_its_rider_is_blocked_and_moved_back`.

### 17.3 Stale handles never resolve: slot reuse and map changes [verified, code and tests]

`EntityId { index, serial }` resolves only while the slot is in use with the same serial (`Engine::resolve`, every
`Cx` service). The engine bumps the serial on every free (`SV_FreeEdict`) and **keeps serials across map changes**,
because the C engine keeps its edict array too, and a map change frees every slot, the world and the clients
included. So a handle from the old map never names an entity of the new one, even in the same slot with the same
class. Test: `stale_handles_do_not_resolve_after_reuse_or_a_map_change` (reuse inside the 2 s window, reuse after
0.5 s, and a map reload). The synthetic game counts handles that resolved when they should not have: 0 in every run.

### 17.4 Valid legacy C behaviour kept, invalid pointers unable to break Rust's memory safety [verified, Miri]

This is the job of `csrs-gamedll` (task 6). 5b settled its pattern on the spike, under Miri
(`experiments/miri/`, the spike's README):
- **No pointer the adapter keeps for C is derived from a Rust reference.** The adapter publishes the records
  allocation's raw base pointer (from `Box::into_raw`) and its capacity. Miri found undefined behaviour in the 5a
  version, which kept a pointer derived from `&CStore`: a later `&mut` borrow of the store invalidated it under
  Stacked Borrows, while every native test passed.
- **Pointers from C are checked by address before use**: null, alignment, inside the block, on a record boundary.
  A pointer that names no record is refused and counted, never dereferenced.
- **Valid C behaviour is kept**: a pointer C keeps after a free still addresses the slot's record, and a write
  through it lands in the next occupant, as in Xash3D. That is defined behaviour on live memory; it is not allowed
  to turn into undefined behaviour in Rust.
- **Calls with no active context are refused**: an engine call outside any adapter call (for example after shutdown).
- **One context at every depth** of nested callbacks.

Under Miri: 10 tests pass in three modes (Stacked Borrows, strict provenance, Tree Borrows with strict provenance).
**Miri checks the Rust model of the C side, not ReGameDLL**: task 6 and M1 test the real library.

`csrs-game`, `csrs-engine`, `csrs-game-synth` and `csrs-pmove-world` have `#![forbid(unsafe_code)]`.

### 17.5 The store design leaves room for S5 coexistence [verified for two stores; S5 shape inferred]

> **Superseded by D35 (2026-12-16), recorded by D41 (2026-12-17; correction C1 of `docs/s4r-independent-review.md`).**
> The last bullet below no longer describes S5. S5 does **not** use the C-layout store, and native Rust classes do not
> sit next to ReGameDLL classes in one world: `csrs-rules` is a pure-Rust game on a native store, and ReGameDLL runs
> only as the reference, in a separate process (`BUILD-PLAN.md` S5). The C-layout store stays the store of the
> `csrs-gamedll` compatibility adapter. The first two bullets (the engine is generic over the store; equal hashes on
> two native representations) still hold. The text is kept for the record.

- The engine is generic over `EntityStore` and reads and writes fields only through the `Record` trait. It never
  names `NativeRecord` or `NativeStore` (checked by search of `crates/csrs-engine/src`).
- `csrs-game-synth`'s tests run the engine on a **second store representation**: `ChunkedStore`, fixed capacity in
  chunks that never move (the property a C-backed store needs, since C keeps pointers). The scenario gives equal
  per-tick hashes on both stores (`the_engine_runs_the_same_on_a_second_store_representation`).
- For S5 the store is the C-layout one, because ReGameDLL writes into it. Native Rust entity classes then sit next to
  ReGameDLL classes in the **game layer**, reaching their shared fields through the same `Record` trait over the C
  record; the engine sees one store and one game either way. Entity references are `Option<EntityId>` at the trait
  and edict pointers in C memory, translated by the C record's accessors [inferred; tested when `csrs-gamedll`
  implements `Record` in task 6].

### 17.6 Crate layering: acyclic, and `csrs-engine` without the C ABI [verified, `cargo tree`]

```
csrs-text, csrs-math ─► csrs-bsp ─► csrs-world ─► csrs-game ─► csrs-engine           (no csrs-abi below this line)
csrs-abi ─► csrs-pmove ─┐
csrs-world, csrs-game ──┴─► csrs-pmove-world
csrs-game, csrs-math, csrs-pmove, csrs-pmove-world ─► csrs-game-synth                (dev: csrs-engine, csrs-bsp)
csrs-engine, csrs-game-synth ─► experiments/synth-run
```

Cargo refuses cycles. `csrs-engine` depends on `csrs-game`, `csrs-world`, `csrs-bsp` and `csrs-text`, and its
dependency tree has no `csrs-abi` or `csrs-pmove`. The game crate supplies movement through the `player_move` event.
This is why G5 became its own crate (section 13, item 5).

### 17.7 Deterministic random numbers, draw order and lifecycle [verified, ran]

- **The generator is Xash3D's** (`COM_RandomLong`/`COM_RandomFloat`, `common.c:65-136`), in `csrs_game::XashRng`,
  seeded explicitly. One generator is shared by the engine, the game and movement, as in C, so the **order of draws**
  is part of the behaviour: the engine draws where C does (`pm_shared` sounds through the movement host, a water
  sound at a water transition), and its state is in the per-tick state hash.
- **Checked against ReGameDLL's real draws** (`crates/csrs-spy/examples/rng_oracle.rs`): the C engine seeds from the
  clock on first use, then draws for itself and for the game. Seeded from the capture's clock second (found by a
  search in a window around the log's start time) and stepped past the engine's own unseen draws, our generator
  reproduces **every** logged game draw and bot-command seed bit for bit: 11,061 of 11,061 (`de_dust2`) and 8,044 of
  8,044 (`de_oilrig`). Unseen engine draws, as the oracle counts them: 17 before the first logged draw (16
  `challenge_salt` values at server spawn would account for 16 [inferred]); then one stretch while the bots join
  (100 draws on `de_dust2`, 50 on `de_oilrig`), of which 78 and 39 fall at bot commands that never reached
  `CmdStart` and the rest (22 and 11) are engine draws the log does not identify; then two single draws per map.
- **Task 5c follow-up** (`s4-results.md`, 5c-4): the two single unseen draws per map are the movement code's own
  (`pmove->RandomLong`), and the 17 at start fit 16 salts plus the qport. 11 draws per joining fake player
  remain unexplained, with the usual candidates eliminated in the source. *(Resolved in task 6a,
  `s4-results.md` 6a-1: they are seeds of bot commands the clock gate refused; the 17 are confirmed by a trace.)*
- **Determinism**: the same seed gives the same per-tick hashes; another seed changes them
  (`runs_are_deterministic_and_the_seed_matters`). x86_64, i686 and `wasm32-unknown-unknown` give equal hashes on
  3,001 ticks of the `de_nuke` scenario (`experiments/synth-run/`).
- **Lifecycle** follows the C load path and frame, and is compared with the ReGameDLL call log: the lump order, the
  classname-first rule, unknown classes freed at once, `Spawn` rejection, removals inside `Spawn`, the slot reuse
  rule, `FreeOldEntities`, and the settle frames. `crates/csrs-spy/examples/game_load_shape.rs` replays ReGameDLL's
  load decisions through the Rust engine: on both logged maps the slot and serial of every lump entity (101 of 101),
  its key-value count (101 of 101) and every entity created inside `Spawn` (48 of 48) are equal.

## 18. Task 5c: the engine core

5c is done in committed parts. Results and commands are in `docs/s4-results.md`, task 5c.

### 18.1 Visibility services [verified, oracle and code]

Two services, matching `pfnSetFatPVS`/`pfnSetFatPAS` and `pfnCheckVisibility`:

- `Context::fat_set(org, SetKind) -> VisSet` takes `&self`. The point is required. In C a null point is meant to
  mean "everything", but it crashes the engine (`s4-results.md`, 5c-1), so the native signature has no null case.
  The engine's `sv_novis` setting (`Settings::novis`) makes every set full.
- `Context::check_visibility(e, Option<&VisSet>) -> Visibility` takes `&mut self`, because the C call writes: through
  the headnode path it caches the leaf it found in the entity's leaf slots. `None` is C's null set (visible).
  `Visibility` keeps C's three answers, `Hidden`, `Leaf` and `Headnode` (0, 1, 2); ReGameDLL only tests for non-zero,
  but `csrs-gamedll` returns the integer unchanged.
- The **leaf state is engine state**, in the slot beside the serial (`Slot::leafs`), not in the record. C keeps it in
  `edict_t` outside `entvars_t`, and it survives frees and map changes. The game never reads it directly. The state
  hash includes it.
- A link computes the leafs whenever the area link runs, so rule F1 (17.1) covers them: a direct write to the origin,
  size or model is followed by a relink, and the relink refreshes the leafs. `FOLLOW` takes its aiment's state when
  the aiment resolves (`aiment` is `Option<EntityId>`, so a stale aiment is the C "invalid edict" case).

### 18.3 Time: host frames, simulation time and the game's clock [verified, source and measured]

The 5a plan (section 14) had `tick(now, inbox)` with a fixed 100 Hz accumulator. Measurement corrected it: the
dedicated C server runs variable-length frames, gated at `1/(sys_ticrate + 1)`, each as long as the host time
that passed (`s4-results.md`, 5c-2). The native interface is therefore:
- the **host** owns a `Clock` and a `time::HostTimer`, and calls `Engine::server_frame(game, frame, ...)` whenever
  `poll(now)` returns a frame (or sleeps for `until_next(now)` first). A test or replay feeds a `ManualClock`, so
  time is injectable and runs are deterministic;
- the engine never reads a clock. Simulation time advances only by frame lengths, and host time is used only for
  transport and the command clock;
- the game's `time()` and `frame_time()` are C floats, as `globalvars_t` stores them.

### 18.4 Client commands [verified, oracle]

`Engine::client_move(game, client, &ClientMove, net_drop, incoming_sequence)` takes one decoded `clc_move` and
applies `client::plan_move`. 22,044 commands of two real browser sessions are reproduced in order
(`s4-results.md`, 5c-3). The netchan and the decoder stay in the S3 crates; the transport layer feeds this.

### 18.5 Transport and connection slots [verified, tests]

The engine core takes datagrams from a `Transport` (`recv`, `send`, an opaque `Peer`) and never touches an
operating-system socket. `NetServer` holds one connection per client slot (a netchan, S3's sign-on `Slot` and a
`clc` decoder) and calls the engine at the C sign-on points: the slot at `connect`, the game's `client_connect` at
`new` (moved there in 5c-8, as `sv_client.c:1576` has it), `put_in_server` at `spawn`, `begin` at `begin`,
`client_move` for each `clc_move`, `drop_client` on `drop` or a timeout. The challenge salts and each netchan's first
sequence number come from the engine's one generator, at their C sites. The game gains one callback,
`client_command`.

### 18.6 Every move type [FOLLOW verified against C; the others source-ported]

`csrs-engine` runs all of `SV_Physics_Entity`'s move types. The game interface gained five record fields for them
(`oldorigin`, `air_finished`, `pain_finished`, `dmgtime`, `radsuit_finished`). `FOLLOW` and `COMPOUND` read their
parent through the `aiment` handle, so a stale parent never resolves (a deliberate difference from C's raw pointer;
`s4-results.md`, 5c-6). Task 6 must compare `STEP`/`PUSHSTEP` relinks of ReGameDLL entities (hostages) with a C run.

### 18.7 Movement state owned by the engine, edits owned by the game [verified, chained replay]

`csrs_engine::pmove::setup_from_record` and `finish_to_record` are the engine's whole contract with the movement
code at the edict level. The chained replay (`s4-results.md`, 5c-7) shows that with them the movement state evolves
in Rust alone. What a human player's game changes between commands is a short list of fields (health, recoil,
knockback, respawn, weapon speed, spectator state). Task 6 must deliver exactly these through `csrs-gamedll`.

### 18.8 The network side of the game interface [verified, reference comparison and tests]

Added for the sign-on and snapshots (`s4-results.md`, 5c-8 and 5c-9):
- **`Query` and `Context`.** The read-only half of `Context` (lookups, visibility, cvars, userinfo, time) is now
  its own trait, `Query`, and `Context: Query`. The network events receive only a `Query`, implemented by the
  engine's read-only `NetCx`, so building a snapshot cannot change the world. G3's rule (no native re-entry) is
  thus enforced by the types for the whole send phase.
- **New services**: `precache_event`, `precache_generic`, `register_message` and `message` (a typed `MsgArg` list
  and a `Dest`, routed as `SV_Multicast` routes), `light_style`, `cvar_register`/`cvar_set`, `set_client_key_value`,
  `set_client_maxspeed`, `set_view`, `force_unmodified`.
- **New events, with library defaults** (`csrs_game::net`, ported from S1's thin game, which follows ReGameDLL's
  `client.cpp`): `baseline`, `setup_visibility`, `add_to_full_pack`, `client_data`, `weapon_data`,
  `userinfo_changed`, `inconsistent_file`. They return native values (`EntityState`, `ClientData`, `WeaponData`)
  at full precision. Only the engine turns them into protocol byte images (`csrs-engine/src/wire.rs`), and only
  `csrs-delta` quantizes them.
- **For task 6**: `csrs-gamedll` maps these one to one onto `pfnCreateBaseline`, `pfnSetupVisibility`,
  `pfnAddToFullPack`, `pfnUpdateClientData`, `pfnGetWeaponData`, `pfnClientUserInfoChanged` and
  `pfnInconsistentFile`. The C structures it fills are the byte images `wire.rs` already writes, so the adapter
  reads `entity_state_t` back into `EntityState`. The sign-on comparison then runs with the real game instead of
  the mimic.

### 18.2 Validation carried to task 6 and S5: mixed native and C entity storage [~~requirement~~ superseded by D35]

> **Superseded by D35 (2026-12-16), recorded by D41 (2026-12-17; correction C1 of `docs/s4r-independent-review.md`).**
> This is **no longer a requirement**. The S4-R R9 spike (`experiments/mixed-grenade-spike`) showed that native entities
> in a ReGameDLL world crash it or are skipped by its sphere searches, so D35 rejected the mixed world. S5 builds a
> pure-Rust game compared side by side with ReGameDLL in a separate process (`BUILD-PLAN.md` S5); item 2 below
> (native and ReGameDLL classes coexisting in one map) is not to be built or tested. Item 1 was met for the
> `csrs-gamedll` adapter in task 6 (`dual_store.rs`; `docs/s4-results.md`, 6b review M5); items 1, 3 and 4 now apply
> to that adapter only, and the Miri case below stays. The text is kept for the record.

Accepted as an explicit requirement on 2026-12-11. 17.5 shows only that the engine runs the same on two native
store representations. Task 6 (`csrs-gamedll`) and S5 must also show that:
1. the engine runs on the **C-layout store** that ReGameDLL writes into, with the `Record` accessors translating
   edict pointers and string offsets, and gives the same per-tick hashes as the native store on the same scenario;
2. native Rust entity classes and ReGameDLL classes **coexist in one map**, each reaching the other's entities only
   through `EntityId` and the `Record` trait, with handles resolving to the same slot and serial from both sides;
3. **stale handles held by either side** do not resolve after a free, a slot reuse or a map change;
4. the C side's pointers into the store stay valid for the whole map, which needs a store that never moves
   (`ChunkedStore` is that shape), and Miri passes on the boundary code under the 17.4 pointer rules: a pointer
   published to C is derived from the allocation's raw base, never from a reference.
The Miri regression case for the 5a bug (`experiments/game-interface-spike/tests/miri_regression.rs`) must keep
being reported as undefined behaviour.

## 19. Task 6: `csrs-gamedll`, plan and review checkpoints

*Approved 2026-12-12 with task 5c's acceptance. ReGameDLL is a temporary compatibility implementation and the
behavioural reference. The aim is still an entirely Rust server, game rules included (S5).*

**Rules that hold throughout** (from the approval):
- The native path stays a regression test: `csrs-game-synth`, `dust2_walk`, the probe tests, `e2e/s4/browser.sh`,
  `experiments/synth-run` on three targets, the strict SSE2 comparisons (`world_parity`, the movement corpus,
  `vis_parity`, `cmd_replay`) and the native/wasm32 world checks.
- `csrs-engine` gains no dependency on `csrs-abi`. `unsafe` lives only in `csrs-gamedll` (and `csrs-abi`), under the
  17.4 pointer rules (*S4 6e: also in `csrs-fs-stdio`, the adapter's companion library that the game opens as
  `filesystem_stdio.so`, which must be a separate shared object; its only working method calls back into
  `csrs-gamedll`, and Miri runs its unit test; `docs/s4-results.md` 6e-6*): a pointer published to C is derived from an allocation's raw base, never from a reference;
  no Rust reference into edict memory while C runs; the active context is a scoped raw pointer. Miri runs on the
  adapter's boundary code where it can (it cannot load `cs_server.so`; it checks the Rust side against a C-shaped
  stand-in, as the spike does).
- Engine functions are implemented in census order, as call logs show they are needed. A slot that is not
  implemented **reports itself** (a logged, counted `unsupported` event) and returns the C engine's documented
  failure value only where C itself defines one. It never returns an invented success.
- Heavy builds, fuzzing and browser runs: one at a time, memory-capped.

**Checkpoints** (each ends with documentation, tests, Clippy, Miri where it applies, hygiene, a commit without
pushing, and a stop for review):

| Checkpoint | Content | Measured check |
|---|---|---|
| **6a. Investigations on the reference engine** | (1) The 11 unexplained random draws per joining fake player: an instrumented build of the SSE2 engine that logs every call into its generator (caller, arguments, result, generator state before and after, steps of the rejection loop), for fake players and for a real client (the probe over WebSocket); their purpose found and reproduced at the matching Rust point. (2) The movement time source (`Sys_FloatTime`): what C passes, what the stuck check does with it, and the Rust choice validated against the reference. (3) Same-bounds consistency (`Mod_GetStudioBounds`), ported and checked against C. | The whole generator sequence of a session (call order and state progression, not values after realignment) reproduced where the Rust engine owns the draws; regression tests for each finding. |
| **6b. The adapter's foundation, then M1** | `csrs-gamedll`: loading `cs_server.so` in the i686 process, layout assertions (`csrs-abi`), `CEdictStore`, string pool, the scoped context with `catch_unwind` trampolines, nested callbacks (`SetAbsBox`, `OnFreeEntPrivateData`), allocation lifetimes, the census-ordered `enginefuncs_t` with `unsupported` reporting, `globalvars_t` upkeep. | M1: the call log of a Rust-hosted map load matches the C engine's (calls, order, arguments, results), and the slot coverage table ("N of 159"). |
| **6c. M2 and snapshots against the reference** | The browser joins ReGameDLL hosted by the Rust engine; the movement path through ReGameDLL's own `PM_Move` with `playermove_t` trampolines; generated snapshots compared with the reference server's for equivalent states. | M2: the browser signs on, spawns and walks; the capture passes the S3 verifiers; snapshot comparison against a C session. |
| **6d. M3 and M4** | Buying, shooting, damage, round end; ten minutes without prediction errors. | M3 and M4 as `BUILD-PLAN.md` defines them. |

**Progress.** 6a done 2026-12-12, waiting for review (`s4-results.md` 6a-1 to 6a-5): every traced generator call
explained and replayed (bots and real clients), the engine's own draws in C order with a regression test, the
movement clock decided (simulation time; C's depends on machine uptime), same-bounds bounds ported and equal to the
C client's on 52 models. Carried into 6b: the nested `StartFrame` → `pfnRunPlayerMove` call, and fake client drop.

6b done 2026-12-13, stopped for the independent architectural and memory-safety review (`s4-results.md` 6b-1 to
6b-7). `csrs-gamedll` hosts the real `cs_server.so`: **M1 passes** on `de_dust2` (6,271 of 6,271 calls in order and
depth through `ServerActivate` and the settle frames; edicts 893/893, arguments 5,955/5,955, answers 817/817; two
named differences: C's doubled `ResetGlobalState`, and one `ForceCam` message that ReGameDLL sends or not depending
on uninitialized memory). Coverage **62 of 159**. The boundary code passes Miri (Stacked and Tree Borrows, with and
without strict provenance) with a C-shaped stand-in. Still carried: the nested `StartFrame` → `pfnRunPlayerMove` call and fake client drop (6c).

## 20. Task 6b-R: lending the context down, memory lifetime and the revised rules

*Written 2026-12-13, before any 6b-R code (D26). It answers the independent review of 6b
(`docs/s4-task6b-independent-review.md`, findings C1-C3, H1-H3, M2, M6, M7). It replaces rule R4 (7.3) and the
withdrawn-context rule of section 11. Tags: **[design]** is a decision taken here, **[verified (read)]** was read in
source.*

### 20.1 Why the "withdrawn" rule goes

Rule R4 refused every engine call from a nested C hook (`SetAbsBox`, `OnFreeEntPrivateData`). It rested on two
recorded sessions. ReGameDLL's source shows calls that rule refuses **[verified (read), review H2]**:
- `OnFreeEntPrivateData` on a weapon that is its owner's active item reaches `DefaultDeploy`, which calls
  `ALLOC_STRING` twice and sends a message;
- `CPointBaseCommand::OnDestroy` runs server commands.

Task 6c also needs a nested service: `StartFrame` → `pfnRunPlayerMove` → `CmdStart`, `PlayerPreThink`, `PM_Move`,
`PlayerPostThink`, `CmdEnd`, all in C while `StartFrame` is still on the stack. The context is therefore **lent
down** instead of withdrawn **[design, approved direction D26]**.

### 20.2 The mechanism

**One discipline, at any depth:** a pointer to the engine context is published to C only from a `&mut` that the
publishing frame holds, and only while that frame is suspended in the call into C. A trampoline that uses the
published pointer **takes** it, so nothing else can use it, and puts it back afterwards. Every `&mut` the
trampolines make is therefore a child of the one below it on the stack. That is the shape both Stacked Borrows and
Tree Borrows accept for reborrows **[to be shown under Miri, 20.6]**.

```
engine event ── &mut Cx (A) ──► CGame::call ── publish(A) ──► C StartFrame / Spawn / …
                                                               │
            trampoline: take P(A) → &mut DynCx (B, child of A) ◄┘
            B.service(…) ── engine ── Cx::new(&mut *engine) (C, child of B)
                                   └─► legacy hook ── publish(C) ──► C OnFreeEntPrivateData / SetAbsBox / …
                                                                     │
                       trampoline: take P(C) → &mut DynCx (D, child of C) ◄┘   … at any depth
```

Pieces:

1. **`active` (adapter).** `with_active(cx: &mut DynCx, f)` publishes `cx` for `f`, and restores the previous value
   on every exit, unwinding included. `try_cx(f)` replaces the published pointer with *nothing* while `f` holds the
   `&mut` it made, then restores it. A nested trampoline reached while `f` runs therefore finds no context and is
   refused, unless `f` republished its own `&mut` with `with_active` for a call into C. That is the only way to
   publish. The mechanism enforces the rule; it no longer depends on a comment (review H1).
2. **Legacy hooks object (`csrs_game::legacy::LegacyHooks<S>`), installed on the engine.** It has two methods, and a
   third in 6c:
   - `free_private(&self, cx: &mut dyn Context<Store = S>, slot)`: `SV_FreePrivateData`;
   - `abs_box(&self, cx: &mut dyn Context<Store = S>, slot) -> bool`: `pfnSetAbsBox` at a link;
   - *(6c)* `run_player_move(&self, cx, …)`: `pfnRunPlayerMove`'s nested `CmdStart` … `CmdEnd`.
   The engine calls each method with a reborrow of itself (`Cx::new(self)`), at the point where the C engine calls the
   game:
   - `SV_InitEdict` and `SV_FreeEdict` call `free_private`. Both do so before the slot is marked free and before
     its serial changes, as `sv_game.c:969-1018` does;
   - `SV_LinkEdict` calls `abs_box`, after the unlink (`sv_world.c:636`).
   The object is held as `Rc<dyn …>` and cloned for each call, so a nested call can reach it again. The C
   implementation (`csrs-gamedll`) publishes the reborrow with `with_active` and calls the game's function.
3. **The engine re-reads its state after every hook**, as C does after `SV_FreePrivateData`:
   - after `free_private`, a slot a nested call has already freed is not freed again;
   - after `abs_box`, a slot no longer in use is not linked, and the box is read back from the record.
4. **The store calls no game code** (review M7). `EntityStore::link_abs_box` is removed. `slot_init` and `slot_free`
   stay as **data notifications only**: the C store mirrors `free` and `serialnumber` into the C words, which `Region`
   needs, and never calls out. The string methods move to their own trait (20.5).
5. **Native games are unchanged** (G3): a native game installs no legacy hooks; it gets data
   (`AbsBoxRule`) and top-level notifications (`entity_freed`). `Game` events are still never nested; legacy hooks are
   not `Game` events and never reach a native game. The trait lives in its own module (`csrs_game::legacy`), and the
   engine calls it in exactly three places (four after 6c). Removing it when ReGameDLL goes deletes that module, three
   call sites and one engine field.
6. **`AbsBoxRule` on the C store** (review M5). A side table per slot, beside the edict block and never covered by a
   Rust reference, holds native-only record state: the rule a native class set, and whether one was set. The C hook
   calls the game's `SetAbsBox` only for slots no native class claimed. Every other slot gets the rule, so a native
   class in the C store (S5) keeps its box. ReGameDLL's own entities keep their nested call, so M1's `dll.SetAbsBox`
   sequence is unchanged.

**Panics in nested frames** (review M2) **[design]**. The whole trampoline body, prologue included, runs inside the
guard. A caught panic **poisons** the adapter: every later trampoline call is refused with its failure value, and C
unwinds its own frames normally. When control is back in Rust, the frame that called into C re-raises the panic once
C has returned: the top-level game call, or the legacy hook the engine called. A panic therefore never crosses a C
frame, and the server stops at the first Rust frame that can stop it. A C++ exception thrown by the library would
unwind through Rust frames, which is undefined behaviour. It is out of scope; it is written down as a known limit
(the declared minimum Rust version becomes 1.81, where a panic leaving an `extern "C"` function aborts).

**Unsupported slots** (review M1) **[design]**. A stub writes its report line and then **aborts the process** by
default. Returning would let C read out-parameters that were never written. An opt-in exploration mode
(`Config::on_unsupported = Continue`) zero-fills the out-parameters of the slots that have them, and returns.

### 20.3 The revised soundness rules (replacing `lib.rs`'s six)

1. A pointer published to C is derived from an allocation's raw base, never from a reference. This holds for every
   pointer C keeps; pointers to `c""` literals the adapter returns are read-only and may come from references (L3).
2. Edict and `entvars_t` pointers from C are checked by address before use and never dereferenced to decide
   validity. Other pointers from C are trusted as C trusts them (L3).
3. No Rust reference into edict memory is held while C runs, **and no raw read of a record's words happens while a
   `&mut` to that record exists**. A record reference covers `entvars_t` only, never `free`, `serialnumber` or
   `pvPrivateData` (C2).
4. The engine context is **lent down**. A pointer is published only from a `&mut` the publishing frame holds, for
   the duration of one call into C. A trampoline takes the pointer while it uses it. Every `&mut` it makes is a child
   of the frame below (20.2).
5. The whole trampoline is inside the panic guard. A caught panic poisons the adapter and is re-raised at the first
   Rust frame after C returns.
6. One real library, hosted **once per process**, on one thread. The claim is process-wide (an atomic), made when
   the shared object is opened, and never released (C3).
7. **Memory a real library has seen is never freed** (C1). Edicts, string arena blocks, adapter structures
   (`globalvars_t`, the engine table, `playermove_t`, `cvar_t`s and their strings, info buffers) and private-data
   bookkeeping are owned jointly by the store and the game (`Rc`). The region stays installed until the last owner
   goes. Under a real library the joint owner is leaked on purpose, so this memory has process lifetime. Retention
   does not grow with map changes: arena blocks and the edict block are reused from map to map, never reallocated
   (20.4).

### 20.4 Memory lifetime and identity (C1, C3)

- **`CHeap`, the jointly owned C-visible memory.** It holds the edict block, the native side table, the arena blocks
  and `CMemory` (private data, lent files, fixed blocks, readable spans). The store and the game each hold an `Rc` to
  it. It installs the thread's `Region` when made and uninstalls it when dropped. As a result:
  - while a `CGame` lives, no second C store can be made on its thread;
  - the P4 case (store dropped, a new store made, the old game used) cannot be built: making store B fails with
    `RegionInUse`.
- **Identity check.** `CGame` records its heap. Every top-level call compares the heap of the thread's region with
  it, and refuses the call (reported) when they differ.
- **Real library.** `SharedObject::open` claims the process-wide hosting flag (`compare_exchange`, never released).
  A second open fails, even after the first `CGame` was dropped. If the load fails after `GiveFnptrsToDll`, the
  adapter and the heap are leaked. When a `CGame` is dropped, they are leaked as well: the library keeps
  `gpGlobals`, `pStringBase`, `pmove`, `cvar_t` pointers and its static `cvar_t.string` redirections for the rest of
  the process. The thread-local adapter is uninstalled, so a stray call after that finds no adapter and is refused.
- **Stand-ins** (Rust test libraries, `unsafe impl GameLibrary`) are not process-global. The memory is freed when the
  last of store and game goes, which keeps Miri's leak check meaningful. A stand-in can run only through a `CGame`,
  and the `CGame` holds the heap.
- **Map changes do not grow retention.** At deactivation the arena's fill mark returns to the start of block 0, and
  the blocks are reused in order. Its size is the largest map's need, not the sum of all maps. Private data and lent
  files are freed per entity and per file, as in C. The map-name block is one fixed block, rewritten.

### 20.5 Strings (D24, accepted with modifications; H3, M6, L4)

- **Own trait.** `csrs_game::StringStore` has `alloc_bytes(&mut self, &[u8]) -> StrId`,
  `string_bytes(&self, StrId) -> Cow<'_, [u8]>` and `clear_strings(&mut self)`. `EntityStore: StringStore`, so the
  engine code does not change shape, and the pool can later move without an interface change (modification 4).
- **Opaque handles.** `StrId`'s field is private to `csrs-game`. Stores make and read the bits (`StrId::from_bits`,
  `to_bits`); engine and game code may only compare a `StrId` with `StrId::EMPTY`, and test emptiness by text (L4).
  The native pool uses positions; the C store uses the `string_t` offset. Neither representation leaks into the
  engine.
- **Lossless text.** The store keeps bytes. `Query::string_bytes` is the lossless view; `Query::string` is a
  convenience that is lossy only for text that is not UTF-8, and reports that it was. Nothing reads as empty because
  it is not UTF-8 (modification 3). Hashes and comparisons in the engine use bytes.
- **Growth (modification 1).** The C arena grows by adding blocks that are never moved. A `string_t` is
  `block + offset − pStringBase`, a wrapping 32-bit difference on i686, so any block is addressable. Reading a
  `string_t` is a range lookup over the blocks. On a 64-bit host, used only for tests, a block outside ±2 GiB of
  block 0 cannot be expressed; it is refused. A refused allocation **stops the server** (a panic in the engine, which
  the guard turns into poison and a re-raise); it never hands C a 0.
- **Foreign strings (modification 3).** A `string_t` outside the arena (`MAKE_STRING` of memory the game owns) is
  read from, in order:
  1. memory the adapter knows: private blocks, lent files, fixed blocks, every text the adapter hands C (cvar
     strings, info values, `CheckParm` arguments, the map name), and the library's readable segments;
  2. on the real i686 target, any other address, through a read that cannot fault. The bytes are copied with
     `process_vm_readv` on the own process, bounded to 64 KiB, stopping at the NUL. This covers stack buffers and
     the library's own heap, as C does.
  Anything still unreadable is reported and reads as empty, which fails closed. Under Miri and with stand-ins only
  step 1 exists. How often step 2 is needed is measured on the real library (6b-R results).
- **Ownership (modification 2):** 20.4. **Two-map acceptance (modification 5):** the real library loads `de_dust2`,
  then a second map, then `de_dust2` again, in one hosting, under both `MALLOC_PERTURB_` fills (6b-R results).

### 20.6 How soundness is shown

- **Miri, Stacked Borrows and Tree Borrows**, on the stand-in (`tests/boundary.rs`) and on the review's probes, which
  become permanent regression tests (`tests/probes.rs`):
  - P1 and P2 (self-reference) pass;
  - P3 stays a passing control;
  - P4, P5 and P6 do not compile, or are refused at run time, because the API that allowed them is gone (H1). Each
    probe records which.
- **Nested-callback cases** in the stand-in: an `OnFreeEntPrivateData` that allocates strings, sends a message and
  removes a second entity, whose own `OnFreeEntPrivateData` runs one level deeper; a `SetAbsBox` that moves another
  entity, whose nested link runs the hook again; a panic in a nested trampoline, with the poisoned state and the
  re-raise checked. These cases run under both models, with and without strict provenance.
- **i686 Miri** for the real layouts and a `string_t` without the 64-bit reach workaround (container approved, D26).
- **Valgrind memcheck** on the real library's integration tests (M1, two maps). Upstream defects are separated from
  adapter defects by the stack of each report.

### 20.7 As built (task 6b-R) [verified: code, tests, runs; details and numbers in `docs/s4-results.md` 6b-R]

The design above was implemented as written, with these differences and measurements:

- **Identity and state checks** are assertions in Rust, before any C frame, on every top-level call: the thread's
  region must be the game's heap (C1), the legacy hooks must be installed on the engine, the game must not be shut
  down (L7) and the adapter must not be poisoned. A failure is a host error and panics; it is not a report line.
- **P4, P5, P6.** P4 is refused at run time (`StoreError::RegionInUse` while the game holds the memory). P5 and P6 do
  not compile (`compile_fail` examples on `CEdictStore`), and neither does a safe `impl GameLibrary`. P6's run-time
  half (a `string_t` naming unmapped memory) reads as empty and is counted.
- **Panic containment** was exercised on a real nested path through a test-only fault injection (feature
  `testkit`, enabled only by the crate's own tests): the panic is reported once, every later call from C is refused,
  and the original payload reaches the Rust caller of the game.
- **Arena reuse.** After a map change, the arena takes the first kept block large enough and moves it up behind the
  current one, so the same sequence of allocations reuses the same blocks (a test found the first version growing).
  ReGameDLL allocates about 4 KB of strings for `de_dust2`; the arena's first block is 1 MiB in M1.
- **Foreign strings** (20.5, step 2): **0** on `de_dust2`, in M1 and in the two-map test; every `string_t` resolved
  through the arena or known memory. The fault-free read is in place on i686 and tested on its own.
- **Two-map acceptance (D24 modification 5), partly met.** The real library loads `de_dust2` three times in one
  hosting (two map changes) under both fills. A distinct second map is blocked by engine slots the adapter does not
  implement yet; each stock map tried stops with the fail-stop report line: `pfnTraceLine` (`de_inferno`,
  `de_dust`), `pfnModelFrames` (`de_aztec`, `de_train`, `de_nuke`, `de_vertigo`), `pfnFindEntityByString`
  (`de_cbble`), `pfnGetModelPtr` (`cs_office`). Carried to 6c.
- **Found by the new checks, fixed in the engine:** the state hash hashed string fields other than the four named
  ones by handle, against its own rule (found by M5; `FieldValue::Str` now carries the handle and the hash resolves
  every string field to its text); the game's time was 1 instead of 0 during the pre-map `ResetGlobalState` and
  `GetGameDescription` (found by M3; C sets `sv.time = globals->time = 1.0` after them, `sv_init.c:978`); the map
  title in the server data is now read as bytes.
- **Not done here:** `run_player_move` (6c); the assembly entry still has no unwind information (L8: it never unwinds,
  the hook it calls is guarded); a C level-change recording (L9 and the first-load-only calls of the two-map test
  remain unverified against C).


## 21. Task 6c, first part: services for distinct maps, and the level change

The native interface grew where the slots distinct maps need (`docs/s4-results.md` 6c-1) touch engine state; the
adapter only translates:
- **Queries:** `find_by_string(after, StrField, value)` replaces the two fixed searches as the required method
  (`find_by_classname`, `find_by_targetname` are defaults over it; `StrField` names the eight string fields a game
  can search natively); `model(ModelIndex) -> ModelView { path, kind, frames }` (`ModelKind`: brush, studio,
  sprite).
- **Services:** `static_decal`, `emit_ambient_sound`, `drop_to_floor` (returns C's code and the trace, which the
  adapter copies to the globals), `find_client_in_pvs`; `TraceOptions::ignore_glass`.
- **Engine:** `Engine::change_level` (`SV_ChangeLevel`'s order, `ResetGlobalState` at time 1) next to `load_map`
  (the `map` command); per-model metadata (kind, frames, a sprite's box) kept with each precached model;
  `DEFAULT_PLAYER_HULLS` in `csrs-game`, the one copy of `host.player_mins`/`maxs`.

None of these is legacy-only: a native game uses them as it is. The legacy module (`LegacyHooks`) is unchanged.
The L9 item of section 20 is closed: the level change is recorded from C and compared (6c-2), and the two-map
test's first-load-only calls are explained by it (`GetGameDescription` only while `hostname` is empty; the game's
`GameInit` work once per process).

## 22. S4 task 9: bots, the console, and a fourth nested event [verified: code, tests, runs; `docs/s4-results.md` 9]

- **The console** (`csrs-engine/src/cmd.rs`) belongs to the engine, as in C. The game reaches it through
  `ServerCommand`/`ServerExecute`, and the host through `Engine::console_command`. The game's registered commands are a
  `Game` event (`Game::server_command`). A native game registers its commands the same way. Nothing here is legacy-only.
- **Fake clients** (`csrs-engine/src/bot.rs`): `Context::create_fake_client` and `Context::run_player_move` are
  services. `run_player_move` runs a whole command from inside the game's `StartFrame`, so the movement's
  `CmdStart`/`PM_Move`/`CmdEnd` re-enter the game. They do so through the legacy hooks (`LegacyHooks::nested`), since
  `Game` events are never nested (G3). A native game's bots would run their commands as data, without re-entry.
- **Four nested call sites now:** `SetAbsBox`, `OnFreeEntPrivateData`, the bot command's game events, and
  `AllowLagCompensation` (`NestedEvent::AllowLagCompensation`). C asks it while it builds the movement's physics lists
  and around each command (`sv_pmove.c`). The rewind it would enable is not implemented.
- The FFI rules of section 20 are unchanged: the context is lent down for each nested call, an unsupported slot is
  fail-stop, and a panic poisons the adapter. The new slots (103, 104, 146, typed `Cmd_*` and `Voice_*`) follow them.
