# S4 task 6b: independent architectural, correctness and memory-safety review

Reviewed: branch `stage/s4`, commit `3574a75`, on 2026-12-13. The reviewer did not write the code under review.
Nothing was changed in the implementation, the decisions or the branches; this file is the only addition, and it is
not committed.

Claim labels used below:
- **verified (ran)**: measured in this review, command in appendix A;
- **verified (read)**: read in the source at the cited lines;
- **inferred**: reasoning from the above, not run;
- **not verified**: stated as a risk only.

## 1. Recommendation

**Approve with required corrections.**

The outline of the design is sound and worth building on: the engine stays free of the C ABI, every path from the
engine into C needs an exclusive borrow, pointers handed to C come from raw allocation bases, and edict pointers from
C are checked by address. M1 reproduces from a clean export of the commit, and the explanation given for the
`ForceCam` difference is now confirmed by experiment.

Three things are not sound and must be fixed before task 6c adds more surface on top of them. Each is local to
`csrs-gamedll`; none needs the architecture to be rebuilt.

Required before 6c starts:

1. **C1**: give every block of memory the library can reach a lifetime that covers the library, and refuse a second
   hosting in the same process.
2. **C2**: stop `&mut` records from covering the `free` and `serialnumber` words that `Region` reads through the raw
   base.
3. **C3**: enforce "one library per process" across threads.
4. **H1**: close the public safe functions that have unchecked contracts.
5. **H2**: decide how C re-enters the engine from a hook and from a nested service, because 6c needs it
   (`pfnRunPlayerMove`) and the current "withdrawn" rule cannot express it.
6. **H3**: let the string pool grow (part of the D24 decision).

Required during 6c, before M2 is claimed: M1 (fail-stop stubs), M3 (compare what the reference already records) and
M5 (the engine's own scenario on the C store).

## 2. Method

Read in full: `crates/csrs-gamedll` (all ten modules and both tests), the parts of `csrs-game` and `csrs-engine` it
plugs into (`record.rs`, `strings.rs`, `context.rs`, `game.rs`, `id.rs`; the engine's slot, link, load and
deactivation code and its `Cx`), `csrs-abi`'s mirrors and layout assertions, and the documents named in the request
(`BUILD-PLAN.md` S4 and D20 to D24, `docs/game-interface.md` sections 4 to 7, 11, 15 to 19, `docs/s4-results.md` 6b,
`docs/STATUS.md`, `docs/calllog-format.md`, `experiments/miri/`). The two reference trees were read, not modified:
Xash3D and ReGameDLL in `~/code/csjs` at `f648675`.

Ran, in a scratch copy made with `git archive` (the repository's `target/` was only read):
- six probes under Miri in the `csrs-miri` image (appendix A, P1 to P6);
- M1 three times in the `csrs-rust-i686` image: as is, with `MALLOC_PERTURB_=255` (glibc then returns zero-filled
  blocks from `malloc`) and with `MALLOC_PERTURB_=1` (blocks filled with `0xFE`);
- the real library hosted twice in sequence in one process, with freed memory poisoned (`MALLOC_PERTURB_=165`).

Not done:
- Miri on a 32-bit target. It was tried (`--target i686-unknown-linux-gnu`); the offline image has no sysroot for
  it and building one needs the network. No network access was used.
- The browser join, Valgrind, and anything on Cloudflare.
- No binary was disassembled.

## 3. Findings at a glance

| ID | Class | Status | Finding | Priority |
|---|---|---|---|---|
| C1 | Critical | confirmed (ran) | Memory the library keeps pointers to is freed while the library can still run: store dropped first, `CGame` dropped, failed load, second hosting | before 6c |
| C2 | Critical | confirmed (ran), Stacked Borrows only | `Record` accessors for entity references are undefined behaviour when the reference names the record itself | before 6c |
| C3 | Critical | confirmed (read) | "One library per process" is enforced per thread only | before 6c |
| H1 | High | confirmed (ran, read) | Internals are public safe functions with unchecked contracts | before 6c |
| H2 | High | confirmed (read) | Engine calls from a hook are refused, but ReGameDLL's source makes them; 6c's nested calls do not fit the rule either | design before 6c |
| H3 | High | confirmed (read) | The string arena is fixed, fills in normal play, and then answers C with 0 | with D24 |
| M1 | Medium | confirmed (read) | Unsupported slots return to C with out-parameters unwritten | during 6c |
| M2 | Medium | confirmed (read) | A caught panic does not stop the server; parts of each trampoline run outside the guard; declared Rust version 1.80 | during 6c |
| M3 | Medium | confirmed (ran, read) | M1 compares one argument per call; the entity state the reference records is unused; 15 implemented slots are called by no test | during 6c |
| M4 | Medium | confirmed (ran) | The Miri stand-in misses the cases where the defects are; a clean Miri run was read as more than it shows | with C1, C2 |
| M5 | Medium | confirmed (read) | The engine's scenario was never run on the C store (requirement 18.2, item 1); the C store drops `AbsBoxRule` | during 6c |
| M6 | Medium | confirmed (read) | A foreign `string_t` resolves only inside four kinds of region, and text that is not UTF-8 reads as empty | with D24 |
| M7 | Medium | architectural | The store calls game code (slot hooks), and legacy hooks sit in the permanent trait | with H2 |
| L1-L9 | Low | mixed | See section 4.4 | when touched |

Not one of C1, C2 or C3 is reached by the M1 run or by the committed tests **[inferred from the clean Miri run and
from reading both tests]**. They are defects of what the safe API allows, and two of them (C1's second hosting, C3)
are one ordinary host change away.

## 4. Findings

### 4.1 Critical

#### C1. Memory the library points into is freed while the library can still run

The library is never unloaded (`library.rs:122-127`), so from `GiveFnptrsToDll` on it holds pointers for the life of
the process: `gpGlobals`, `pStringBase`, edict pointers in every entity object, `pmove`, `cvar_t` pointers, and the
`string` field of its own static `cvar_t`s, which `CVarRegister` redirects to adapter memory (`engfuncs.rs:565-573`).
The memory behind those pointers has three shorter lifetimes:

| Memory | Owner | Freed when |
|---|---|---|
| edict block, string arena | `CEdictStore` (`store.rs:289-298`) | the store is dropped (`store.rs:415-421`) |
| `globalvars_t`, engine table, `playermove_t`, own `cvar_t`s, every cvar string, info buffers | the thread-local `Adapter` (`adapter.rs:189-229`) | `CGame` is dropped (`game.rs:175-181`), or a load fails (`game.rs:106-109`) |
| private data, lent files | `Rc<CMemory>` shared by both | the later of the two |

Nothing ties a `CGame` to the store it was hosted on: `CGame::new` borrows the store only for the call
(`game.rs:79`), and every later event takes whatever context the caller passes.

Evidence:
- **P4, verified (ran)**: safe code only on the Rust side. A game is hosted, its store dropped, a second store made,
  and `Engine::init` called with the same game. Miri: "memory access failed: alloc… has been freed", at the stand-in's
  read of `gpGlobals->pStringBase`, the arena freed at `cmem.rs:36`.
- **Second hosting, verified (ran) with the real library**: `CGame::open`, `Engine::init`, drop both, then the same
  again in the same process. With freed memory poisoned, 23 of the 127 `CVarRegister` calls of the second round read
  default strings that are not UTF-8. They are the freed cvar strings of the first adapter: ReGameDLL's static
  `cvar_t.string` fields still point at them and `engfuncs.rs:543` reads them. Without poisoning the same reads
  happen and return whatever the allocator left there.
- **Failed load, verified (read)**: when `GetEntityAPI2` fails after `GiveFnptrsToDll` succeeded, `fail` drops the
  adapter (`game.rs:106-109, 123-125`), so the library is left with a dangling `gpGlobals`. The readable spans added
  at `game.rs:85-87` stay registered.
- **Process exit, not verified**: the library's static destructors run after the test's memory is gone. The runs
  exit cleanly, so no destructor on this path touches engine memory; that is an observation, not a guarantee.

Why it matters now: 6c brings a host binary, map changes and client state. A host that rebuilds its engine for a
restart, or a second test in the same binary, walks straight into this.

Remediation:
1. Treat everything a real library has seen as having process lifetime. The simplest sound form is to leak it on
   purpose: when the library is a `SharedObject`, `CGame::drop` and the failure path keep the adapter state, and the
   edict block and arena are held by a shared owner (`Rc`) that the adapter also holds, so dropping the store cannot
   free them.
2. Record the region base in `CGame` and check at every top-level call that the context's store is that store;
   refuse the call otherwise.
3. Refuse a second hosting of a real library in the same process, even after the first was dropped (the same claim
   as in C3, never released). Real unloading (`dlclose`, cvar unlinking, static destructors) is not worth building
   for a temporary adapter.
4. Add the three cases as tests: store dropped first, game dropped first then C-visible memory still valid, second
   hosting refused.

#### C2. Entity-reference accessors break Stacked Borrows when a reference names the record itself

`CEdict` wraps the whole `edict_t` (`store.rs:28-29`), so the `&mut CEdict` that `get_mut` returns
(`store.rs:444-447`) covers the record's `free` and `serialnumber` words. The three reference fields (`owner`,
`groundentity`, `aiment`) translate through the thread's `Region`, which reads those two words through the raw base
(`region.rs:77`, `:83`, called from `store.rs:97-104`). When the reference names the record being accessed, that raw
read lands inside the live `&mut`.

Evidence, **verified (ran)**:
- **P1**: `get_mut(1).set_owner(Some(id of slot 1))`. Miri, Stacked Borrows: "not granting access to tag … because
  that would remove [Unique for …] which is strongly protected", at `region.rs:77`.
- **P2**: C writes `pev->owner = ENT(pev)`; Rust then calls `r.owner()` on a `&mut` record and `r.set_health(..)`
  after it. Miri, Stacked Borrows: the `&mut` was "invalidated … by a read access" at `region.rs:83`, and the next use
  is undefined behaviour.
- **P3** (control, another record as owner): passes.
- Under Tree Borrows P1 and P2 pass.

So this is undefined behaviour under one of the two models the project requires
(`docs/game-interface.md` 17.4, 19), reachable from the safe `Record` trait, and in P2 triggered by a value that C
chooses. No miscompilation is expected from it with today's compiler, because neither word is written during the
call **[inferred]**. The engine does not reach it today: it writes only `groundentity`, from a trace that skips the
moving entity (`phys.rs:651, 659, 1253, 1383`, `pmove.rs:300`) **[verified (read)]**. A native entity class over the
C store in S5 that sets itself as owner would.

Remediation (either removes the overlap; the first is smaller):
- Make the record type cover `entvars_t` only: `get`/`get_mut` return a reference to the `v` field (taken with
  `addr_of_mut!` from the raw base), and `reset` finds its own edict by address arithmetic. A `&mut` record then
  never spans `free`, `serialnumber` or `pvPrivateData`.
- Or keep the engine-side mirror of `free` and `serial` in a side table that `Region` reads, and write the C words
  only in `slot_init`/`slot_free`.
- Add P1 and P2 to `tests/boundary.rs` so Miri keeps checking them.

#### C3. "One library per process" (rule 6) is enforced per thread only

`adapter::installed()` and `region::install` are thread-locals (`adapter.rs:227-238`, `region.rs:109-125`), and
`CGame::open` is a safe function. Two threads can each make a store and open the same `cs_server.so`: `dlopen`
returns the same object, the second `GiveFnptrsToDll` overwrites the library's one copy of the engine table and
`gpGlobals`, and from then on the first thread's game runs against the second thread's memory, with no
synchronisation. **Confirmed by reading**; the implementer lists it as a limit (`s4-results.md` 6b-4, last row).
`cargo test` runs tests of one binary on parallel threads, so a second real-library test in `tests/map_load.rs` is
enough to trigger it.

Remediation: a process-wide `AtomicBool` claimed in `SharedObject::open` (or in `CGame::new` for any library that
is not a declared test stand-in), never released (see C1). One line of state, and rule 6 becomes true.

### 4.2 High

#### H1. Internals are public safe functions whose misuse is undefined behaviour

`lib.rs:40-48` exports every module. Several public safe functions rely on a contract only a comment states:

| Function | Contract | Evidence |
|---|---|---|
| `Region::is_valid`, `serial`, `id_of`, `ptr_for` (`region.rs:75-101`); `Region` is `Copy` | the store still exists | **P5, verified (ran)**: a `Region` kept past its store reads freed memory |
| `CMemory::add_readable` (`cmem.rs:183-185`), reachable through `CEdictStore::memory()` | the span is readable for as long as the memory lives | **P6, verified (ran)**: a span outside any allocation becomes a `&[u8]` in `store.rs:397` |
| `GameLibrary::readable_spans` (`library.rs:43-44`), a safe trait | the same | read |
| `CMemory::free_private`, `return_file` (`cmem.rs:146-148`, `:166-168`) | C no longer uses the block | read |
| `active::try_cx`, `with_cx` (`active.rs:67-84`) | the closure does not call `try_cx` again and does not call into C | read: a nested call makes a second `&mut` from the same raw pointer (`active.rs:82`) |

Inside the crate each contract is kept **[verified (read)]**. The defect is that the crate boundary does not hold
them, so "unsafe is isolated in `csrs-gamedll`" is true of the keyword and not yet of the obligations.

Remediation:
- Public surface: `CEdictStore`, `CGame`, `Config`, `LoadError`, `report`, and `GameLibrary` as an `unsafe trait`.
  Everything else `pub(crate)`; what `tests/` needs goes behind a `testkit` feature or into unit tests.
- Make `try_cx` take the pointer out of the cell while its closure runs and put it back after. A nested call then
  finds no context and is refused, so the rule is enforced by the mechanism instead of by a comment.

#### H2. Refusing engine calls from a hook contradicts ReGameDLL's source, and 6c needs nested calls

Rule 4 withdraws the context while `SetAbsBox` or `OnFreeEntPrivateData` runs and justifies it with "the reference
engine shows it never does" (`lib.rs:30-33`, `game-interface.md` 7.3 R4). That is a measurement of two sessions.
The source says otherwise **[verified (read)]**:

- `OnFreeEntPrivateData` (`dlls/cbase.cpp:1617-1666`), for a weapon that is its owner's active item, calls
  `RetireWeapon` (`:1633`) → `GetNextBestWeapon` (`dlls/weapons.cpp:1745-1752`) → `SwitchWeapon`
  (`dlls/multiplay_gamerules.cpp:3375`) → `Deploy` (`dlls/player.cpp:8796`) → `DefaultDeploy`, which calls
  `ALLOC_STRING` twice (`dlls/weapons.cpp:1499-1500`) and sends the weapon animation message.
- `CPointBaseCommand::OnDestroy` (`dlls/addons/point_command.cpp:133-150`), called from the same hook, runs server
  commands and `SERVER_EXECUTE`.
- `CCSBotManager::OnFreeEntPrivateData` (`dlls/bot/cs_bot_manager.cpp:1908-1927`) calls `INDEXENT` for every client
  slot. This one works today, because index conversions need no context.

In C all of these simply work. Here the first returns `string_t` 0 for the new view model and drops the message,
and each is counted as "refused". The run stays memory-safe; the game's behaviour diverges. When the first path
fires in ordinary play was not established (the common grenade and C4 paths remove the item from the inventory
first) **[not verified]**; `REGAMEDLL_FIXES` is defined in this build (`regamedll/CMakeLists.txt:380`), so the path
is compiled in.

The same rule blocks what 6c is already known to need. `StartFrame` → `pfnRunPlayerMove` (carried in
`s4-results.md` 6b-7) is a service that must call `CmdStart`, `PlayerPreThink`, `PM_Move`, `PlayerPostThink` and
`CmdEnd` in C while `StartFrame` is still on the stack. Rule 4 says a trampoline's closure "never calls into C", the
engine asserts against nested events (`csrs-engine/src/lib.rs:674`), and the function pointers needed are in `CGame`
(`game.rs:54-61`), which the trampolines cannot reach. Deferring the move until `StartFrame` returns would change
what the next bot in the same frame sees.

Recommended direction: **lend the context down instead of withdrawing it.**
- The engine passes a reborrow of its context into every call that can reach C: an engine-level legacy-hook object
  (`on_free(&mut Cx, slot)`, `abs_box(&mut Cx, slot)`) replaces the three store hooks, and a `run_player_move`
  service takes caller-supplied hooks in the same way.
- The adapter publishes that reborrow for the nested call (`with_active` already nests correctly), and `try_cx`
  takes the pointer while it uses it (H1). Every `&mut` is then a child of the one below it on the stack, at any
  depth, which is the discipline both borrow models accept **[inferred; to be shown under Miri]**.
- The engine re-reads its slot state after a hook returns, as C does after `SV_FreePrivateData`.
- Native games keep rule G3 unchanged: a native game installs no legacy hooks and gets data and notifications.

This needs a design note and a decision before 6c code is written.

#### H3. The string arena is fixed, fills in normal play, and then answers C with 0

`Arena` is one block that "refuses loudly instead of growing" (`cmem.rs:44-46, 77-79`); a full arena makes
`alloc_string` return `StrId::EMPTY` and count it (`store.rs:449-457`), and the `AllocString` trampoline hands that 0
to C (`engfuncs.rs:813-820`). The size is the caller's; M1 uses 1 MiB (`tests/map_load.rs:23`).

ReGameDLL allocates at run time, not only at load **[verified (read)]**: every weapon deploy allocates the view and
player model names (`dlls/weapons.cpp:1499-1500`, under `REGAMEDLL_API`, defined at `CMakeLists.txt:381`), and
`GiveNamedItemEx` allocates the class name of every item given (`dlls/player.cpp:6561-6563`). The pool is emptied
only at a map change, and the reference configuration runs with `mp_timelimit 0`. At roughly 36 bytes per deploy,
1 MiB is about 29,000 deploys **[inferred]**: hours, not seconds, but certain on a server that stays on one map.
After that, players lose their weapon models and `CREATE_NAMED_ENTITY(0)` fails, while the 32-bit C engine keeps
allocating.

Remediation: grow by adding blocks and never move one. On i686 a `string_t` is a wrapping 32-bit difference from
`pStringBase`, so a block anywhere in the address space is addressable; `Arena::at` becomes a range lookup over the
blocks. Keep the counter, and treat a refused allocation as a server error, not as an empty string. This belongs in
the D24 text (section 7).

### 4.3 Medium

#### M1. Unsupported slots return to C with out-parameters unwritten

The 97 stubs count the call and return zero or null (`engfuncs.rs:1310-1349`). For slots with out-parameters
(`TraceLine`, `TraceHull`, `TraceToss`, `TraceMonsterHull`, `TraceModel`, `GetAimVector`, `VecToAngles`,
`GetBonePosition`, `GetAttachment`, `GetPlayerStats`, `CRC32_Init`) C then reads whatever was on its stack, and for a
trace that includes an edict pointer it will dereference. That is the "invented success" the plan rules out
(`game-interface.md` 19), and it turns a missing slot into undefined behaviour inside the process instead of a clean
stop. M1 calls no stub, so nothing is wrong today; the first browser session in 6c is where it bites.

Remediation: a stub stops the server by default (abort after writing the report), with an opt-in "continue" mode for
exploration that at least zero-fills the out-parameters it knows.

#### M2. Panics: caught, but not acted on, and not everywhere

- A caught panic is recorded and C continues with the slot's failure value (`engfuncs.rs:42-50`). The engine may be
  half-way through an update at that point. Nothing stops later calls. Recommended: set a poisoned flag, refuse every
  later trampoline call, and re-raise from the top-level `call_arg` (`game.rs:217-223`) once C has returned.
- Every trampoline does work before its guard: argument decoding, `report::call` and `report::enter`
  (`engfuncs.rs:53-59, 152`), `adapter::with` (`:431, :1012`), and in `CreateNamedEntity` an engine call
  (`:310`). A panic there leaves an `extern "C"` function. On the toolchain in use that is a process abort; on the
  declared minimum, `rust-version = "1.80"` (`Cargo.toml:11`), it is undefined behaviour. Recommended: one macro that
  puts the whole body inside the guard, and a declared minimum of 1.81 or later.
- A C++ exception from the library (allocation failure) would unwind through Rust frames, which is undefined.
  Unlikely; worth one sentence in the rules **[not verified whether the library is built with exceptions]**.

#### M3. M1 proves the call sequence; it compares far less than the reference recorded

What M1 shows is real: 6,271 calls in order and depth, reproduced in this review from a clean export. Its limits:

- **One argument per call.** `c_arg` falls back to the `name` field (`tests/map_load.rs:88`), so a call whose
  reference record has other fields is compared by name and edict only. The reference log holds, unused
  **[verified (read), `docs/calllog-format.md:73-108` and the log]**: the entity state after every `Spawn`,
  `SetModel`, `SetSize` and `SetOrigin` (`model`, `mi`, `org`, `ang`, `mins`, `maxs`, `absmin`, `absmax`, `solid`,
  `mt`, `flags`, `eff`, `nt`, `sf`); `SetAbsBox`'s box, origin and velocity; `Spawn`'s result; `KeyValue`'s `handled`;
  `MakeVectors`' three vectors; `CVarRegister`'s default and flags; `CVarSetFloat`'s value; `ServerActivate`'s count;
  and `globals->time` (`t`) on every game call. In the per-function table of this review's run, `dll.Spawn` (101
  calls) and `dll.SetAbsBox` (66) have 0 arguments and 0 answers compared.
- **"Not recorded by us: 0" overstates.** That column counts fields the harness extracted from the reference and the
  adapter did not log. Fields the harness never extracts are not counted at all.
- **The store's field translation is therefore not checked against C anywhere.** A wrong offset, a wrong abs box or
  a wrong link would pass M1 as long as the game made the same calls.
- **20 of the 62 implemented slots are never called by the real library in M1** (from `coverage.tsv`), among them
  `pfnSetOrigin`, `pfnSetSize`, `pfnCreateEntity`, `pfnTime`, `pfnFreeEntPrivateData`. Fifteen of those are not
  called by the stand-in either: `SetSize`, `AngleVectors`, `CreateEntity`, six `Write*` slots, `CVarGetString`,
  `PvEntPrivateData`, `FreeEntPrivateData`, `SzFromIndex`, `Time`, `PEntityOfEntIndexAllEntities`. No test calls
  them through the table (a unit test covers the vector arithmetic behind `AngleVectors`).
- **Random results are not compared**, only bounds. 6a showed the seed of a capture can be found; with it the
  comparison could include results and continue past activation.
- **The test passes when its inputs are missing** (`tests/map_load.rs:207-210`) and is compiled out off i686, so the
  workspace run never executes it. Only a hand-typed `docker run` does.

#### M4. The Miri stand-in misses the cases where the defects are

Miri found a real bug in 5a, and the committed boundary test is clean in four modes. This review's six probes show
what that clean result does not cover: P1, P2, P4, P5 and P6 are each undefined behaviour in the same crate, reached
with a few lines. The stand-in:

- never produces a self-referential edict pointer (C2);
- never keeps an edict pointer across top-level calls and writes through it later (`KEPT` is only compared by
  address, `tests/boundary.rs:41, 234, 418`);
- never reaches `Think`, `Touch`, `Blocked`, a second map, a second store, a drop in the other order, or a second
  hosting (C1);
- never frees or allocates private data from inside a hook, never panics inside a service, never fills the arena;
- creates a Rust `&mut` in its `SetAbsBox` (`tests/boundary.rs:260`), which C does not;
- runs with 64-bit layouts and a workaround for the ±2 GiB reach of a `string_t`, not the i386 layouts the real
  process uses;
- never calls the three variadic slots (the assembly entry is checked only by M1, on one `AlertMessage`).

None of this is a criticism of using Miri; it is the right tool. The statement to correct is "no undefined
behaviour": the accurate one is "none on the paths the stand-in takes". Miri also cannot see the real library at
all, which the documents do say.

#### M5. Requirement 18.2 item 1 is open, and the C store drops `AbsBoxRule`

`game-interface.md` 18.2 requires that the engine give the same per-tick hashes on the C-layout store as on the
native store for the same scenario. No test outside `csrs-gamedll` names `CEdictStore` **[verified (read)]**, so the
100-odd accessors, the pointer and string translation, and the engine's physics have never run on the C store
except through ReGameDLL's map load. That comparison is also the natural Miri workload for the accessors.

Related: `CEdict::set_abs_box_rule` is a no-op and `abs_box_rule` always answers `Standard`
(`store.rs:144-147`), while `link_abs_box` always defers to the game (`store.rs:492-505`). ReGameDLL's
`DispatchObjectCollsionBox` applies the standard box to an edict without private data (`dlls/cbase.cpp:610-619`).
So a native Rust class living in the C store in S5 gets the standard rule whatever it asked for, and the
`AbsBoxRule` path is never exercised until ReGameDLL is gone. The C store needs a per-slot side table for
native-only record state (the rule, and who owns the slot), and should call C's `SetAbsBox` only for C-owned slots.

#### M6. Foreign strings and non-UTF-8 text

- `CEdictStore::resolve` reads a `string_t` outside the arena only if it lies in a private block, a lent file, a
  fixed block or a readable segment of the library recorded at load (`store.rs:386-412`, `cmem.rs:189-208`).
  Anything else reads as empty and is counted. That fails closed, which is right for safety. It is not what C does:
  `MAKE_STRING` of a stack buffer, of heap memory the library allocated itself, or of text the adapter returned
  (a cvar string, an info value) is valid in C. ReGameDLL has call sites that pass a caller's pointer straight to
  `MAKE_STRING` (`dlls/cbase.cpp:927`, `dlls/util.cpp:1477`, `dlls/weapons.cpp:278`, `dlls/player.cpp:6542`); whether
  any caller passes a stack buffer was not traced **[not verified]**.
- Text that is not UTF-8 reads as **empty** from the store (`store.rs:405-411`) and lossily from arguments
  (`engfuncs.rs:96-109`). GoldSrc strings are bytes; player names and chat in legacy code pages are ordinary. This
  is a property of the native interface (`&str` in `EntityStore::string`), not only of the adapter, and 6c is where
  names arrive.

Options, for the D24 discussion: resolve foreign addresses through a read that cannot fault (for example
`process_vm_readv` on the own process, copied out), which matches C for every readable address and stays
fail-closed; and decide the text type at the interface (bytes, or a documented lossless mapping) before client
names flow through it.

#### M7. The store calls game code, and legacy hooks live in the permanent trait

`EntityStore` now has three jobs: records, the string pool, and `slot_init`/`slot_free`/`link_abs_box`
(`csrs-game/src/record.rs:249-271`). The last three exist because the generic engine has no way to call the game in
the middle of a service (rule G3), so the C game is reached through the store, which holds the library's function
pointers (`store.rs:262-265, 297`). It works and a native store ignores it, but it inverts the layering (data
calling behaviour) and it is the mechanism H2 shows to be too weak. Moving the hooks to an engine-level legacy-hook
object, as H2 recommends, removes them from the permanent trait at the same time.

### 4.4 Low

| ID | Finding | Where |
|---|---|---|
| L1 | `CEdictStore::new` accepts any capacity; an index above 65,535 is truncated into `EntityId`. Cap it at the protocol's limit | `store.rs:337-357`, `region.rs:90` |
| L2 | A panic in `Arena::new` after the region is installed leaves the region installed and the block leaked | `store.rs:345-350` |
| L3 | Rule 1 is true of what C **keeps**; pointers to `c""` literals are returned to C from a reference (read-only, harmless). Rule 2 covers edict pointers only; other pointers are trusted, as C does. Say both in the rules | `engfuncs.rs:592-606`, `lib.rs:23-26` |
| L4 | The native pool returns `EMPTY` for `alloc("")`, the C arena a new id (as C). Engine code must test emptiness by text, never by id; none does otherwise today | `csrs-game/src/strings.rs:62`, `cmem.rs:73-88` |
| L5 | `prepare` calls the engine (`cx.cvar`) inside `adapter::with`, against the module's own borrow rule; and it syncs every cvar link before every call | `game.rs:194-209`, `adapter.rs:6-8` |
| L6 | `touch` passes a null `trace_ent` for a stale hit, where C always passes an edict; `on_edict` and `pair` skip a stale handle without a note | `game.rs:259-273, 434-455` |
| L7 | After `shutdown()` the game can still be called | `game.rs:165-172` |
| L8 | The assembly entry has no unwind information and a fixed global symbol name. Its stack alignment, argument order and `va_list` are correct for i386 cdecl | `engfuncs.rs:704-725` |
| L9 | At a level change the order of `ResetGlobalState` and `GetGameDescription` differs from C's `SV_ChangeLevel` path; both are pure, and no reference log of a level change exists yet | `game.rs:342-359`, Xash `sv_save.c:2077-2101` |

## 5. The six soundness rules

| Rule (`lib.rs:22-35`) | Enforced? | Sufficient? |
|---|---|---|
| 1. Pointers published to C come from raw allocation bases | Yes, at every publication site read: region, arena, private data, `CBox`, `CText`, `InfoBuf` | Needs a seventh rule beside it: **how long** that memory lives (C1) |
| 2. Pointers from C are checked by address | Yes for edict and `entvars_t` pointers | Yes, once its scope is stated (L3) |
| 3. No Rust reference into edict memory while C runs | Yes, by the borrow checker: every path into C takes `&mut` of the store or of the context | No: it says nothing about a `&mut` record and the raw reads of `Region` at the same time (C2) |
| 4. Context published per call, withdrawn in hooks | Yes as written; by convention only for nested `try_cx` (H1) | No: it forbids what ReGameDLL does and what 6c needs (H2) |
| 5. Every trampoline catches panics | The body, not the prologue (M2) | No: nothing happens after the catch (M2) |
| 6. One thread, one library per process | Per thread only (C3) | Needs "one hosting per process, ever" (C1) |

Proposed wording after the corrections:
1. as now, for every pointer C keeps;
2. as now, for edict and `entvars_t` pointers;
3. no Rust reference into edict memory while C runs, and no raw read of a record's words while a `&mut` to that
   record exists;
4. the context is lent down the stack: published only from a reborrow the engine passed for that call, taken while
   in use;
5. the whole trampoline is inside the guard; a caught panic poisons the adapter and is re-raised at top level;
6. one real library, hosted once per process, on one thread;
7. memory a real library has seen is never freed.

## 6. Architecture

- **Native engine and legacy adapter are separate.** Verified: `csrs-engine` depends on `csrs-game`, `csrs-world`,
  `csrs-bsp`, `csrs-text` and the protocol crates, not on `csrs-abi` or `csrs-gamedll`; the native crates carry
  `#![forbid(unsafe_code)]`; nothing depends on `csrs-gamedll`.
- **Is unsafe isolated?** By crate, yes. By obligation, not yet (H1).
- **Single owner of entity state.** Yes. The engine's slots are the authority for `free` and `serial`; the words in
  the C record are projections written at `slot_init`/`slot_free`, and every handle built from them is resolved
  again by the engine (`csrs-engine/src/lib.rs:632-636`). Shared fields live only in the record. The cvar structs,
  `globalvars_t` and the trace globals are one-way projections, as O3 requires. One projection is still open: values
  the game writes back (`force_retouch`, direct writes to a `cvar_t`) are not read (`s4-results.md` 6b-4).
- **Are temporary C requirements leaking into the permanent design?** Moderately, and visibly: the slot hooks and
  the string pool in `EntityStore` (M7, D24), C integer types in a few record fields, `map_start` named after
  `ResetGlobalState`. All are default methods a native store ignores, and all are reversible. The one to remove
  rather than keep is the hook mechanism.
- **Does it support replacing ReGameDLL piece by piece in S5?** In outline yes: one store, one `Record` trait, two
  kinds of class. Three gaps to close first: native-only record state has nowhere to live in the C store (M5), the
  hybrid needs the nested-call design (H2), and no test has yet put one Rust entity next to ReGameDLL's (the plan's
  own risk 7). The hybrid also ends in a switch of store, from C layout to native, on the day the last C class
  goes; M5's hash comparison is what makes that switch a non-event.
- **Independence from i686 and C/C++.** Preserved for the end state: the fully native configuration builds for
  `wasm32-unknown-unknown` and gives equal hashes on three targets. Every hybrid configuration stays i686 for as
  long as one C class remains. Keep the three-target run as the gate.
- **Native and WebAssembly portability.** Not affected by 6b: the changes to `csrs-game` and `csrs-engine` are safe
  Rust with no new dependency. Four thread-locals exist, all inside the adapter, which principle P4 allows.

## 7. Decision D24

**Recommendation: accept, with modifications.**

The core argument holds **[verified (read)]**. With `USE_QSTRING` on 32-bit (`regamedll/CMakeLists.txt:386`,
`dlls/qstring.h`), ReGameDLL computes `STRING()` itself from `pStringBase`, makes `string_t` values the engine never
issued (`MAKE_STRING`), stores them in its own objects and tests them against zero. A translation table could not
cover values that originate in C. So the pool's memory must be where C looks, and the id must be the offset. Given
that, the pool has to belong to whatever owns the C-visible memory, and a record's string fields mean nothing
without it; keeping the two together is coherent, and the native store loses nothing.

Examined point by point:

| Aspect | Assessment |
|---|---|
| Pointer stability | Good: one block, never moved; C pointers into it stay valid for the map |
| Pool growth | **Must change** (H3): fixed size, then 0 to C. Grow by blocks |
| Offset validity | Offset 0 is the empty string, as `iStringNull`. Offsets outside the arena fail closed. Gaps in M6 |
| Ownership | **Must change** (C1): the store owns the arena alone while the library and the adapter hold raw pointers to it. Shared or process-lifetime ownership |
| Map transitions | `clear` resets the fill mark, so an old offset names a new string afterwards (C would read freed memory). The engine keeps no id across the clear **[verified (read)]**, and the order is right: every slot is freed, with the game's hook still able to read class names, before the strings go (`csrs-engine/src/lib.rs:987-999`). Untested with the real library: no test loads a second map |
| Cleanup | Private data and files are tracked by address, freed once, and reported if foreign; verified by M1's teardown (89 blocks, 0 left) |
| Native usability | Unchanged for a native game: `alloc_string`, `string`, an opaque id. Two things to write down: an id is never compared with anything but `EMPTY`, and emptiness is tested by text (L4). Text type: M6 |
| Removing ReGameDLL | Reversible. The engine reaches strings only through three trait methods, so the pool can return to the engine, or stay with the native store, without touching engine code |

Modifications to write into D24 before it is decided:
1. The arena grows by blocks and never returns 0 for a failed allocation without stopping the server.
2. The arena and the edict block share an owner with the adapter (or have process lifetime under a real library).
3. The set of memory a foreign `string_t` may name is specified, with the stack and adapter-owned text either
   included or explicitly excluded with a measured reason; non-UTF-8 text does not read as empty.
4. The three string methods move to their own small trait or associated type of the store, so `EntityStore` keeps
   one job and the end state can relocate the pool without an interface change.
5. A two-map test with the real library is part of accepting it.

## 8. The two permitted M1 differences

### 8.1 `ResetGlobalState` once instead of twice: explained, benign

The documents say the cause in C "was not determined". It is in the host state machine **[verified (read)]**:

1. `map <name>` runs `COM_LoadLevel` (`engine/server/sv_cmds.c:215`), which sets the next state and calls
   `SV_ShutdownGame` itself (`engine/common/host_state.c:69-89`, the call at `:88`).
2. `SV_ShutdownGame` calls `SV_ClearGameState` when no saved game is being loaded (`engine/server/sv_init.c:761-764`),
   which calls `pfnResetGlobalState` (`engine/server/sv_save.c:2023-2029`). First call.
3. The frame loop then moves to `STATE_GAME_SHUTDOWN` (`host_state.c:169-170`) and runs `Host_ShutdownGame`
   (`:222-223`, `:135-137`), which calls `SV_ShutdownGame` again. Second call.
4. Then `STATE_LOAD_LEVEL` runs `SV_SpawnServer`, whose `GetGameDescription` is the next line of the log.

The earlier `SV_ClearGameState` in `SV_Init` (`sv_main.c:1090`) makes no call because the library is not loaded yet.
ReGameDLL's function clears its global-state list and sets one flag (`dlls/saverestore.cpp:1101-1107`); calling it
twice equals calling it once. The test folds only consecutive repeats of that one name at the same depth
(`tests/map_load.rs:131-133`), which cannot hide another call. **This difference does not mask an adapter defect.**
The documents can replace "not determined" with the four steps above.

### 8.2 The extra `ForceCam` message: explanation confirmed by experiment

Source **[verified (read)]**: the three members are declared at `dlls/gamerules.h:826-828`, compared with the cvars
at `dlls/multiplay_gamerules.cpp:2415-2417`, and assigned only at `:2425-2427`; they appear nowhere else in `dlls/`.
The constructor (`:366`) does not set them, and the object comes from plain `new` (`dlls/gamerules.cpp:142`), so
their first values are whatever `malloc` returned.

Experiment **[verified (ran)]**, the M1 test unchanged, three runs:

| `malloc` returns | `ForceCam` taken out of our log | Calls equal |
|---|---|---|
| reused heap (default) | 1 | 6,271 of 6,271 |
| zero-filled (`MALLOC_PERTURB_=255`) | **0** | 6,271 of 6,271 |
| filled with `0xFE` (`MALLOC_PERTURB_=1`) | 1 | 6,271 of 6,271 |

With zeroed allocations the message disappears and our log equals the reference with no exception. That is what
the explanation predicts and what a stray write by the adapter would not produce. The same runs poison freed
memory, and the logged behaviour did not change, so no read of freed `malloc` memory influences the load.
**This difference does not mask an adapter defect.** It is undefined behaviour in the reference library, as stated.

Two remarks on the test's handling of it:
- The filter removes the message only when the reference has none and ours has one in the first `StartFrame`
  (`tests/map_load.rs:168-183`). That is narrow enough.
- Run M1 with `MALLOC_PERTURB_=255` as the standard form and the filter is not needed at all; keep one run with a
  non-zero fill as a cheap poison check.

## 9. Testing methodology

**Miri and the stand-in.** Covered in M4. The stand-in is a Rust model of a C program written by the author of the
code it tests, so it exercises the patterns the author thought of. It should be extended from the outside in: one
case per rule violation that must be refused, and one per C habit that must keep working.

**Shared assumptions in the differential test.** The reference log comes from `csrs-spy` on the C engine, ours from
the adapter's `report`; the harness rewrites the reference into the adapter's vocabulary. Two things are independent
and valuable: the slot order (the project's documents state that the layouts of `csrs-abi` are asserted against clang's record
layouts of the engine's headers; not re-checked in this review) and the edict identities (C's own `serialnumber` against the Rust engine's slots). One thing is shared:
the adapter decides what is logged, and the harness compares only that. The weakness is coverage, not a common bug
(M3).

**Random numbers and time.** The engine's generator is seeded explicitly and M1 uses a fixed seed, so runs are
repeatable. Results are not compared because C seeded from its clock. The settle frames do not advance time, so
`Think` scheduling against `globals->time` is not exercised by M1 at all; the reference's `t` field is recorded and
unused.

**Cross-platform.** The three-target hash comparison covers the native store and the synthetic game only. The C
store is in none of it (M5).

**Tests that would materially raise confidence**, in order of value for effort:

1. **Compare what the reference already holds** (M3): entity state after `Spawn`, `SetModel`, `SetSize`,
   `SetOrigin`; `SetAbsBox` boxes; `Spawn` results; `KeyValue` handled; `ServerActivate`'s count; `MakeVectors`
   outputs (this also tests the claim about the platform `libm`); `CVarRegister` and `CVarSetFloat` values;
   `globals->time` per call. No new recording is needed.
2. **The engine's synthetic scenario on `CEdictStore` against `NativeStore`**, equal per-tick hashes, with a short
   version under Miri (M5). One test covers every accessor and the pointer translation.
3. **Lifecycle with the real library**: two maps in sequence and back, compared with a C level-change log; the drop
   orders and the refused second hosting of C1; each under both `MALLOC_PERTURB_` fills.
4. **Stand-in cases for each finding**: P1 to P6; an edict pointer kept across calls and written in `Think`;
   `Touch` and `Blocked`; private data freed and allocated from inside a hook; a panic inside a service (through a
   context wrapper) with the poisoned state checked; a full arena; a table-driven bad-pointer case for every slot
   that takes an edict (null, mid-record, before, past, free slot).
5. **Seed alignment** (the 6a method), so random results are compared and the comparison continues through idle
   frames to the first client.
6. **Miri on a 32-bit target**, for the real layouts and a `string_t` without the reach workaround. Needs the
   sysroot built once with the network.
7. **Valgrind memcheck on the M1 binary.** It sees both the Rust side and the unmodified library, and would report
   the `ForceCam` read directly. It needs a package in a container image, so it needs approval.
8. **M1 as a script** that fails when the library, the game data or the reference log is missing.

## 10. What holds

Stated so the corrections are read in proportion:

- The ABI mirrors contain only integers, floats, raw pointers and optional function pointers. Nothing C writes into
  them can form an invalid Rust value **[verified (read), `csrs-abi/src/types.rs`]**.
- Rule 3 is enforced by the type system, not by care: a record reference borrows the store, and every way into C
  needs the store or the context exclusively.
- Private data cannot be freed twice or freed by a foreign pointer: blocks are tracked by address
  (`cmem.rs:134-148`), and the order around the hook follows `SV_FreePrivateData` (`sv_game.c:947-960`).
- The free order matches C: unlink, the game's hook on the record as it was, then the serial and the cleared fields
  (`csrs-engine/src/lib.rs:737-771` against `sv_game.c:990-1018`).
- The variadic entry point is correct for i386 cdecl, and its one use in M1 compares equal.
- A stale handle never becomes a pointer to the slot's next occupant (`region.rs:96-101`).
- M1 is reproducible from a clean export, and its teardown returns every private block through the game.
- The documentation is candid about limits (for example the per-thread check). Most of what this review adds is
  consequence and evidence, not discovery of something hidden.

## Appendix A. Probes and commands

All probes were run in a scratch copy of `3574a75` (`git archive HEAD | tar -x`), with a copy of the repository's
offline cargo registry. No file of the repository was changed.

**Miri probes** (a test file `crates/csrs-gamedll/tests/probe.rs` in the scratch copy; `csrs-miri` image, offline,
`cargo +$MIRI_NIGHTLY miri test -p csrs-gamedll --test probe -- --exact <name>`; Tree Borrows with
`MIRIFLAGS=-Zmiri-tree-borrows`). Each starts from `CEdictStore::new(8, 256)`, `grow_to(4)`, `slot_init(i, 7)`.

| Probe | Body | Stacked Borrows | Tree Borrows |
|---|---|---|---|
| P1 | `get_mut(1).set_owner(Some(EntityId::new(1, 7)))` | undefined behaviour, `region.rs:77` | passes |
| P2 | raw write `(*region.ptr(1)).v.owner = region.ptr(1)`; `let r = get_mut(1); r.owner(); r.set_health(1.0)` | undefined behaviour at the second use of `r`; invalidated at `region.rs:83` | passes |
| P3 | as P2 with slot 2 as owner, set through `set_owner` | passes | not run |
| P4 | a library whose `GameInit` reads `*gpGlobals->pStringBase`; `CGame::new` on store A; drop A; store B; `Engine::new(B)`; `init` | undefined behaviour: use after free of the arena | not run |
| P5 | `let r = store.region(); drop(store); r.is_valid(0)` | undefined behaviour: use after free | not run |
| P6 | `store.memory().add_readable(arena_base + 4096, 16); store.string(StrId(4096))` | undefined behaviour: dangling `&[u8]` | not run |

**M1, three runs** (`csrs-rust-i686` image, offline; the library, the reference log and the game data mounted
read-only):

```
cargo test -p csrs-gamedll --target i686-unknown-linux-gnu --test map_load -- --nocapture
  with CSRS_GAMEDLL=<repo>/target/refs/regamedll-x87/cs_server.so  GAME_DATA=<game-data>
       CSRS_CALLLOG=<repo>/e2e/s05/out/calllog-dust2-v3/calllog.jsonl
  and, for the second and third run, MALLOC_PERTURB_=255 and MALLOC_PERTURB_=1
```

Each printed 6,271 calls compared, edicts 893/893, arguments 5,955/5,955, answers 817/817, teardown 89 blocks to 0;
"ForceCam … taken out" was 1, 0 and 1.

**Second hosting** (a test file `tests/rehost.rs` in the scratch copy, same image, `MALLOC_PERTURB_=165`): twice in
one test function, `CEdictStore::new`, `CGame::open`, `Engine::new`, `set_resources`, `init`, then drop the game
and the engine. Output: round 1, 127 `CVarRegister` calls, 0 bad arguments; round 2, 127 calls, 23 bad arguments,
note "pfnCVarRegister (slot 56): text that is not UTF-8, read lossily".

**Miri on a 32-bit target**: `cargo miri test -p csrs-gamedll --target i686-unknown-linux-gnu` failed while
preparing the sysroot ("no matching package named `hashbrown`", offline). Not pursued.

## Appendix B. Sources read

Read on 2026-12-13.

- This repository at `3574a75`: `crates/csrs-gamedll/**`; `crates/csrs-game/src/{record,strings,context,game,id}.rs`;
  `crates/csrs-engine/src/{lib,cx,lump}.rs` (slot, link, load, deactivation, context); `crates/csrs-abi/src/{lib,types}.rs`; `Cargo.toml`; `scripts/cargo.sh`; `experiments/miri/{run.sh,README.md,Dockerfile}`;
  `BUILD-PLAN.md`; `docs/{game-interface,s4-results,STATUS,calllog-format}.md`;
  `e2e/s05/out/calllog-dust2-v3/calllog.jsonl` (local, not committed).
- `~/code/csjs` at `f648675` (read-only):
  - Xash3D, `game/engine/engine/`: `common/host_state.c`, `server/sv_init.c`, `server/sv_save.c`,
    `server/sv_main.c`, `server/sv_cmds.c`, `server/sv_game.c`;
  - ReGameDLL, `game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/`: `CMakeLists.txt`, `dlls/qstring.h`,
    `dlls/gamerules.h`, `dlls/gamerules.cpp`, `dlls/multiplay_gamerules.cpp`, `dlls/saverestore.cpp`,
    `dlls/cbase.cpp`, `dlls/weapons.cpp`, `dlls/player.cpp`, `dlls/addons/point_command.cpp`,
    `dlls/bot/cs_bot_manager.cpp`; and a search of `dlls/` for non-literal `MAKE_STRING` uses.
