# rust-gamedll-stub

**Question.** Can the **unmodified** Xash3D engine (the existing `csjs-public-server` image) load a Rust `cdylib` as its game
library through the HLSDK-style C ABI, and can every map entity be created through the Xash `SV_CreateEntity` hook instead of
exporting one C symbol per entity classname? This is the riskiest mechanical assumption behind approach A.

**What the stub does** (`src/lib.rs`, original code). It exports `GiveFnptrsToDll`, `GetEntityAPI2` (and `GetEntityAPI`),
`GetNewDLLFunctions` (returns 0) and `Server_GetPhysicsInterface`. It fills all 50 `DLL_FUNCTIONS` slots with a cdecl
"return 0" stub and overrides 5 of them (`GameInit`, `KeyValue`, `ClientConnect`, `ServerActivate`,
`GetGameDescription`). Slot indices come from the declaration order in `eiface.h`, re-checked in `docs/interfaces.md`. It
prints through `enginefuncs_t::pfnServerPrint` (slot 81) and counts `SV_CreateEntity` calls.

**Commands** (from this folder):
```sh
./build.sh                                             # i686 build inside rust:1-bookworm (--rm); apt and rustup only inside the container
GAME_DATA=~/code/csjs/website/public/game-data ./run.sh # unmodified engine image, --network none, read-only mounts, --rm, timeout 20 s
```
Baseline with the real ReGameDLL: the same `docker run` with `-dll /csjs/cs_server.so`.

**Result (2026-11-28).**
```
[rust] GiveFnptrsToDll: engine table received
[rust] Server_GetPhysicsInterface: SV_CreateEntity installed
Dll loaded for game "rust-gamedll-stub"
[rust] GameInit called from the C engine
[rust] ServerActivate: edictCount=117 clientMax=16 created_via_SV_CreateEntity=101
0 entities inhibited
16 player server started
level loaded at 0.02 sec
```
The engine kept running until the 20 s timeout with no `Host_Error` or `Sys_Error`. The ReGameDLL baseline prints the same
`Dll loaded` / `0 entities inhibited` / `16 player server started` lines (level loaded in 0.20 s).

**Findings.**
1. **Yes:** a 400 KB Rust cdylib (no dependencies, `panic = "abort"`) is accepted by the unmodified engine. The engine called
   `GiveFnptrsToDll`, `Server_GetPhysicsInterface`, `GameInit` and `ServerActivate`, and the engine-to-Rust calls through
   `pfnServerPrint` work.
2. **Yes:** all **101** map entities of `de_dust2` were created through `SV_CreateEntity` (`edictCount` 117 = these 101, which
   include `worldspawn`, plus 16 player slots [inferred from the arithmetic]), with no per-classname symbol exported. The `HashMap<classname, constructor>` design for a Rust
   game library works.
3. With no cvars registered by the game, `server.cfg` produces `Unknown command "mp_timelimit"`. A real library must register
   the CS cvars, or the config must change.
4. The missing `delta.lst` encoders (`Entity_Encode`, ...) produce **no warning at map load**. Whether entity updates to a joined
   client work without them is untested.

**Not tested here** (next stage, plan stage 1): an unmodified browser client joining. That needs `ClientPutInServer`, a player
entity, `AddToFullPack`, `UpdateClientData`, pmove and the HUD user messages. A stub that returns 0 everywhere cannot pass it.

**Housekeeping.** `build.sh` runs as root inside the container, so `target/` is owned by root on the host. Delete it with
`docker run --rm -v "$PWD":/w rust:1-bookworm rm -rf /w/target` or with `sudo`. `target/` and `run.log` are gitignored.
