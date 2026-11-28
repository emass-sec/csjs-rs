# FEASIBILITY: rebuilding the CSJS CS 1.6 server stack in Rust

Date: 2026-11-28 (session 2, after a crash; the interim verdict from session 1 was restored, re-checked and extended).
Research only: no port was built. Companion docs: `assets.md` (question 7), `components.md`, `interfaces.md`, `protocol.md`, `legacy-to-modern.md`,
`rust-ecosystem.md`, `licensing.md`, `plan.md`, `sources.md`, `STATUS.md`; experiments in `../experiments/`.

Claim tags: **[verified]** read in code, ran or measured this session; **[inherited]** from the wasm study
(`~/code/csjs-wasm-server/docs/feasibility/`); **[inferred]** recalled or reasoned, not checked. Every number from the
interrupted session was re-checked. All of them held, and they are now tagged [verified].

## Verdict per approach

| Approach | Verdict | Confidence | Key evidence |
|---|---|---|---|
| **A.** Rust game library loaded by the existing C engine (replaces ReGameDLL) | **Feasible** as a thin slice (world, player, movement), and a good first step | **High** that it loads and creates entities (done); **medium-high** for "an unmodified client joins and walks"; **low** for full CS parity | A Rust cdylib **loaded in the unmodified engine**, and all 101 `de_dust2` entities were created through `SV_CreateEntity` [verified, `experiments/rust-gamedll-stub`]. Contract: `GiveFnptrsToDll`, `GetEntityAPI2`, `GetNewDLLFunctions` (`sv_game.c:5231-5245`), 159 / 50 / 5 table entries (`eiface.h:104-285`, `411-493`, `500-509`) [verified, also via `sizeof` = 636 / 200 / 20 bytes on i386] |
| **B.** Rust plugin/scripting layer (replaces Metamod-P + AMX Mod X) | **Feasible, last priority.** No `.amxx` compatibility: a native Rust hook API, optional wasm plugins | Medium | Nothing in the minimal server needs it; only `hamsandwich` and `csx` load today [inherited]; no Rust Pawn VM exists [verified, survey]; `goldsrc-runtime` shows the wasm-plugin design in Rust (alpha) [verified, survey] |
| **C.** Full Rust server (replaces the engine core too) | **Feasible as the long-term goal** | Medium on feasibility; **low** on effort | The protocol is fully specified by this tree and the client adapts to server-sent delta tables [verified, `protocol.md`]; map CRC reproduced bit-exactly in Rust [verified, `experiments/bsp-map-crc`]; i386 == wasm32 struct layouts [verified, `experiments/abi-layout`]; engine core 66k lines, rules 86.5k [verified]. No public Rust netchan/delta implementation exists to reuse [verified, survey] |
| *Optional target:* **Cloudflare Durable Objects** (for C; not applicable to A) | **Conditionally feasible for C** with a small player count; **not** the best option, so it does not change the recommendation | Low-medium (docs only; jitter measured locally, not on the edge) | wasm without threads is fine for a single-threaded Rust core; 128 MB isolate memory shared by objects of the same class in one isolate; one alarm at a time; timers prevent hibernation; incoming WebSocket messages billed at 20:1; **soft limit 1,000 requests/s per object** (whether WebSocket messages count toward it is not stated) [verified, Cloudflare docs dated 2026-11-13 to 2026-11-25]. Approach A is impossible there (no `dlopen` of a native C engine) [inferred] |

### Recommended order (hybrid, unchanged from session 1, refined)
0. **A0, on-demand assets** (added for question 7): independent of the Rust work, it works with the existing C server and the
   unmodified engine wasm, so it can start first or run in parallel.
1. **Thin A**: a Rust game library in the unmodified engine; client joins and walks. *Stepping stone:* compile the cs16-client's own
   `pm_shared.cpp` into the Rust library with the `cc` crate, so the first join test does not depend on pmove parity.
2. **Rust pmove** with an offline parity harness against the C code.
3. **Rust protocol crates** (netchan, LZSS, delta, messages), checked against captured WebSocket traffic.
4. **Rust engine hosting the unmodified ReGameDLL** through the same C ABI.
5. **Gradual porting of the rules.**
6. **WebAssembly** (then, optionally, a Durable Object host).
7. **B** last.

Details, checks and effort guesses: `plan.md`.

## Top three risks
1. **pmove and prediction parity.** The client predicts with its own copy of `pm_shared.cpp` (`cs16-client/cl_dll/cdll_int.cpp:210-212`).
   **The server and client copies already differ today:** ReGameDLL's server pmove has 32 `REGAMEDLL_*` blocks, some gated on
   `m_MovementVersion`, against 6 in the client copy [verified, `interfaces.md` section 3]. A Rust pmove must be bit-identical in f32 to
   whatever the client runs, or players rubber-band. x87 versus SSE float behaviour of the i386 builds is an open sub-risk [inferred].
2. **Size of the game rules.** ReGameDLL `regamedll/dlls/` is **86,539 code lines** (about 72k without bots), 127,261 for the whole
   `regamedll/` tree without unit tests [verified, cloc]. Full CS parity is the dominant effort.
3. **Licensing.** The engine is GPL-3.0-or-later; ReGameDLL's LICENSE is MIT, but 159 of 256 rule files still carry GPL-2.0+ headers;
   the interface headers and pmove are Valve HLSDK code under free-only terms (`eiface.h:1-14`) [verified]. Any `#[repr(C)]` mirror or
   pmove port inherits those terms. Manageable for a free public repo, but it fixes the license choice (`licensing.md`).

## Top three enablers
1. **The engine already supports a symbol-free entity hook.** `Server_GetPhysicsInterface` -> `SV_CreateEntity` lets a Rust library
   create all entities without one C export per classname. Proven in the engine image [verified].
2. **The client is the same engine tree and adapts to the server.** The browser client is this Xash3D tree compiled to wasm, so there
   is one protocol to match (49), all of it readable here. The server **sends its delta tables and user-message registrations** during
   sign-on (`sv_client.c:1478-1533`), and **one WebSocket message carries one raw datagram** with no extra framing and no split
   packets (`net_websocket.c`, `net_ws.c:1622-1628`) [verified].
3. **The ABI is boring.** i386 and wasm32 layouts are identical for every engine/game struct measured [verified]; `numas13/xash3d-api`
   provides generated Rust FFI for this engine family, and `numas13/xash3d-sdk` is a Rust HLSDK with a Rust pmove to learn from
   [verified, survey].

## Answers to the six question groups

### 1. Measure the problem (details: `components.md`)
- **Engine, dedicated part:** 49,287 code lines in `engine/` (the files `--dedicated` compiles, `engine/wscript:179-190`), plus
  `filesystem/` 5,563 and `public/` 11,219 = **66,069**; 71,748 with the interface headers [verified, cloc].
- **Game rules:** ReGameDLL `dlls/` **86,539** (bots 14,353 of them; plus `game_shared/bot` 9,083), server pmove 3,295 [verified].
- **Minimal server** (engine + rules, no Metamod/AMXX): roughly 150-160k lines of C/C++ [arithmetic].
- **Not needed:** Metamod-P 11,134; AMXX core 40,301 (3,389 NASM), modules 56,632, stock plugins 44,078 [verified, cloc of the pinned
  commits].
- **Server versus client:** the dedicated build excludes `engine/client/` (42,503) and the renderers `ref/` (33,599) at build level;
  loaders skip pixels, sprite frames and lighting under `!XASH_DEDICATED` [verified]. The server reads BSP collision and entities,
  MDL bones and hitboxes, `delta.lst`, the `.res` and `.cfg` files; WAD only for texture-name lookup [verified, `interfaces.md` section 4].

### 2. Interfaces that must stay compatible (details: `interfaces.md`, `protocol.md`)
- **Engine to game API:** 4 named exports + 2 optional Xash extensions; `enginefuncs_t` 159 in 7 groups; `DLL_FUNCTIONS` 50 with slot
  indices; `NEW_DLL_FUNCTIONS` 5; `INTERFACE_VERSION` 140; physics interface v6 [verified].
- **Network:** protocol 49 only on the server; out-of-band `-1`, split `-2` (UDP only), compressed `-3`; netchan words with reliable and
  fragment bits, client qport, the optional **64-bit cookie extension** (`NET_EXT_NETCHAN_COOKIE`); LZSS on fragmented reliable data
  and files; sign-on `getchallenge` -> `connect` -> `new` -> `sendres` -> `spawn` -> `begin`; delta tables from `delta.lst`;
  WebSocket `/ws`, one binary message per datagram [verified].
- **pmove:** shared code on both sides; the copies differ today; parity requirements and failure modes are in `interfaces.md` section 3.
- **Maps and data:** BSP v29/v30/BSP2; map CRC = CRC-32 over lumps 1-14, no final XOR, reproduced in Rust [verified].
- **Client game library:** 73 user messages shared between ReGameDLL (83) and the cs16 HUD (79 hooks); 3 game-DLL delta encoders
  (`Entity_Encode`, `Player_Encode`, `Custom_Encode`); weapon prediction via `weapon_data_t` [verified].

### 3. Existing Rust work (details: `rust-ecosystem.md`)
Usable: `numas13/xash3d-api` (FFI, MIT, active), `xash3d-protocol` (master/query only, LGPL-3.0), `goldsrc-rs` (file parsers, MIT),
`a2s`. Reference: `numas13/xash3d-sdk` (Rust HLSDK + pmove for HL1, LGPL-3.0, self-described unfinished hobby project), `dem` (demo
parser, LGPL-3.0), `goldsrc-runtime` (wasm plugin runtime, alpha). Unfinished or design-only: `goldhub`, `goldsrc-server`,
`goldsrc-sdk-cstrike`. **No Rust game-protocol (netchan/delta) implementation and no Rust Pawn VM were found** [verified, 2026-11-28].

### 4. Old technology to modern replacement (details: `legacy-to-modern.md`)
`dlopen`/symbol lookup -> 4 exports + `SV_CreateEntity` now, a static Rust trait later; Metamod table swapping and the `0x64b40` code
patch -> typed hook registry and explicit engine events; AMX x86 JIT -> native Rust or wasm plugins (a Pawn interpreter only if `.amxx`
is ever needed); busy frame loop (`host.c:1465-1470`, `sys_ticrate` 100) -> host-driven fixed-timestep `tick()`; globals
(`svs`, `sv`, `svgame`) -> one owned `Server`; 32-bit ABI -> `#[repr(C)]` only at the C boundary with layout assertions; UDP and
libwebsockets -> a `Transport` trait (tokio UDP, WebSocket, in-memory); files -> preprocessed read-only map blobs; time -> tick count.

### 5. Approaches and staging
See the verdict table above and `plan.md` (8 stages, each with an "it works" check against the unmodified client, an effort guess and
its riskiest assumption). Hybrid order: thin A -> Rust pmove -> protocol crates -> Rust engine hosting ReGameDLL -> rules -> wasm
(-> DO) -> B.

### 6. Licensing (details: `licensing.md`)
Licenses recorded from the files and the GitHub API on 2026-11-28. Translating GPL code to Rust produces a derivative work; HLSDK
structs and pmove carry Valve's free-only terms; ReGameDLL is the easiest source, but its per-file GPL headers need checking before relying
on MIT. **Recommendation: GPL-3.0-or-later for the repo (docs optionally CC-BY-4.0), NOTICE with the Valve SDK terms.** Not applied:
it is your decision.

### 7. On-demand asset delivery (details: `assets.md`, `experiments/map-deps`)
- **Today:** one 421,881,826-byte `valve.zip` (5,095 files, 739 MB unpacked, 25 maps), fetched, unpacked into MEMFS `/rodir` and
  persisted whole via IDBFS before the engine starts (`client/src/assets.ts`, `persistence.ts`) [verified].
- **File set for a map:** the server's resource list (`server/sv_init.c:350-430`: generic files incl. `.res`, `reslist.txt` and the
  WADs with usage > 0; sounds; models incl. the world BSP; events; decal names), plus client-only files (sky `gfx/env/<sky>{rt,bk,lf,ft,up,dn}`,
  overviews, `_detail.txt`, client built-ins in `cl_tent.c:48-58`), plus a client base set that must be recorded in the browser [verified].
- **Existing download paths:** a wasm-only sign-on hook `Module.onMapResources(map, resources)` (`client/parse/cl_parse.c:28-76`),
  declared but **not implemented** in the TS client; classic `CL_CheckFile` -> HTTP (`sv_downloadurl`) or in-band `dlfile` [verified].
- **Measured:** static Rust analysis is exact for WADs (29/29 and 113/113 textures resolved) and sky/overview, but misses most
  game-library precaches (5 of 7 for de_dust2, 26 of 30 for cs_office). Global precaches are 499 files / 47.2 MB; map-specific sets are
  43.5 MB (de_dust2) and 51.3 MB (cs_office) [verified].
- **Design:** a content-addressed manifest (path, size, SHA-256) with `base`, `global` and per-map sets built by a Rust CLI
  (`csjs-assets`: scan, deps, trace, sets, plan-upload); individual objects on R2 behind a custom domain; a TS loader with an
  IndexedDB cache keyed by hash that implements the existing hook; fallbacks via the server-sent list, in-band `dlfile`, and
  recorded misses. Staged as **A0** in `plan.md`.

## Optional target: Cloudflare Durable Objects (evaluated from current docs, 2026-11-28)
| Dimension | What the docs say [verified, dates in `sources.md`] | Meaning for a Rust game server [inferred] |
|---|---|---|
| Wasm | `WebAssembly.instantiate()` only with pre-compiled modules; SIMD yes; **no threads** | Fine for a single-threaded Rust core compiled ahead of time. No runtime plugin compilation, so B's wasm plugins must be bundled |
| Memory | **128 MB per isolate**, JS heap + wasm. Objects of the same class may share an isolate and its 128 MB, and each is still billed as 128 MB | The C stack's 152-158 MB native RSS [inherited] would not fit; a Rust server with preprocessed map blobs plausibly does (unmeasured). One match per class instance at most |
| CPU | 30 s default per invocation (HTTP, WebSocket message or alarm), configurable to 5 min | Each tick or message is a short invocation; not a constraint |
| Request rate | **Soft limit 1,000 requests/s per object**; incoming WebSocket messages are *billed* as requests (20:1). Whether they also count toward the soft limit is not stated | If they count [inferred]: 16 players × 60-100 `clc_move` per second = 960-1,600 messages/s, at or above the soft limit. Needs ≤ 10 players or a lower `cl_cmdrate` |
| Alarms and timers | **One alarm at a time**; at-least-once with retries; `setTimeout`/`setInterval` and alarms **prevent hibernation**; `Date.now()` advances only between events | A 100 Hz tick via `setInterval` works but keeps the object awake (billed). Local measurement: callbacks about 1 ms late (11.1 ms mean for 10 ms), so use a fixed-timestep accumulator (`experiments/do-tick-jitter`, local workerd only) |
| WebSockets | Hibernation API recommended; hibernation not possible while timers run; no charge for outgoing messages; 32 MiB max received message | The browser client's `/ws` framing (one binary message = one datagram) maps directly to a DO WebSocket |
| Pricing (Workers Paid, $5/month minimum) | Requests: 1M/month included, then $0.15/M; duration: 400,000 GB-s/month included, then $12.50/M GB-s, billed at 128 MB | One always-on match: 0.128 GB × 2,592,000 s = **331,776 GB-s/month**, inside the included 400k. Messages: 10 players × 60/s = 1.56 B/month ÷ 20 = 77.8 M requests -> about **$11.5/month**; 16 players ≈ $18.5/month [arithmetic] |
| Transport | WebSocket only (no inbound UDP) | Fine for the browser client; native Steam clients cannot connect |

**Verdict:** a reasonable *later* experiment for approach C after stage 6, limited to small matches. It does not beat a plain VM or
container for this project (no request-rate ceiling, no 128 MB cap, UDP available), so the recommendation is unchanged.

## What was not verified
- No browser client joined anything in this session. Every "client joins" claim is a plan check, not a result.
- The effect of today's pmove differences on prediction, and whether the client copes without the `Entity_Encode` family, are untested.
- Durable Object behaviour on the real edge (only local workerd was run).
- The client-only asset base set (needs a browser recording), the in-band `dlfile` fallback over WebSocket, and sign-on download timeouts.
- The upstream ReGameDLL `git blame` for which files the MIT transition covers.
