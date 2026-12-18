# csjs-rs

A personal learning project focused on Rust, WebAssembly and game engine development through a progressive
reimplementation of the Xash3D FWGS dedicated-server engine and its associated gameplay systems.

The project replaces the original CSJS server stack with a native Rust architecture, including network protocols,
physics, collision detection, BSP processing, entity simulation and game rules, targeting both native Linux and
WebAssembly.

The existing browser client remains unchanged as a compatibility reference, while the original C/C++ implementations
serve as behavioral references for verification. The original stack is the Xash3D FWGS engine, ReGameDLL_CS game
rules, Metamod-P and AMX Mod X, with a browser client built from Xash3D FWGS and cs16-client with Emscripten.

This is an educational project. It is not affiliated with or endorsed by Valve, the Xash3D FWGS project, the ReGameDLL_CS
project or CSJS. It contains **no game files**, and you need your own legally obtained copy of Half-Life and
Counter-Strike 1.6 to run anything beyond the unit tests.

## Architecture

The work is split into the four jobs the original stack does: engine core, game rules, hook layer and scripting. The
crates under `crates/` are, by layer:

| Layer | Crates | What they do |
|---|---|---|
| Assets | `csrs-assets` | Per-map dependency sets and a manifest (path, size, hash), so the browser downloads only what the current map needs |
| Protocol | `csrs-bitio`, `csrs-lzss`, `csrs-netchan`, `csrs-delta`, `csrs-msg`, `csrs-signon`, `csrs-ws` | Xash3D protocol 49 over WebSocket, bit-exact with the C engine, checked against captured traffic |
| Movement | `csrs-pmove`, `csrs-math`, `csrs-pmove-world` | Player movement, bit-identical to the C code the client predicts with |
| Engine | `csrs-bsp`, `csrs-world`, `csrs-engine`, `csrs-host` | Map loading, collision, the server frame, clients, snapshots and the WebSocket server (`csrs-server`) |
| Game interface | `csrs-game`, `csrs-abi`, `csrs-gamedll` | The Rust game interface, and an adapter that hosts the unmodified ReGameDLL library (i686) for side-by-side comparison |
| Test tools | `csrs-spy`, `csrs-capture`, `csrs-probe`, `csrs-game-synth`, `csrs-game-thin`, `fuzz/` | Recording the C stack, scripted network clients, a synthetic game, fuzz targets |

`BUILD-PLAN.md` holds the full plan and every decision (D1, D2, ...). `docs/` holds the design documents and the results
of each stage.

## Milestones and status

| Stage | What it proved | Status |
|---|---|---|
| A0 | On-demand asset delivery for the existing C server | complete |
| S0.5 | A spy shim that records the C engine and game library at work | complete |
| S2 | Rust player movement, bit-identical to C on recorded commands | complete |
| S1 | A thin Rust game library: the unmodified client joins and walks | complete |
| S3 | Protocol crates: captured packets parse and re-encode byte-identically | complete |
| S4 (with S4-R) | A Rust engine hosting the unmodified ReGameDLL; browsers play full rounds | complete |
| S5 | Game rules in pure Rust, judged side by side against ReGameDLL | in progress |
| S6, S7 | WebAssembly server; Rust hook API and optional wasm plugins | planned |

Each completed stage has a results document (`docs/<stage>-results.md`) with what was measured, what was accepted as a
limitation, and which claims were run, read or inferred.

## Building and testing

Requirements: Docker (every build and test runs in a container, so no Rust toolchain is needed on the host) and a POSIX
shell. The workspace builds offline from a vendored Cargo home once the dependencies have been fetched.

After cloning, install the push guard once (Git does not install hooks by itself; `scripts/hygiene.sh` refuses commits
until it is there). It refuses pushes of commits whose author or committer is not a GitHub no-reply address, and of
the history this repository replaced on 2026-12-18:

```sh
cp scripts/git-hooks/pre-push .git/hooks/pre-push
```

```sh
NET=1 scripts/cargo.sh fetch            # once, to fetch the crates
scripts/cargo.sh test --workspace       # the unit and integration tests that need no game files
scripts/clippy.sh                       # lints
scripts/wasm-check.sh                   # the crates that must build for wasm32
scripts/hygiene.sh --all                # the public-repository hygiene check
```

Tests that need game files or the reference library skip with a reason when the input is missing. The full local
regression gate, with your own game data, is:

```sh
GAME_DATA=<your game data root, containing valve/ and cstrike/> scripts/test-all.sh
```

Some comparison tests also need the reference binaries built from the upstream sources (`scripts/build-ref.sh`) or
recordings you make yourself; their scripts say what they need.

## Your own game files

The game's files are not ours to distribute. The tools here work on files you supply from your own installation: they
find the game folders, check files against published hashes, and build manifests and asset stages locally. Nothing in
this repository downloads game content, and nothing derived from game content (maps, models, sounds, navigation meshes,
captures) is committed. Manifests may name files and record their sizes and hashes, never their bytes.

## Known limitations

- The Rust engine still hosts the C++ ReGameDLL for game rules; the pure-Rust rules (S5) are in progress.
- Several behaviours are documented departures from the C engine (each in the stage results with its reason).
- The ReGameDLL host adapter needs an i686 build; the native engine targets x86-64 and wasm32.
- Results were measured on one development machine; the guesses in `BUILD-PLAN.md` are labelled as guesses.

## Security status: experimental, trusted networks only

The server is for **trusted local use only**. It listens on loopback by default, and the scripts publish container ports
on 127.0.0.1. Several protections that an internet-facing game server needs are still open (for example password
enforcement and further resource limits); `docs/network-exposure.md` lists every requirement and its status. Do not
expose the server to untrusted networks, shared LANs, tunnels or reverse proxies until every item there is done.

## Licence

GPL-3.0-or-later (`LICENSE`). `NOTICE` names the projects this work studies and the code derived from them, and
`licenses/` holds the third-party licence texts, including the Half-Life 1 SDK licence. `docs/licensing.md` explains the
reasoning in plain terms (not legal advice).
