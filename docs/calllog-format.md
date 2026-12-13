# Engine-call log, format `csrs-calllog` version 1

S4 task 2b. The spy (`crates/csrs-spy`) sits between the Xash3D engine and the unmodified ReGameDLL. With the call log
enabled, it writes every call across that boundary in order, with typed arguments and results. Writer:
`crates/csrs-spy/src/calllog.rs` (target-independent, unit-tested) and `crates/csrs-spy/src/ffi_calllog.rs` (the i686
hooks). Reader: `crates/csrs-spy/examples/calllog_report.rs`. Everything here is **verified** against the writer code
and the recordings of 2026-12-11 unless tagged.

## Recording

```sh
ENGINE=target/refs/engine-sse2/xash REFERENCE=x87-lib+sse2-engine CALLLOG=1 \
  SERVER_ARGS="+sv_hibernate_when_empty 0" e2e/s05/scenario.sh <scenario.scn> <map> <name>
```

- `CALLLOG=1` sets `CSRS_SPY_CALLLOG` in the container. With it unset or `0`, the hooks forward at once and nothing
  is written, so recordings without it are unchanged.
- `SERVER_ARGS` goes before `+map`. Hibernation must be off: the engine counts only real clients for
  `sv_hibernate_when_empty` (`host.c:196-198`, `:458-468`). With fake players alone, the dedicated server sleeps
  50 ms per frame and runs at about 20 Hz instead of 100.
- **Output** (in `e2e/s05/out/<name>/`, gitignored): `calllog.jsonl`, the log, and `calllog-summary.tsv`, with the
  summarized results and the writer's own counters. Both files hold game file names and map entity values, so they
  stay private. A name that is already used is refused, as for every recording.
- **Session end.** The log and the census are written together after the exits of `ServerDeactivate` and
  `GameShutdown`, so both cover the same calls.

## Lines

One JSON object per line. The first line is the header.

| `k` | Meaning | Fields |
|---|---|---|
| `info` | Header | `format` (`"csrs-calllog"`), `version` (1), `reference`, `game_library_sha256`, `engine_sha256`, `layout` (`"i386"`), `entity` (the reference form), then the lists `typed`, `counted`, `message_writes`, `summarized`, `untyped` (engine function names, see below) and `dll` |
| `call` | A call with no nested calls | `d`, `fn`, `t` at depth 0, `a`, `r` |
| `enter` | Start of a call with nested calls | `d`, `fn`, `t` at depth 0, `a` |
| `exit` | End of that call | `d`, `fn`, `r` |
| `frame` | Start of a server frame, written when the engine calls `StartFrame` | `n` (frame number from 0), `t` (`globals->time`), `ft` (`globals->frametime`) |
| `mark` | A director event | `t`, `label` (for example `director start`) |

- **Nesting.** A call's nested lines come between its `enter` and `exit`, one depth deeper. A call that turns out to
  have none is written as a single `call` line. `d` is the depth from 0. An `exit` with no open call is written as
  `{"k":"exit","unmatched":1}` and counted; none has appeared in any recording.
- **Time.** `t` is the engine's `globals->time` when a depth-0 call starts. Nested calls share it, and are left
  without `t`.
- **`a` and `r`** are omitted when they would be empty. `r.r` is the return value. Output parameters and state read
  after the call are further members of `r`.
- **Function names.**
  - `eng.<name>`: an `enginefuncs_t` slot. The names are the census names (`docs/s05-results.md`).
  - `dll.<name>`: a `DLL_FUNCTIONS` slot.
  - `new.<name>`: a `NEW_DLL_FUNCTIONS` slot.
  - `spy.<action>`: what the director did (`join`, `RunPlayerMove`, `cmd`, `step`). The engine calls these actions
    cause are nested inside them.

## Values

- **Numbers.** Integers are written as such. An `f32` is written in its shortest round-trip form, so reading it back
  gives the same bits. A NaN or an infinity is written as a string (`"NaN"`, `"inf"`, `"-inf"`).
- **Vectors** are `[x, y, z]`. A null pointer is `null`.
- **Strings** are written byte for byte: `"`, `\` and newline are escaped, and every other byte outside printable
  ASCII becomes `\u00XX`. A reader gets the bytes back by taking each character's code as a byte.
- **Entities** are written as `"index.serial:classname"`.
  - `serial` is `edict_t.serialnumber`, which the engine bumps when it frees an edict (`sv_game.c:1002`). So the
    same index reused later reads differently.
  - A free edict is `"index.serial!free"`; `null` means no edict.
  - The index comes from the engine's own `IndexOfEdict`, called without counting it. No pointer is ever written.
- **`string_t`** is written as its text. `AllocString` records only the text it was given: its result is an offset
  from `pStringBase` and differs between processes.
- **Traces** are `tr` objects:
  - `as` allsolid, `ss` startsolid, `io` inopen, `iw` inwater;
  - `fr` fraction, `end` endpos;
  - `pd` plane distance, `pn` plane normal;
  - `hit` the entity hit, `hg` hitgroup.
- **Entity state** (`st`, and `r` after placement functions):
  - `model`, `mi` (modelindex);
  - `org`, `ang`, `mins`, `maxs`, `absmin`, `absmax`;
  - `solid`, `mt` (movetype), `flags`, `eff` (effects), `nt` (nextthink), `sf` (spawnflags);
  - `tn` (targetname) and `tg` (target) when set.

## Engine functions: five classes

The header lists every slot by class, so a reader knows what a missing line means.

| Class | Slots | What is written |
|---|---|---|
| typed | 82 (the header's `typed` list) | One line per call with typed arguments and results. Hooked in `ffi_calllog.rs`, except `MessageBegin`/`MessageEnd`, `RegUserMsg` and `Cmd_Argv`/`Cmd_Args`/`Cmd_Argc`, which were already hooked in `ffi.rs` and `ffi_director.rs` and log from there. `AlertMessage` goes through an assembly stub that formats the text with `vsnprintf` before logging it |
| counted | 7: `GetVarsOfEnt`, `PEntityOfEntOffset`, `EntOffsetOfPEntity`, `IndexOfEdict`, `PEntityOfEntIndex`, `FindEntityByVars`, `PEntityOfEntIndexAllEntities` | Nothing: the census counts them. They are cheap index conversions, called hundreds of thousands of times |
| message writes | 8: `WriteByte` … `WriteEntity` | Counted. Their values are in the `MessageEnd` line's `args`, as `[type, value]` pairs in order |
| summarized | 1: `IsCareerMatch` | A histogram of results in `calllog-summary.tsv` (called about 2,600 times in 9 s, always 0) |
| untyped | 61, all slots not named above | One line with the name only, in call order, through a generated logging trampoline (`build.rs`). None was called in the final recordings (`docs/s4-results.md`, task 2b); `EmitAmbientSound`, the one seen earlier, is now typed |

Notes on specific typed functions:
- **`LoadFileForMe`**: the file name, and for a loaded file its length and SHA-256 (`len`, `sha256`). The contents
  are never written. `FreeFile` names the file freed, since the spy keeps the address-to-name map.
- **`MakeVectors`**: the angles in, and the three vectors it sets in the globals (`v_forward`, `v_right`, `v_up`) out.
- **`SetModel`, `SetSize`, `SetOrigin`, `DropToFloor`**: the entity state after the call.
- **`MessageBegin`**: `dest`, `type`, `name` (the user message's registered name), `org` and `target`. `MessageEnd`
  carries `name` and `args`.

Game functions: all 50 `DLL_FUNCTIONS` and 5 `NEW_DLL_FUNCTIONS` are wrapped. `StartFrame` is written by the spy's
own frame hook, which also writes the `frame` line. Notes:
- **`Spawn`**: `r.r` and `st`, the entity state after spawning. **`KeyValue`**: `cls`, `key`, `val`, and `handled`
  after the call.
- **`SetAbsBox`**: `absmin`, `absmax`, `org`, `vel`. Every relink by the engine passes through it, so entity physics
  can be followed in the log.
- **`ClientCommand`**: the whole command line, read through the engine's argv functions without counting them.
- **`ServerActivate`**: entity count, `maxclients`, map name.
- **`CmdStart`**: `seed` and `cmd`, the 52-byte `usercmd_t` in hex. **`CreateBaseline`**: the 340-byte
  `entity_state_t` in hex. **`GetHullBounds`**: `hull`, and `mins`, `maxs`, `r` out.
- **`PM_Move`, `PM_Init`**: `v2_seq`, the call's sequence number in the `pmove-v2.bin` recording made in the same
  run (`docs/pmove-format.md`), so the two can be joined.

## Comparing two runs

`calllog_report --same <A> <B>` compares two logs line by line in three ways: exactly; with the run-dependent values
masked (`t`, the results of `RandomLong`, `RandomFloat` and `Time`, and the `CmdStart` seed); and by call structure
alone (kind, depth, function). It does so for the map load (header to the first frame) and for the whole log.

Run-dependent values have known causes [verified in source]:
- The engine seeds its random generator from `time(NULL)` on first use (`common.c:109-117`), so random results
  differ per process.
- The frame times follow the wall clock (`Host_Autosleep`), so how commands fall into frames varies.

Both can be reproduced (S4 task 6c): `crates/csrs-spy/examples/rng_oracle.rs` recovers a session's seed from its own
draws, and the tests read it from `seed.txt` beside the log (one line, the Unix time; the engine seed is its
negation); a `frame` record carries each frame's `globals->time` and `frametime`, so a test can replay the frames
with the reference's own lengths (`crates/csrs-gamedll/tests/level_changes.rs`).

## What the log does not contain

- The engine's work that does not cross the tables: its own physics, networking and precache bookkeeping. It is
  visible only through the calls it causes (`SetAbsBox`, `Touch`, `Think`, ...).
- **The per-client network path.** For fake clients the engine skips `SetupVisibility`, `AddToFullPack`,
  `UpdateClientData`, `GetWeaponData` and the lag-compensation setup (`sv_frame.c:781`, `:826`, `:915`;
  `sv_pmove.c:923-924`). Those need a browser session (the S3 captures, and M2).
- Process addresses: none are written.

## Versioning

Version 1 is the format above. Any change to the meaning of a field, or a field removed, raises the version. A new
optional field does not; readers ignore members they do not know.
