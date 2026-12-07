# CLAUDE.md: Rust port design and feasibility study

Repo: `~/code/csjs-rs` (new, **public** GitHub repo). Working name `csjs-rs`.

## This is a research and design task only

Decide whether, and how, the CSJS Counter-Strike 1.6 server stack could be rebuilt in Rust: consolidated into one
streamlined Rust codebase with the old, hard-to-port technologies modernized. The long-term motive is learning, and
making the server easy to compile to WebAssembly. **Do not build the port.** The deliverables are written documents plus tiny
throwaway experiments that answer a specific question. Do not start an implementation, even partially, unless I ask.

This is a personal lab project. I use my own legally obtained Half-Life and Counter-Strike 1.6 files for personal use only.

## Read-only references (never modify these)

- `~/code/csjs`: my fork of `lklacar/csjs-core`. The source to study: `server/Dockerfile`, `Makefile`, `game/engine` (Xash3D),
  `game/cs16-client`, `game/client` (the wasm browser client), `server/amxx-xash.patch`.
- `~/code/csjs-wasm-server`, branch `wasm-server`, folder `docs/feasibility/`: a finished study on compiling the **existing C/C++**
  server to WebAssembly. Use it as input: its blocker register, component inventory, syscall inventory and staged plan. Its claims are
  not automatically true here. Re-verify anything you rely on, and mark inherited claims as "inherited from wasm study".
- Run `claude` with `--add-dir` for those two folders. Write only inside this repo.

## What the Rust port would replace

Today's runtime is: **Xash3D** (engine, mostly C) -> **ReGameDLL** (Counter-Strike rules, C++, MIT) -> **Metamod-P** (hook layer,
C++) -> **AMX Mod X** (Pawn scripting plugin, C++, with an x86 JIT). Treat these as four jobs: engine core, game rules, plugin/hook
layer, scripting. The study must say how each job could be done in Rust and in what order.

## Questions the study must answer

### 1. Measure the problem
- Lines of code per component (use `cloc`, report what you counted and excluded), and which parts are really needed for a minimal server
  (engine plus game rules, without Metamod and AMX Mod X).
- Which parts of the engine run on the **server** (dedicated) and which are client-only (rendering, sound, UI). Only server parts matter.

### 2. Interfaces that must stay compatible
Everything here is a compatibility constraint. The goal is that the **unmodified existing browser client** can join. Document each
interface from the actual source, with file paths:
- **Engine to game library API:** the function tables the engine exports to the game DLL and the DLL exports to the engine (HLSDK-style
  `enginefuncs`, `DLL_FUNCTIONS`, `NEW_DLL_FUNCTIONS`, or the equivalent names in this tree). Count the functions and group them.
- **Network protocol:** connection handshake, packet framing, reliable and unreliable channels, delta encoding, user messages, and how
  WebSocket framing differs from UDP in this tree. Note the protocol version the server supports.
- **Player movement and prediction:** the shared movement code (`pmove`-style) that both server and client run. How exactly must a Rust
  version match it? What goes wrong if it doesn't?
- **Maps and data formats:** BSP, WAD, MDL, SPR and `.res`/`.cfg` files: what the server needs to read, and which parts it can ignore.
- **Client-side game library:** what `game/cs16-client` expects from the server (user messages, entity state), because it limits what can change.

### 3. Existing Rust work
Survey public Rust projects for Xash3D or GoldSrc (for example an HLSDK rewrite, protocol crates, FFI bindings, a master server).
For each, record what it does, its license, maintenance status, last activity and how complete it is. Say honestly which are usable
building blocks and which are unfinished hobby projects. Cite URLs and the date you read them.

### 4. Old technology to modern replacement
For each item, say what the problem is, what Rust approach replaces it, and what it costs in compatibility:
- `dlopen` plugin loading and symbol-name lookup
- Metamod-style call interception and in-place machine-code patching (such as the hard-coded offset in `amxx-xash.patch`)
- the x86 JIT in the AMX core (interpreter-only? a Pawn VM in Rust? sandboxed wasm plugins?)
- the busy-wait or `select`-based fixed-rate frame loop, and global mutable state
- struct layouts that depend on a 32-bit C ABI
- UDP sockets, and the native WebSocket listener
- anything else that makes WebAssembly hard (threads, files, time, memory limits)

### 5. Approaches and staging
Evaluate at least these, with pros, cons and risk, and recommend one:
- **A.** A Rust game library that replaces ReGameDLL and is loaded by the existing C engine through the same C ABI.
- **B.** A Rust plugin/scripting layer replacing Metamod-P and AMX Mod X (for example sandboxed wasm plugins).
- **C.** A full Rust server that replaces the engine core as well.
- Any hybrid or order you think is better, based on the evidence.

Then write a staged plan from easiest to hardest. Each stage needs: what it teaches, a concrete "it works" check measured against the
**unmodified client**, a guessed effort (labeled as a guess), and its riskiest assumption.

### 6. Licensing (this repo is public)
- Record each component's license from its LICENSE file and upstream, with the date you checked.
- Explain, in plain terms and without pretending to be a lawyer, what translating GPL code into Rust means (derivative work), how the
  Half-Life SDK license interacts with it, and which pieces (such as MIT ReGameDLL) are easier.
- Recommend a license for this repo, and what attribution and NOTICE files are needed.

### 7. On-demand asset delivery (a product requirement)
The final client must download only the files the current map needs, not one large archive.
- Determine from the source how to compute the file set for a map: BSP texture references,
  entity-lump references (models, sounds, sprites), .res files, the server's precache list sent at
  connect, and client-side files that no map names (HUD, gfx, fonts, UI, player and weapon models).
  Cite the source files. Also find the existing download paths in the engine and in
  game/client/src/assets.ts.
- Design: a manifest (path, size, hash) plus per-map dependency sets, hosted as individual files
  on R2, a client loader that fetches missing files and keeps them in IndexedDB validated by hash,
  and a fallback fetch for any file the dependency analysis missed.
- Propose this as an early, independent stage (it works with the existing C server) and a small
  Rust CLI tool that builds the manifests. Include an experiment: parse a BSP in Rust and list
  its dependencies, and compare with the files actually opened while loading de_dust2.
- Public repo hygiene: manifests may list file names and hashes, but never the assets themselves.

## Rules

- **Research only.** Allowed: reading source and docs, web research, `cloc` and `ripgrep`, and micro-experiments in
  `experiments/<name>/` with a README (question, command, result). Examples: parsing a captured protocol packet, reading a BSP header,
  checking that a Rust crate builds. Prefer a Rust Docker image or a user-level toolchain. Ask before any system package install.
- **Closed-source parts:** only the game assets are closed. Don't decompile, disassemble or run Ghidra on anything. If you think a
  binary needs it, stop and ask me.
- **Public repo hygiene.** Never commit or write to the repo: game files, `valve.zip`, extracted binary contents, credentials or tokens,
  `.env` or `.tfvars` files, my cloud project IDs, account IDs, email addresses, domain names or personal paths. Use `~` for paths.
  Don't paste long excerpts of GPL source into the docs. Cite file paths and line numbers instead and describe the code in your own words.
- Do not touch GCP, Cloudflare without user consent, `~/code/csjs-infra`, or any credential file. Do not modify the reference folders.
- Commit only documents and experiment scripts, and only when I ask.

## Deliverables (all in this repo)

1. `docs/FEASIBILITY.md`: start with a **verdict per approach (A, B, C)** and a confidence level, then the top three risks and the top three
   enablers, then answers to the six question groups.
2. `docs/components.md`: one row per component: role, language, size, license, needed for a minimal server, Rust replacement idea.
3. `docs/interfaces.md` and `docs/protocol.md`: the compatibility contracts from section 2, from the real source.
4. `docs/legacy-to-modern.md`: the table from section 4.
5. `docs/rust-ecosystem.md`: the survey from section 3.
6. `docs/licensing.md`: the licensing findings and the recommended license for this repo.
7. `docs/plan.md`: the staged plan, plus the riskiest assumption at each stage.
8. `docs/sources.md`: every URL, repo, commit and file with the date you read it.
9. `experiments/`: any micro-experiments, each with a README.

Mark every claim as **verified** (read in code, ran, measured), **inherited** (from the wasm study) or **recalled/inferred**. Do not state a
license or platform limit as fact unless you checked it in this session.

## How to work

- Make a task list and keep it updated. Start with the measurement and the interface inventory, because the rest depends on them.
- Send me an early verdict with the top three risks as soon as you have an honest one, then deepen only where it could change the verdict.
- End by re-checking every claim in the report against its source, and fix or downgrade anything unverified.
- If a question needs a decision from me (installing something, touching a binary, licensing choices), stop and ask.
