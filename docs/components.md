# Components

Measured 2026-11-28 with `cloc` (image `aldanial/cloc`, source mounted read-only). "Code" = cloc code lines, without blanks and
comments. All numbers are **[verified]** (measured this session) unless tagged. Paths are relative to `~/code/csjs/game/`
unless stated. Metamod-P and AMX Mod X are not vendored in the tree; they were measured from shallow clones of the exact
commits the server Dockerfile pins (`ludufre/metamod-p@31758f38`, `ludufre/amxmodx@165f205f`).

## What runs in the dedicated server today
Measured by the wasm study: one process and one thread. The engine `dlopen`s `metamod.so`, Metamod loads
ReGameDLL (`cs_server.so`) and `amxmodx_mm_i386.so`, and AMXX loads only `hamsandwich` and `csx` [inherited].

| Component | Role (job) | Language | Code lines (what was counted) | License (file, checked 2026-11-28) | Minimal server? | Rust replacement idea |
|---|---|---|---|---|---|---|
| Xash3D FWGS engine, dedicated part | **Engine core**: host loop, netchan, delta, world and collision, model loading, server | C | **49,287**: the `engine/` files the dedicated build compiles (`engine/wscript:179-190`: `common/*.c`, `common/imagelib`, `common/soundlib`, `common/http`, `server/`, `platform/linux`, `platform/posix`) | GPL-3.0-or-later per-file headers (e.g. `engine/server/sv_main.c:4-7`). No LICENSE file at the root of this tree or upstream (`FWGS/xash3d-fwgs` root listing) | Yes | Approach C: a new Rust engine (`net`, `delta`, `bsp`, `world`, `host` crates) |
| `filesystem/` | Engine VFS, `filesystem_stdio.so` (search paths, pak/pk3/wad) | C | 5,563 | GPL-3.0-or-later (every `filesystem/*.c` has a GPL header) | Yes | `std::fs` plus a small search-path layer; read-only game data |
| `public/` | Shared helpers: CRC, math, string, build info | C | 11,219 | GPL-3.0-or-later (`public/crclib.c` header) | Yes, partly | Rust std plus crates (`crc32fast`, own math) |
| Interface headers `engine/*.h`, `common/`, `pm_shared/` | The engine to game contract (`eiface.h`, `progdefs.h`, `edict.h`, `pm_defs.h`, ...) | C headers | 2,983 + 3,099 + 153 (5,682 total; core + all = **71,748**) | **Mixed**: 10 of the `engine/*.h` files carry Valve's 1996-2002 SDK header (e.g. `engine/eiface.h:1-14`); the others carry GPL headers | Yes (as a contract) | `#[repr(C)]` mirrors, generated or hand-written from the documented layout, plus layout tests |
| Engine client-only (`engine/client/`) | Rendering glue, sound, input, client-side netchan use, prediction driver | C | 42,503 | GPL-3.0-or-later | **No** | None (stays in the browser client) |
| Renderers (`engine/ref/`) | GL and software renderers | C | 33,599 | GPL-3.0-or-later | **No** | None |
| ReGameDLL_CS `regamedll/dlls/` | **Game rules**: CS entities, weapons, rounds, player, bots | C++ | **86,539** (incl. bots `dlls/bot` 14,353) | LICENSE says **MIT** since July 2025 (`ReGameDLL_CS/LICENSE`, `LICENSE-TRANSITION.md`), but 159 of 256 files in `dlls`/`game_shared`/`pm_shared` still carry GPL-2.0-or-later headers with the HL exception. See licensing.md | Yes (without bots: about 72k) | Approach A: a Rust game library, porting rules gradually (stage plan) |
| ReGameDLL other (`game_shared`, `pm_shared`, `public`, `engine`, `common`) | Shared game code: nav and bot helpers, voice manager, **server pmove** (`pm_shared` 3,295) | C++ | 9,865 (game_shared) + 3,295 (pm_shared) + 9,604 (public, engine, common); whole `regamedll/` without unit tests **127,261** | As above; `extra/cssdk/LICENSE` is GPLv3 | pm_shared yes; bot parts no | `pmove` crate shared with any Rust client tooling |
| cs16-client `cl_dll/` | **Client** game library: HUD, prediction, weapons, events | C++ | 28,539 | GPL-2.0-or-later with HL linking exception (`cs16-client/LICENSE:1-28`) plus the old Valve SDK text in the same file (`:31-49`) | **No** (client) | None. It stays unmodified and is the compatibility target |
| cs16-client `pm_shared/` | **Client** copy of pmove | C++ | 3,081 | As cs16-client | No (but it is the reference for parity) | Reference for a Rust pmove parity test |
| yapb (`cs16-client/3rdparty/yapb`) | Bots (built only with `BUILD_BOTS`, OFF in the Dockerfile) | C++ | 42,766 | MIT (`yapb/LICENSE`); GitHub reports `Unlicense` for `yapb/yapb` upstream | No | Out of scope |
| mainui_cpp | Client menus | C++ | 43,880 | (not checked; client-only) | No | None |
| Browser client (`game/client/src`) | TypeScript launcher and WebSocket transport | TS | 3,627 (excluding `node_modules`, `dist`) | CSJS LICENSE (custom) | No | None (unmodified) |
| Metamod-P (`ludufre/metamod-p`, `metamod/`) | **Hook layer**: interposes the DLL function tables between engine and game | C++ | 11,134 | GPL-2.0 (`GPL.txt`) with HL linking exception (`metamod/metamod.cpp:25-33`) | **No** | Approach B: a typed hook registry inside the Rust game library or engine |
| AMX Mod X core (`ludufre/amxmodx`, `amxmodx/`) | **Scripting**: Pawn VM host, natives, forwards; x86 JIT | C++ and NASM | 40,301 (3,389 NASM in 6 `.asm` files) | GPL-3.0-or-later with HL and derivative exceptions (`public/licenses/LICENSE.txt`). The AMX VM file `amx.cpp` carries the CompuPhase zlib-style permission header | **No** | Approach B: Rust plugin API; optional wasm plugins; a Pawn interpreter only if `.amxx` compatibility is ever wanted |
| AMXX modules (`modules/`) | Native extensions; only `hamsandwich` + `csx` load today [inherited] | C++ | 56,632 total; hamsandwich + csx 11,868 | As AMXX | No | Covered by the Rust hook API |
| AMXX stock plugins (`plugins/`) | Admin, menus, stats (Pawn `.sma` and `.inc`, counted with C rules) | Pawn | 44,078 | As AMXX | No | Rewrite the few that matter as Rust or wasm plugins |
| libwebsockets (Debian package `libwebsockets17:i386`) | Native WebSocket listener used by `net_websocket.c` | C | not counted (system library) | not checked (upstream says MIT [recalled]) | Yes today | `tokio-tungstenite` or a similar crate |

## Minimal server (engine plus game rules, no Metamod and no AMXX)
- Engine: about **66k** (core 49.3k + filesystem 5.6k + public 11.2k), or 71.7k with the interface headers.
- Game rules: **86.5k** for `dlls/` (about 72k without bots) plus 3.3k server pmove, plus shared headers.
- Total: about **150-160k code lines** of C and C++ for engine plus rules [arithmetic on the measured numbers].
- Not needed: client engine (42.5k), renderers (33.6k), cs16 client (28.5k), menus (43.9k), bots (yapb 42.8k plus ReGameDLL bots
  23.4k), Metamod (11.1k), AMXX (40.3k core, 56.6k modules, 44.1k plugins).

## Server versus client parts of the engine [verified from `engine/wscript`]
- The dedicated build compiles only the sources in `engine/wscript:179-190`. `client/**/*.c` is added only when not dedicated
  (`engine/wscript:277-278`), and the `ref/*` subprojects are built only with `CLIENT` (`game/engine/wscript:113-120`).
- Model loaders exist on both sides, but the dedicated build skips pixel and frame data: WAD texture pixels (`common/mod_bmodel.c:2838`),
  sprite frames (`common/mod_sprite.c:300-304`), lighting and texture uploads under `#if !XASH_DEDICATED`.
- `common/imagelib` and `common/soundlib` (5,299 lines) are compiled into the dedicated build but are mostly needed by the client
  [inferred]. A Rust server can skip them.
