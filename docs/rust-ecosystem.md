# Existing Rust work for Xash3D / GoldSrc

All facts read on **2026-11-28** from the GitHub REST API (`gh api`: repo metadata, commit counts, file listings, README,
Cargo.toml) and the crates.io search API. I did not build or run any of these projects. READMEs are the authors' claims,
treated as data. "Commits" is the number of commits on the default branch. Tags: **[verified]** for API facts;
**[inferred]** for my judgment of maturity.

## Verdict up front
- **Usable building blocks today:** `numas13/xash3d-api` (raw FFI to *this* engine family), `xash3d-protocol` (the master/query
  protocol, published by FWGS), `goldsrc-rs` (file parsers), `a2s` (queries). Each is narrow but real.
- **The most valuable reference:** `numas13/xash3d-sdk`, a Rust rewrite of the HLSDK for Xash3D, including a **Rust pmove**
  (`engine/player-move/lib.rs`, 63 KB). Half-Life, not Counter-Strike. The author calls it an unfinished hobby project. It
  proves approach A works in Rust, but it is LGPL-3.0-only and no CS rules exist in it.
- **No public Rust implementation of the Xash3D/GoldSrc game protocol (netchan, delta, sign-on) that accepts a real client was
  found.** Several 2026 projects aim for it (`goldhub`, `goldsrc-server`), but they are new, small or design-only.
- **No Rust Pawn VM or AMXX replacement exists**, except `goldsrc-runtime`'s wasm plugin runtime, which targets Metamod-r and ReHLDS.

## Survey table

| Project | What it does | License | Activity | Size / commits | Completeness (my reading) | Usable? |
|---|---|---|---|---|---|---|
| [numas13/xash3d-sdk](https://github.com/numas13/xash3d-sdk) | HLSDK rewritten in Rust for Xash3D: `engine/{client,server,shared,player-move,ref,ui,server-derive}`, `entities/*`, `games/half-life/{client,server}` | LGPL-3.0-only (`Cargo.toml`) | created 2025-03-25, last push **2026-07-19** | 558 commits, ~1.8 MB Rust | README: "hobby project ... not finished yet ... I do not promise". It has a real structure (export.rs, game_rules.rs, user_message.rs) and a 63 KB pmove port. HL1 only | **Reference and design input**; possible dependency if LGPL suits you. Study its export layer and `player-move` before writing ours |
| [numas13/xash3d-api](https://github.com/numas13/xash3d-api) | Raw FFI bindings generated with bindgen from the FWGS headers (git submodule), crates `-server`, `-client`, `-phys`, `-ref`, `-menu`; default target `i686-unknown-linux-gnu` | MIT (`Cargo.toml`; note the bindings are generated from Valve-headed headers, see licensing.md) | created 2025-09-07, last push **2026-11-28** | 72 commits; crates.io `xash3d-api` 0.1.0 (2026-06-19, 86 downloads) | Low-level and active. Binds upstream FWGS, not this fork: layout drift must be checked against this tree (the abi-layout experiment helps) | **Yes**, as the `#[repr(C)]` layer for approach A, after a layout check |
| [FWGS/xash3d-master](https://github.com/FWGS/xash3d-master) | Official FWGS master server plus `xash3d-protocol` (client, server and master messages: server info, filters, map lists), `xash3d-query`, `xash3d-admin`, `xash3d-observer` | `xash3d-protocol`: LGPL-3.0-only; repo ships AGPL/GPL/LGPL-3.0 texts | created 2024-11-14, last push **2026-11-27** | 276 commits; crates.io `xash3d-protocol` 0.2.0 (8,914 downloads) | Mature for its scope. It is **only** the master and query protocol, not the netchan game protocol | **Yes**, for server listing and queries; not for gameplay |
| [goldsrc-rs/goldsrc-runtime](https://github.com/goldsrc-rs/goldsrc-runtime) ("GoldSrc.rs") | Rust framework plus **wasm plugin runtime (Wasmtime, Component Model)** to replace Metamod and AMXX, with Metamod-r and standalone game-DLL proxy backends, targeting ReGameDLL and ReHLDS | MIT OR Apache-2.0 (LICENSE file) | created 2026-08-09, last push 2026-11-18 | 152 commits, ~1.2 MB Rust | README says "prototype/alpha". Very broad claims for a 3-month-old repo [inferred: treat with caution]. Targets ReHLDS and Metamod-r, not Xash3D | **Design reference for approach B** (wasm plugin ABI, hook API). Not a dependency yet |
| [goldsrc-rs/goldsrc-sdk-cstrike](https://github.com/goldsrc-rs/goldsrc-sdk-cstrike) | "CS 1.6 game domain crate ... ReGameDLL integration" | none declared | 2026-09-01 to 2026-10-30 | **1 commit**, 6 KB | Stub | No |
| [goldhub-rs/goldhub](https://github.com/goldhub-rs/goldhub) | "Clean-room ... Half-Life 1 / CS 1.6 engine and server" (search description), Bevy, WGPU | none declared | created 2026-11-06, last push 2026-11-28 | 46 commits, ~1.3 MB Rust | Three weeks old, client-platform focus in the README [inferred: aspirational] | Watch only |
| [lucaswilliameufrasio/goldsrc-server](https://github.com/lucaswilliameufrasio/goldsrc-server) | Rust dedicated server for official Steam CS 1.6 clients | none declared | 2026-10-26 to 2026-11-11 | 2 commits | README: design stage; the only PoC answers A2S queries and "does **not** accept players" | Reading material (design docs) only |
| [r4v3n6101/goldsrc-rs](https://github.com/r4v3n6101/goldsrc-rs) | Parsers: WAD, BSP ("all lumps"), SPR, MDL | MIT | 2022-07-31 to **2026-03-04** | 65 commits; crates.io `goldsrc-rs` 2.0.0 (15,922 downloads) | Small, focused, maintained | **Yes**, a candidate for the server's BSP and MDL loading (needs a check of BSP30 clipnodes and hulls) |
| [khanghugo/dem](https://github.com/khanghugo/dem) | GoldSrc demo parser and writer (demos contain svc messages and delta data) | LGPL-3.0 | 2024-05-11 to 2026-05-13 | 76 commits; crates.io `dem` 0.3.0 | Solid for GoldSrc 48 demos | **Useful reference** for svc parsing and delta decoding, with GoldSrc-vs-Xash differences in mind |
| [YaLTeR/hldemo-rs](https://github.com/YaLTeR/hldemo-rs) | HL demo parser (nom) | Apache-2.0 | last push 2022-07-20 | 37 commits | Old, stable | Reference only |
| [YaLTeR/bxt-rs](https://github.com/YaLTeR/bxt-rs) | TAS and recording tools injected into the HL client (hooks engine functions) | GPL-3.0 | last push 2026-01-07 | 719 commits | Mature, but client-side and Steam HL | Reference for safe hooking patterns in Rust |
| [QodotPlugin/ogre](https://github.com/QodotPlugin/ogre) | Quake/HL WAD parser | Apache-2.0 | last push 2024-04-02 | 22 commits | Small | Optional (the server barely needs WADs) |
| [eira-fransham/goeld](https://github.com/eira-fransham/goeld) | GoldSrc BSP renderer ("Löve for Goldsrc") | none declared | last push 2021-05-27 | 41 commits | Abandoned | No |
| [rumblefrog/a2s-rs](https://github.com/rumblefrog/a2s-rs) | Source/GoldSrc A2S query client | MIT | last push 2025-08-31 | 73 commits; crates.io `a2s` 0.6.1 (46,947 downloads) | Mature | Yes, for tests (query the server) |
| [nullsystem/msq-rs](https://github.com/nullsystem/msq-rs) | Legacy Valve master server query | ISC | last push 2024-02-03 | 34 commits | Small, done | Optional |
| [et-nik/lambda-bots](https://github.com/et-nik/lambda-bots) | "Bots for Half-Life written in Rust" | MIT | created 2026-09-26, last push 2026-11-08 | 114 commits, 4.4 MB Rust | New | Not needed (bots out of scope) |
| crates.io [`lzss`](https://crates.io/crates/lzss) | Generic, parameterised LZSS | (not checked) | 0.9.1, 2023-05-15, 417k downloads | | Generic. The Xash LZSS format (`"LZSS"` header, 4096 window, lookshift 4, `common/common.c:182-`) may or may not map onto its parameters | **Check first**; writing our own is about 200 lines [inferred] |

## Not found (searched 2026-11-28)
GitHub searches for "goldsrc", "xash3d", "hlsdk", "half-life", "counter-strike 1.6" (Rust filter), "metamod rust",
"amxmodx rust", "pawn vm language:rust", "bsp30 language:rust" and "a2s", plus crates.io searches for `goldsrc`, `bsp`, `lzss`,
`xash3d-*`, `dem`, `msq`. **No Rust Pawn/AMX VM. No Rust netchan or delta crate for protocol 48 or 49 that is tested
against a real client.** ReHLDS (`rehlds/ReHLDS`, MIT, last push 2026-11-20, 882 stars) is C++, but it is a useful MIT-licensed
reference for GoldSrc engine behaviour. Note, though, that this repo targets Xash3D protocol 49, not GoldSrc 48.
