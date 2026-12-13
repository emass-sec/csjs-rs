# valgrind (S4 task 6b-R)

**Question.** Under the real ReGameDLL (`cs_server.so`, i686) hosted by `csrs-gamedll` and the Rust engine, does
memcheck report invalid reads or writes, uses of uninitialised memory or leaks, and does each report belong to the
game library (upstream) or to our adapter and engine? Miri cannot answer this: it cannot run the C library
(review section 9, item 7; approved in D26).

**Toolchain** (disposable container, built once with the network, run offline). `Dockerfile` here, image
`csrs-valgrind`: base `rust:1-bookworm@sha256:75d26c23…` (the digest `experiments/miri` and `fuzz` pin),
the i686 target, `gcc-multilib`, `libc6-dbg:i386` and `valgrind` pinned. Versions recorded in the image
(`/opt/package-versions.txt`) on 2026-12-13: valgrind 1:3.19.0-1, gcc-multilib 4:12.2.0-3, libc6:i386 and
libc6-dbg:i386 2.36-9+deb12u15, rustc 1.100.0.

**Command.**
```sh
docker build -t csrs-valgrind experiments/valgrind
GAME_DATA=... [CSRS_GAMEDLL=...] [CSRS_CALLLOG=...] experiments/valgrind/run.sh [map_load] [two_maps]
```
Same inputs as `scripts/gamedll-m1.sh`, mounted read-only; `MALLOC_PERTURB_=255` (the standard form) unless set.
memcheck options: `--track-origins=yes --num-callers=40 --error-limit=no --leak-check=full
--show-leak-kinds=definite`. Logs: `target/valgrind/<test>.{log,out}` (gitignored). The tests are built in debug, so
our frames carry file and line; the library has no debug information, so its frames carry symbol names only.

**How a report is classified.** By its stack and, for uninitialised values, by the origin memcheck tracked: a
report whose faulting frame and origin are both inside `cs_server.so` is **upstream**; a report with the faulting
frame or the allocation in `csrs_*` code (or in memory we hand C) is **ours**.

**Result (2026-12-13)** [verified, ran]:
- **M1** (`map_load`): passes under memcheck (163 s). **5 error contexts, 40 errors, all upstream**: conditional
  jumps in `CHalfLifeMultiplay::Think` on values whose origin is `operator new` in `InstallGameRules` (called from
  `CWorld::Precache` during `DispatchSpawn`): game-rules members the library never initializes. This is the cause
  of the `ForceCam` difference explained in review 8.2, now observed directly. **0 contexts with a faulting frame
  or an origin in the adapter or the engine.** No invalid reads or writes, no syscall-parameter errors.
- **Two maps** (`two_maps`, `de_dust2` ×3 in one hosting): passes (448 s); the same 5 upstream contexts (44 errors);
  none ours. (Leak totals only in that run.)
- **Leaks** (M1 with `--leak-check=full`): 43,768 bytes definitely lost in 17 blocks, 61,654 indirectly. All 17
  records are allocations our Rust code made and owns, in what rule 7 (`crates/csrs-gamedll/src/lib.rs`) retains
  on purpose when a real library is hosted: the jointly owned `CHeap` (edicts, side table, arena, private data and
  lent files: most of the indirect bytes) and the adapter (`Rc<SharedObject>`, `Config`, info buffers, C texts,
  the engine table, the class map, cvar links, the lent-file and server-command maps). `CGame` forgets both when
  dropped, so memcheck reports them lost at process exit. None is allocated in `cs_server.so`.
- Our stand-in tests run under Miri instead, which checks leaks precisely there (the stand-in is not
  process-global, so its memory must be freed, and is).

**Limits.** memcheck sees one map (`de_dust2`) and the frames M1 runs; no players, no `PlayerMove` (6c). It does
not check Rust-level aliasing (Miri's job) and cannot see a bad pointer that lands inside valid memory.
