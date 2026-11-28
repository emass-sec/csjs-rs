# csrs-assets

Stage A0 CLI (`BUILD-PLAN.md` section 7, design in `docs/assets.md`). It builds the manifest that lets the CSJS browser client
download only the files a map needs. Manifests hold **asset names, sizes and SHA-256 hashes only**, never file contents.

| Subcommand | Task | Status |
|---|---|---|
| `scan <game-data> [-o manifest.json]` | A0.1 | done |
| `deps <map>` | A0.2 | not started |
| `trace <map>`, `sets`, `plan-upload` | A0.3 | not started |

## `scan`
Walks `<game-data>/valve` and `<game-data>/cstrike` with the same rules as the CSJS packer (`scripts/prepare-assets.py`):
- allowed first-level directories: `detail events gfx maps media models overviews resource sound sprites`
- allowed extensions in those directories (`.bmp .bsp ... .wav`, 23 in total)
- root files: `*.wad` plus seven named files (`liblist.gam`, `delta.lst`, ...)
- paths are lowercased, and the two browser fonts are renamed to the case the packer uses
- hidden parts and names containing `\`, control characters, `?`, `#` or `:` are skipped
- symlinks are not followed
- case-insensitive duplicates are an error
- `valve/gfx.wad`, `cstrike/liblist.gam` and a `delta.lst` must exist

Every produced name also passes the browser loader's path check (`assets.ts:41-44`).

The packer also copies two fonts from the engine tree when they are missing. `scan` does not do that: it records what is on disk.
Run it on CSJS's prepared `game-data` (which already contains the fonts) or on a Steam install.

## Build and test
Everything runs in the `rust:1-bookworm` container as your user (`scripts/cargo.sh`, offline by default):
```sh
NET=1 scripts/cargo.sh fetch          # once, downloads crates into target/.cargo-home
scripts/cargo.sh test -p csrs-assets  # synthetic fixtures only
MOUNT="src=$HOME/path/to/game-data,dst=/data,readonly" \
  scripts/cargo.sh run --release -p csrs-assets -- scan /data -o /src/private/manifest.json
```
`private/` is gitignored. Do not commit a manifest built from real game data until A0.4 decides what is published.
