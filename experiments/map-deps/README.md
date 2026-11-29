# map-deps

**Question.** Can a small Rust tool list the files a map needs from the BSP alone, and how does that list compare with the files
the real server opens while loading the map? This is input for on-demand asset delivery (`docs/assets.md`).

**What it does.** `src/main.rs` (no dependencies) reads the BSP header, the entity lump and the texture lump. It finds external
textures (miptex `offsets[0] == 0`), resolves each one in the WADs named by the worldspawn `wad` key, and keeps only the WADs that
are used. It adds the six sky images from `skyname`, explicit `.mdl`/`.spr`/`.wav` paths from the entity lump, the
`maps/<map>.res` file and its entries, and existing side files (`maps/<map>.txt`, `_detail.txt`, `.nav`, `overviews/<map>.*`).
Paths are resolved in `cstrike/`, then `valve/`. Output is TSV: path, size, reason. `trace-server.sh` runs the **unmodified
production server image** (Metamod + AMXX + ReGameDLL) under `strace` (installed inside the `--rm` container only), game data
read-only, and records the paths it successfully opens under `/data`.

**Commands** (from this folder; output in the gitignored `out/`, names and sizes only):
```sh
export GAME_DATA=~/code/csjs/website/public/game-data
./run.sh;           MAP=cs_office ./run.sh            # static analysis
./trace-server.sh;  MAP=cs_office ./trace-server.sh   # ground truth from the server
```
The set comparison (directories filtered out; WADs and BSPs excluded from the "global" intersection) was done with `comm`, as
described in `docs/assets.md` section 3.

**Result (2026-11-28).**
| | de_dust2 | cs_office |
|---|---|---|
| Static: files / bytes | 13 / 43,446,804 | 15 / 51,013,977 |
| WADs used / listed | 2 / 3 | 2 / 2 |
| External textures resolved | 29 / 29 | 113 / 113 |
| Server opened (unique paths under `/data`) | 598 (562 files) | 625 |
| Global (opened for both, excluding WADs and BSPs) | 499 files, 47,154,837 B | same |
| Map-specific (static ∪ server-only) | 18 files, 43,488,746 B | 41 files, 51,318,115 B |
| Map-specific files static analysis missed | 5 of 7 | 26 of 30 |
| Static files the server never opens | 6 sky + 2 overview | 6 sky + 2 overview |

**Findings.**
1. Static analysis is exact for **WADs** (it resolves every external texture) and for client-only files (sky, overview).
2. It misses **indirect precaches** that the game library derives from classnames and numeric keys (breakable `material` -> gib
   model and debris sounds, door `movesnd`/`stopsnd`, hostage sounds, `smoke.spr`). The server's precache list, recorded once per
   map, is needed for those.
3. A raw server trace overstates WADs (the filesystem opens all 31; first written as 29, corrected in A0.3 from the same `out/` trace) and maps (24 other BSPs). Filter them, or use the server's
   resource list, which includes only WADs with `usage > 0`.
4. The 499-file global precache set (47 MB) is shared by every map and can be cached once.
5. The 598 count matches the wasm study's "598 unique files" for the same image and map [inherited]. Here, 36 of the 598 paths are directories, so the study probably counted paths too.

**Not covered.** The client-only base set (HUD, menus, fonts) must be recorded in the browser. File hashing is in the design,
not in this experiment.
