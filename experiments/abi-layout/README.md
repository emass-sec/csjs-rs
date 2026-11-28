# abi-layout

**Question.** The engine and game library share structs by pointer (`edict_t`, `entvars_t`, `playermove_t`, the function
tables...). Do their sizes and offsets differ between the current server target (i386), a 64-bit build (x86_64), and
wasm32? That decides whether a Rust or wasm port must carry 32-bit layout assumptions, and whether the wasm study's
worry about `double` alignment [inherited] applies to these structs.

**Method.** `layout.c` includes the engine's own interface headers (read-only mount of `~/code/csjs/game/engine`) and puts
`sizeof`/`offsetof` values into a constant array. Clang 14 compiles it to LLVM IR for each target and the script reads
the constants. Nothing is executed. Clang, i386 libc headers and `wasi-libc` are installed **inside the throwaway
`--rm` container only**.

**Command** (from this folder): `./run.sh` (optionally `ENGINE=<path to game/engine>`).

**Result (2026-11-28).**
```
field                                      i386   x86_64   wasm32
sizeof(edict_t)                             804      864      804
offsetof(edict_t,pvPrivateData)             124      136      124
offsetof(edict_t,v)                         128      144      128
sizeof(entvars_t)                           676      720      676
offsetof(entvars_t,origin)                    8        8        8
offsetof(entvars_t,ltime)                   256      256      256
offsetof(entvars_t,pContainingEntity)       520      544      520
offsetof(entvars_t,euser4)                  672      712      672
sizeof(globalvars_t)                        172      192      172
offsetof(globalvars_t,time)                   0        0        0
offsetof(globalvars_t,pStringBase)          152      160      152
sizeof(playermove_t)                     325072   335320   325072
offsetof(playermove_t,physents)             592      592      592
offsetof(playermove_t,cmd)               283736   293856   283736
offsetof(playermove_t,movevars)          324848   334968   324848
offsetof(playermove_t,PM_Info_ValueForKey)   324948   335072   324948
sizeof(physent_t)                           224      232      224
sizeof(usercmd_t)                            52       52       52
sizeof(entity_state_t)                      340      340      340
sizeof(clientdata_t)                        476      476      476
sizeof(weapon_data_t)                        88       88       88
sizeof(KeyValueData)                         16       32       16
sizeof(TraceResult)                          56       64       56
sizeof(enginefuncs_t)                       636     1272      636
sizeof(DLL_FUNCTIONS)                       200      400      200
sizeof(NEW_DLL_FUNCTIONS)                    20       40       20
sizeof(physics_interface_t)                 100      200      100
```

**Findings.**
1. **i386 and wasm32 agree on every measured size and offset.** Both are ILP32, and these structs hold no `double` or
   `int64` fields that could expose the alignment difference. So the engine/game ABI moves to wasm32 unchanged.
2. x86_64 differs wherever pointers occur (`edict_t`, `entvars_t`, the tables), so a 64-bit native build needs 64-bit
   versions of the libraries on both sides. The wire-level structs `usercmd_t`, `entity_state_t`, `clientdata_t` and
   `weapon_data_t` are pointer-free and identical on all three targets.
3. Cross-check of the function counts in `docs/interfaces.md`: 636/4 = **159**, 200/4 = **50**, 20/4 = **5** pointers on
   i386. `physics_interface_t` is 100 bytes = one `int` + 24 pointers.

**Not covered.** Engine-internal structs such as `sv_client_t`, where the AMXX patch's offset `0x64b40` points. They need the
full engine include set and are not part of the game API. Bitfields and calling-convention details were not tested.
