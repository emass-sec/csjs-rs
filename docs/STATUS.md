# STATUS (resume point)

Updated: 2026-11-28, end of session 2 (after the crash). **The study is complete.** Nothing is committed (the repo has no commits yet).

## Done
- Recovery: no docs had survived; the three partial experiments were kept and finished; no stray containers.
- `FEASIBILITY.md`: final verdict (A, B, C + optional Durable Objects row), risks, enablers, answers to all six question groups.
  All interim numbers re-verified (159/50/5, protocol 49, map CRC, 66,069 engine lines, 86,539 rule lines).
- `components.md`, `interfaces.md`, `protocol.md`, `legacy-to-modern.md`, `rust-ecosystem.md`, `licensing.md`, `plan.md`, `sources.md`.
- Experiments, each with a README:
  - `bsp-map-crc`: Rust = zlib = engine log, CRC 1159425449 for `de_dust2`.
  - `abi-layout`: i386 == wasm32 for all 27 measured sizes and offsets.
  - `rust-gamedll-stub`: a Rust cdylib loaded in the unmodified engine; 101/101 entities created via `SV_CreateEntity`.
  - `do-tick-jitter` (optional): local workerd only; timers about 1 ms late at 100 Hz.
- Final claim re-check: line references spot-checked; 5 corrections made (KeyValue now verified, `server.h` extern count 78,
  `net_websocket.c` confirmed absent upstream, two line ranges).

## Waiting on you
1. Optional: deploy `experiments/do-tick-jitter` to your own Cloudflare account for an edge measurement (I may not).

## Next (only when you ask)
Plan stage 1 (thin A: the client joins and walks), see `plan.md`.

## Decisions applied
- License: GPL-3.0-or-later (`LICENSE`), `NOTICE`, `licenses/valve-hl1-sdk/LICENSE`, SPDX headers on experiment sources.
- Cleanup: removed the images `aldanial/cloc` and `node:22-slim`, both `target/` folders and the scratchpad clones.
- Initial commit made on `main`.

## Machine state created by this study
- Docker image `rust:1-bookworm` (2.24 GB), kept for plan stage 1. No containers or volumes.
- `experiments/rust-gamedll-stub/run.log` (gitignored engine log).
- Session scratchpad (temporary, outside the repo): cloc lists and Cloudflare doc copies.
- Not created by this study, left alone: `csjs-public-server`, `csjs-launcher` and all other images, containers and volumes.
