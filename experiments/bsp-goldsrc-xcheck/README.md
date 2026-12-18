# bsp-goldsrc-xcheck (S4 task 3d)

**Question.** Does `csrs-bsp` read the raw lumps of every map the same way as an independent reader, `goldsrc-rs` 2.0.0
(MIT, evaluated in task A0.2, see `../goldsrc-rs-eval`)? The engine dump (`bsp_parity`) covers four maps; this covers
every map in the game data, for the fields `csrs-bsp` copies from the file.

**Method.** `src/main.rs` reads each map with both crates and compares:
- entities, visibility, planes, vertexes, edges, surfedges, nodes, texinfo, faces, clip nodes, leafs, mark surfaces,
  submodels and texture headers;
- floats by their bits.

Where `csrs-bsp` applies an engine rule, the rule is applied to the `goldsrc-rs` value first:
- submodel bounds widened by one unit, with 999999 reset;
- texture names cut to 15 bytes and lowercased;
- a texinfo texture out of range clamped to 0, and texinfo flags read as signed 16 bits;
- light offsets scaled by the detected sample count;
- a leaf's visibility offset 0 without visibility data taken as none;
- a submodel origin of zero taken from the entities.

The tool prints map names, a verdict and a count. `run.sh` builds it offline (the `goldsrc-rs` crate is already in the
local cargo cache, and `Cargo.lock` is A0.2's) and runs it with the game data read-only and no network.

**Command.**
```sh
GAME_DATA=~/path/to/game-data experiments/bsp-goldsrc-xcheck/run.sh      # writes out/xcheck.tsv (gitignored)
```

**Result (2026-12-11) [verified, ran].** **150 of 150 maps SAME**: 3,580,017 comparisons and no difference.
Planted mutation: changing one bit of the plane type in the comparison makes all 150 maps differ, so the check is
not vacuous.
