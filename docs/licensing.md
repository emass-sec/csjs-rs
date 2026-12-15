# Licensing

Checked 2026-11-28. **I am not a lawyer; this is an engineer's reading of the license texts, meant to choose a sensible default
and to know when to ask someone qualified.** Tags: **[verified]** read in the file or API this session; **[inferred]** my
reading; **[recalled]** general knowledge, not checked.

## 1. What each component's license says

| Component | License file / header (local) | Upstream (GitHub API, 2026-11-28) | Notes |
|---|---|---|---|
| Xash3D FWGS (`game/engine`) | No LICENSE file; per-file **GPL-3.0-or-later** headers (`engine/server/sv_main.c:4-7`; all 15 `server/*.c`). A few files are permissive: `common/whereami.c` WTFPL or MIT; `net_websocket.c` and `ipv6text.c` have no header | `FWGS/xash3d-fwgs`: API `license: none`; root listing has no LICENSE file | `net_websocket.c` (no header) is CSJS's own addition: the file does not exist in upstream `FWGS/xash3d-fwgs` (GitHub contents API 404, 2026-11-28) [verified] |
| Interface headers inside the engine (`eiface.h`, `progdefs.h`, `edict.h`, `cdll_int.h`, `studio.h`, `custom.h`, ... 10 files in `engine/*.h`; 21 of 39 in `common/`; both `pm_shared/` headers) | **Valve 1996-2002 HLSDK header**: use limited to "non-commercial enhancements to products from Valve" (`engine/eiface.h:1-14`) | | This is the old SDK notice. Valve's newer SDK LICENSE (below) is more liberal but also free-only |
| Valve Half-Life 1 SDK | `~/code/csjs/licenses/valve-hl1-sdk/LICENSE`: free of charge use, modification and distribution in source and object form, **"but only for free"**; any distribution must include the LICENSE file | `ValveSoftware/halflife`: `NOASSERTION`, last push 2024-10-02 | The CSJS NOTICE cites Valve's May 2019 license correction (commit `c76dd531`, not opened by me) |
| cs16-client (`game/cs16-client`) | **GPL-2.0-or-later with the HL linking exception** (`LICENSE:1-28`), followed by an older copy of the Valve SDK license (`:31-49`) | `FWGS/cs16-client`: `NOASSERTION` | |
| ReGameDLL_CS (`cs16-client/3rdparty/ReGameDLL_CS`) | `LICENSE`: **MIT**, "Copyright (c) 2015-2025 ReGameDLL_CS Contributors". `LICENSE-TRANSITION.md`: GPLv3 until July 2025, then MIT with the agreement of the major contributors, "unless otherwise noted" | `rehlds/ReGameDLL_CS` (the `s1lentq` URL redirects): **MIT**, pushed 2026-11-13 | **Caveats:** 159 of 256 files under `dlls`, `game_shared` and `pm_shared` still carry **GPL-2.0-or-later + HL exception** headers (e.g. `dlls/player.cpp:1-27`). 60 files mention a Valve copyright (mostly `extra/cssdk`), and `extra/cssdk/LICENSE` is GPLv3. ReGameDLL is a reimplementation of CS game logic that sits on HLSDK code, so "MIT" covers the contributors' code and not the Valve-derived parts [inferred] |
| Metamod-P (`ludufre/metamod-p@31758f38`) | `GPL.txt` = **GPL-2.0**; source headers add the **HL linking exception** (`metamod/metamod.cpp:25-33`) | API `license: none` | |
| AMX Mod X (`ludufre/amxmodx@165f205f`) | `public/licenses/LICENSE.txt`: **GPL-3.0-or-later** with an HL/MOD linking exception and a GPL-2-compatible exception for derivative plugins and modules. **The AMX VM `amx.cpp` carries the CompuPhase zlib-style header** ("Permission is granted to anyone to use this software for any purpose") | `ludufre/amxmodx`, `alliedmodders/amxmodx`: API `license: none` | A Rust Pawn VM could follow the permissive CompuPhase VM design, not AMXX's GPL host code [inferred] |
| yapb (not built for the server) | `yapb/LICENSE`: MIT | `yapb/yapb`: `Unlicense` | Out of scope |
| CSJS integration code (`~/code/csjs`) | Custom license: free of charge only, source must be shared, visible credit, CSJS branding reserved; upstream licenses take precedence (`LICENSE` sections 1-2) | `lklacar/csjs-core`: `NOASSERTION` | This repo should not copy CSJS code, so this license does not attach [inferred] |
| Game data | Valve assets, closed. CSJS's LICENSE section 3 grants no rights | | Never in this repo |

## 2. What translating to Rust means (plain terms, not legal advice)

- **Rewriting C or C++ line by line in Rust is still a derivative work** of the original [inferred, general copyright
  principle]. Changing the language does not change who owns the expression. A Rust port that follows `sv_main.c` function by
  function, with the same structure and comments, is a derivative of GPL-3.0-or-later Xash3D and must be GPL-3.0-or-later.
- **Independent implementation from a specification is not a derivative** of a particular implementation [inferred]. The
  wire protocol, file formats (BSP, MDL, `delta.lst`) and the observable behaviour are facts and interfaces. Writing new Rust
  code from *documentation* (this repo's `protocol.md`, `interfaces.md`) and from *packet captures and tests* is the cleaner path,
  but the boundary is fuzzy: an engineer who has studied `net_chan.c` in detail and then writes `netchan.rs` is not doing
  a formal clean-room implementation. This repo's docs paraphrase and cite line numbers instead of quoting, which helps.
- **The interface headers are the sharpest edge.** A `#[repr(C)]` mirror of `enginefuncs_t` or `entvars_t` reproduces
  Valve-copyrighted HLSDK headers (old notice: non-commercial use, enhancements to Valve products). Interfaces needed for
  interoperability have some legal protection in many places, but I would not rely on that [inferred]. The practical
  consequence: any Rust binding crate for these structs must be **free to obtain, non-commercial, and include Valve's SDK
  LICENSE**, the same constraint every HLSDK mod already lives with.
- **pmove is the hardest case.** Bit-for-bit parity pushes you towards translating `pm_shared.cpp`, which is Valve HLSDK code
  (relicensed in the ReGameDLL and cs16-client copies under GPL-2+ with exceptions). A Rust pmove will almost certainly be a
  derivative of Valve's pmove, so it carries the SDK terms whatever this repo's license says.
- **ReGameDLL is the easiest source to port** because of its MIT LICENSE, *but* (a) many of its files still say GPL-2+ in the
  header, (b) the transition notice says "unless otherwise noted", and (c) it rests on HLSDK. Treat a port of ReGameDLL logic
  as "MIT for the ReGameDLL contributors' part + Valve SDK terms for the HLSDK-derived part". Before relying on MIT, check
  `git blame` and upstream for which files the transition really covers. That is cheap, and worth doing before stage 4.
- **GPL engine + MIT or permissive game library loaded via the C ABI** (approach A): the GPL engine loads the library through
  a published plugin interface. The common view is that a separately distributed plugin is not automatically a derivative of the
  host, but the FSF considers plugins that share data structures tightly to be part of a combined work [recalled]. For a free,
  source-available, personal lab project, GPL-compatible licensing of the Rust library avoids the question entirely.
- **Linking exceptions** (cs16-client, ReGameDLL headers, Metamod, AMXX) only allow linking with Valve's HL engine and MODs.
  They do not let you relicense the code.

## 3. Recommendation for this repo

**Recommended: GPL-3.0-or-later for the repository as a whole, with documentation under CC-BY-4.0, and a NOTICE file that
records the Valve SDK terms that bind any code touching HLSDK structures.**

Why [inferred]:
1. The plan's later stages (a Rust engine checked against Xash3D behaviour, pmove parity) will very likely be derivative of
   GPL-3.0-or-later Xash3D and GPL-2.0-or-later HLSDK-derived pmove. GPL-3.0-or-later is compatible with both "or-later"
   licenses and with MIT inputs (ReGameDLL), so one license covers all stages without relicensing later.
2. Permissive licensing (MIT or Apache-2.0) would only be honest for crates written purely from specifications and captures,
   and the pmove and ABI pieces will not meet that bar. If wanted later, individual spec-only crates (for example an LZSS or BSP
   reader written from format docs) can be dual-licensed MIT OR Apache-2.0 *per crate*. That is a choice for you, not a default.
3. "Free only" from the Valve SDK license still applies to anything distributed with HLSDK-derived structs. GPL does not conflict
   with that for a free project, but it means nobody can sell builds, and the NOTICE must say so.

**Applied 2026-11-28 at the owner's request:** `LICENSE` (GPL-3.0 text from gnu.org), `NOTICE`, `licenses/valve-hl1-sdk/LICENSE`,
and SPDX headers on the experiment sources. The docs are covered by the repo-wide GPL-3.0-or-later; the optional CC-BY-4.0 split for
`docs/` was not applied.

### Files (as originally proposed)
- `LICENSE`: the GPL-3.0 text.
- `LICENSE-docs`: CC-BY-4.0, for `docs/` (optional; GPL for docs also works).
- `NOTICE`: (1) "This project studies and interoperates with Xash3D FWGS (GPL-3.0-or-later), ReGameDLL_CS (MIT, with GPL-2.0+
  file headers and HLSDK-derived parts), cs16-client (GPL-2.0+ with HL exception), Metamod-P (GPL-2.0 with HL exception) and
  AMX Mod X (GPL-3.0+ with exceptions)." (2) Any file that mirrors HLSDK structures is subject to the Half-Life 1 SDK license,
  free distribution only; include Valve's SDK LICENSE text at `licenses/valve-hl1-sdk/LICENSE`. (3) No game files are included,
  and Half-Life and Counter-Strike are Valve trademarks.
- Per-file SPDX headers (`// SPDX-License-Identifier: GPL-3.0-or-later`) on experiment sources.
- Today the experiments contain only original code written from behaviour, plus slot indices and struct layouts taken from
  the headers as facts. `rust-gamedll-stub/src/lib.rs` defines `KeyValueData` (4 fields) as `#[repr(C)]`. That is a tiny
  interface fact, but it is the first HLSDK-shaped item in the repo, so the NOTICE should cover it.

## 4. File-level review of the code already ported (2026-12-08)

Brought forward from S4 (D7) because the movement code was already translated in S2 (D17). Checked against upstream
`rehlds/ReGameDLL_CS`, cloned on 2026-12-08 into the gitignored `target/license-review/` (HEAD `6433fac`, 2026-12-05,
845 commits). **[verified]** means read in the files or the git history in this session. **I am not a lawyer.**

### Which upstream state the vendored copy is

The CSJS fork vendors ReGameDLL in `game/cs16-client/3rdparty/ReGameDLL_CS` with no git history.
- **Closest upstream commit:** `2195b47` (2026-07-10). It differs from the vendored copy in 21 of 548 files under
  `regamedll/` **[verified]**, so the copy is a snapshot from around that date with a few changes.
- **Every movement file is byte-identical to upstream.** Blob hashes **[verified]**:
  - `pm_shared.cpp` equals upstream from `d3fc7ac` (2025-03-28) until `b088984` (2026-08-28), which changed it.
  - `pm_math.cpp`, `pm_shared.h`, `pm_defs.h`, `pm_movevars.h`, `pm_materials.h`, `pm_info.h`, `pm_math.h`,
    `pm_debug.*` and `common/mathlib.h` equal upstream HEAD.
- **The vendored copy includes the July 2025 transition:** `LICENSE` is MIT and `LICENSE-TRANSITION.md` is present.

### What the files and the history say

| File (as ported into `crates/csrs-pmove`) | Header | First commit | Authors by line (`git blame -w` at `2195b47`) |
|---|---|---|---|
| `pm_shared/pm_shared.cpp` (3,581 lines) | **none** | `56c2cb6`, 2015-06-30, s1lentq | s1lentq/s1lent 3,260; Garey 188; Francisco Muñoz 84; Alibek Omarov 16; Alejo 15; fl0werD 7; Vaqtincha 5 |
| `pm_shared/pm_math.cpp` (384) | none | `56c2cb6` | s1lentq/s1lent 384 |
| `pm_shared/pm_shared.h`, `pm_defs.h`, `pm_movevars.h`, `pm_materials.h`, `pm_info.h` | **GPL-2.0-or-later with the Half-Life linking exception** | `56c2cb6` | mostly s1lentq/s1lent. `pm_shared.h` also has dreamstalker 22, Francisco Muñoz 7, Adrian Cirstea 2 |
| `common/mathlib.h` (159) | GPL-2.0-or-later with the HL exception | `56c2cb6` | s1lentq/s1lent 105, theAsmodai 46, Alibek Omarov 8 |

- **The repository's licence history [verified]:**
  - GPL-3.0 from the first import (`56c2cb6`, 2015). A `LICENSE` file has been present since `cf95faa` (2016-10-11).
  - The MIT transition is `aef0be9` (2025-07-19). It changed `LICENSE`, added `LICENSE-TRANSITION.md` and edited
    `README.md`. **It changed no source file header.**
- **`LICENSE-TRANSITION.md` [verified]:**
  - It names five contributors who agreed: s1lent, Vaqtincha, In-line, wopox, WPMGPRoSToTeMa.
  - It says all significant contributors agreed, and that previous contributions are MIT "unless otherwise noted".
- **Provenance [verified, `README.md:2-5`]:** ReGameDLL describes itself as the result of reverse engineering Valve's
  original CS game library (HLDS build 6153beta), using the debug information embedded in the Linux `cs.so`.
- **Half-Life SDK [verified, 2026-12-08]:**
  - Valve's SDK `pm_shared/pm_shared.c` still carries the 1996-2002 notice: non-commercial enhancements to Valve
    products only.
  - Valve's `LICENSE` in `ValveSoftware/halflife` was last changed on 2019-06-06 ("Update and fix SDK license"). It is
    byte-identical to this repo's `licenses/valve-hl1-sdk/LICENSE` (sha256 `131212c5...`). It allows use, modification
    and distribution free of charge only, and requires the licence text to be included.
- **The engine interface headers that `crates/csrs-abi` mirrors (S1) [verified, Xash3D tree at fork `f648675`]:**
  - Valve's 1996-2002 notice: `eiface.h`, `progdefs.h`, `edict.h`, `custom.h`, `entity_state.h`, `weaponinfo.h`,
    `const.h`, `pm_defs.h`.
  - GPL-3.0-or-later (Xash3D's own): `physint.h`, `com_model.h`.
  - GPL-2.0-or-later (from Quake: id Software 1997-2001, with Xash3D changes): `cvardef.h`.

### What that means for this repo (plain terms, not legal advice)

1. **Our licence choice holds [inferred].**
   - Whichever way the ReGameDLL movement code is read, GPL-3.0-or-later can carry it: MIT (the transition),
     GPL-2.0-or-later (the headers, which the transition did not touch), or GPL-3.0 (before July 2025).
   - The Half-Life linking exception is an extra permission. A derivative may drop it, and `csrs-pmove` does not need
     it, because it links with no proprietary Valve engine.
   - The NOTICE wording "ReGameDLL: MIT, many files still with GPL-2.0-or-later headers" was correct. It now says that
     the movement headers are among those files.
2. **Contributors not named in the transition [inferred].** About 310 of `pm_shared.cpp`'s 3,581 lines (8.7%) were last
   touched by people who are not among the five names. Their MIT status rests on the project's statement that all
   significant contributors agreed. That does not matter here: under GPL-3.0-or-later their pre-2025 GPL-3.0
   contributions are covered either way.
3. **The Valve-derived part is the real constraint [inferred].**
   - The movement code descends from the Half-Life SDK's `pm_shared.c` (Valve SDK licence: free distribution only,
     include the text) and from Valve's closed CS library, recovered by reverse engineering.
   - The SDK licence covers the first. Nothing grants rights to the second. A reimplementation recovered from a binary
     is in the same position as ReGameDLL itself: distributed openly for a decade, but without an explicit grant from
     Valve.
   - For this repo that means: free distribution only (already in NOTICE), no claim that MIT covers the movement code,
     and a clear statement that the code descends from ReGameDLL and Valve's SDK. **If you ever want anything beyond a
     free, non-commercial, source-available project, ask someone qualified first.**
4. **Interface headers [inferred].**
   - `csrs-abi` mirrors struct layouts and function-table order from Valve's interface headers, which are
     interoperability facts. It copies no code bodies.
   - It falls under the "mirrors HLSDK interface structures" paragraph of NOTICE (Valve SDK terms), plus GPL-3.0-or-later
     for the two Xash3D headers whose layouts it uses (`physint.h`'s physics interface, and `cvardef.h`'s `cvar_t`).
     GPL-3.0-or-later is this repo's licence anyway.
5. **The S1 game library [inferred].** `crates/csrs-game-thin` follows ReGameDLL's `dlls/client.cpp`
   (`AddToFullPack`, `CreateBaseline`, `UpdateClientData`, `GetHullBounds`, `SetupVisibility`), the spawn fields of
   `player.cpp` and the light styles of `world.cpp` closely. It is treated like `csrs-pmove`: derived from code of
   Valve ancestry, under the SDK's free-distribution condition, named in NOTICE. File headers [verified, read
   2026-12-08]: `player.cpp` carries the GPL-2.0-or-later header with the Half-Life exception (`player.cpp:1-27`);
   `client.cpp` and `world.cpp` carry no licence header, like `pm_shared.cpp`, so ReGameDLL's MIT LICENSE plus the
   SDK terms are what applies to them.
6. **What is easier [inferred].** Files with no Valve or Quake ancestry are clean MIT after the transition: ReGameDLL's
   own additions, such as its API layer, `REGAMEDLL_ADD` features and later contributors' fixes. The rules code in
   `dlls/` mostly descends from Valve's CS, as `pm_shared.cpp` does, so the same constraint will apply to S5.

### Attribution actions taken (2026-12-08)

- `NOTICE`, "Derived code": now names the upstream commit range, the GPL-2.0-or-later headers of the movement headers,
  the reverse-engineering provenance, `csrs-abi` and `csrs-game-thin` (S1).
- `licenses/regamedll/LICENSE` (MIT text) stays. The GPL-2.0 text that the old headers refer to is not added: we
  distribute under GPL-3.0-or-later, whose text is `LICENSE` [inferred: GPL-2.0-or-later code may be conveyed under a
  later version].
- `licenses/valve-hl1-sdk/LICENSE`: re-verified identical to upstream.

## 5. Engine provenance for S4 (2026-12-11)

S4 (`BUILD-PLAN.md`, task 1, D20) writes a Rust engine whose behaviour follows Xash3D FWGS, and hosts ReGameDLL as an
unmodified local binary. ReGameDLL is not ported in S4 and nothing of it is distributed, so its file-level `git blame`
review stays with S5 (it was done for the movement code in section 4). What S4 needs is the provenance of the engine
files it reproduces. Tree: the fork's `game/engine` at `f648675` (2026-11-28). **I am not a lawyer.**

### What the headers say [verified, read 2026-12-11]

- **43 engine files checked, all GPL-3.0-or-later** ("either version 3 of the License, or (at your option) any later
  version"):
  - all 15 `engine/server/*.c` files and `server.h`;
  - in `engine/common/`: `mod_bmodel.c`, `model.c`, `mod_studio.c`, `mod_sprite.c`, `mod_local.h`, `world.c`,
    `world.h`, `pm_trace.c`, `pm_surface.c`, `pm_local.h`, `net_chan.c`, `net_encode.c`, `net_buffer.c`, `common.c`,
    `cvar.c`, `cmd.c`, `host.c`, `infostring.c`, `net_ws.c`, `zone.c`, `filesystem_engine.c`, `custom.c`, `hpak.c`,
    `sounds.c`;
  - in `public/`: `crclib.c`, `xash3d_mathlib.c`, `xash3d_mathlib.h`.
  - and, for the S3 crates already written, the two client files they follow: `engine/client/cl_main.c` and
    `engine/client/parse/cl_parse.c`, also GPL-3.0-or-later.
- **Copyright holders named.** Most name only "Uncle Mike" (2007-2018). Others name later Xash3D authors: a1batross
  (`sv_filter.c`), jeefo (`sv_query.c`), Alibek Omarov (`sounds.c`). Two name earlier holders:
  - `zone.c`: id Software (1996-1997), DarkPlaces contributors, Uncle Mike, Xash3D FWGS contributors;
  - `filesystem_engine.c`: Mathieu Olivier, DarkPlaces contributors, Uncle Mike, Xash3D FWGS contributors.
- **`net_websocket.c` has no header.** It is CSJS's own addition (section 1). S4 writes its WebSocket transport from
  RFC 6455 and the S3 capture observations, not from that file.
- **Format headers S4 will read or mirror:**
  - `common/bspfile.h`, `common/com_model.h`, `engine/physint.h`: GPL-3.0-or-later (Uncle Mike);
  - `engine/studio.h` and `common/r_studioint.h`: Valve's 1996-2002 notice (non-commercial enhancements to Valve
    products only), the same notice as `eiface.h`. They matter for `pfnGetModelPtr` (studio data) and for hitbox
    traces (`Server_GetBlendingInterface`).
- **Upstream** `FWGS/xash3d-fwgs` (GitHub API, 2026-12-11): `license` is still null (no LICENSE file); last push
  2026-12-10. The per-file headers are therefore the licence statement.

### Ancestry beyond the headers

- The core files carry only Xash3D copyrights, but their algorithms descend from Quake and the GoldSrc SDK. For
  example, the hull trace in `sv_world.c` and `pm_trace.c` is the Quake recursive hull check, and the server's frame
  structure follows Quake's `sv_main.c` [inferred from reading; the code says so only in comments such as
  `sv_phys.c:1271-1286`, "stupid quake bug"].
- id Software released the Quake engine source under GPL-2.0-or-later in 1999 [recalled, not checked this session].
  Code under GPL-2.0-or-later may be conveyed under GPL-3.0-or-later.

### What that means for this repo (plain terms, not legal advice)

1. **A Rust engine that follows Xash3D's behaviour closely is a derivative of GPL-3.0-or-later code [inferred]**, as
   section 2 already says. This repo's licence is GPL-3.0-or-later, so there is no conflict and nothing to relicense.
2. **The Quake ancestry changes nothing for us [inferred].** GPL-2.0-or-later code may be conveyed under
   GPL-3.0-or-later.
3. **Valve's interface headers stay the sharpest edge [inferred].** Mirroring `studio.h` or `r_studioint.h` layouts (S4
   task 4, hitbox traces) brings them under NOTICE's Half-Life SDK paragraph: free distribution only, licence text
   included. When `csrs-abi` gains those mirrors, NOTICE's `csrs-abi` paragraph must list them.
4. **Hosting ReGameDLL [inferred].** The Rust engine loads the user's own local `cs_server.so` at run time. Nothing of
   ReGameDLL is copied into this repo or distributed, so its licence adds no obligation here. Its GPL-2.0-or-later files
   are compatible with a GPL-3.0-or-later host either way.

### Attribution actions taken (2026-12-11)

- NOTICE, "Derived code": a new paragraph names the S3 protocol crates as derived from Xash3D FWGS's network code,
  GPL-3.0-or-later. They reproduce `net_buffer.c`, `net_chan.c`, `net_encode.c`, the LZSS in `common.c`, and the
  message reading and sign-on of `sv_client.c`, `parse/cl_parse.c` and `cl_main.c`, bit for bit, quirks included, so
  they are treated as derived, not as independent implementations. It also states that the S4 engine crates follow
  Xash3D FWGS's server code under the same terms. This paragraph was missing after S3.

## 6. ReGameDLL's resource archives for bots and the Condition Zero hostages (2026-12-15)

Upstream ReGameDLL keeps two archives beside its code: `regamedll/extra/zBot/bot_profiles.zip` and
`regamedll/extra/HostageImprov/host_improv.zip` (pinned in `refs/upstream/`, audited in `docs/zbot-audit.md`). They
contain game content: the bots' profile and phrase databases (both name Turtle Rock Studios as author), 487 voice
WAVs, four Condition Zero hostage models and their voices [verified: read]. Neither archive, nor `regamedll/extra/`,
carries a licence [verified]. The repository's MIT licence is its contributors' grant and can cover only what they
own [inferred]. This repo therefore treats the archives as Valve game data: never committed, kept in private storage,
put on R2 only with the owner's approval. Their names, sizes and hashes may be committed, as manifests are. Where the
files may come from (the owner's own Condition Zero, or ReGameDLL's copies for private use) is the owner's decision
(`docs/zbot-audit.md` section 7). The code that uses them is MIT like the rest of ReGameDLL (section 4).
