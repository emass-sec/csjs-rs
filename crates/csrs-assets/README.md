# csrs-assets

Stage A0 CLI (`BUILD-PLAN.md` section 7, design in `docs/assets.md`). It builds the manifest that lets the CSJS browser client
download only the files a map needs. Manifests hold **asset names, sizes and SHA-256 hashes only**, never file contents.

| Subcommand | Task | Status |
|---|---|---|
| `scan <game-data> [-o manifest.json]` | A0.1 | done |
| `deps <game-data> <map>...` | A0.2 | done |
| `trace <game-data> (<map>... \| --all) -o <dir>` | A0.3 | done |
| `sets <game-data> <manifest> <traces-dir> [-o manifest.json]` | A0.3 | done |
| `plan-upload <game-data> <manifest> -o plan.tsv [-m manifest.json]` | A0.3 | done |
| manifest format 1 (`schema/manifest-v1.schema.json`) | A0.4 | frozen |
| `stage <game-data> <manifest> <out-dir>` | A0.5 | done (upload itself: `docs/a0-hosting.md`, your action) |
| `base <manifest> <list>... [-o manifest.json]` | A0.7, S4 M3 | done: `sets.base` from lists of names and patterns (`*` within one directory; a pattern that matches nothing fails). `rules/client-base.txt`: the client-side files from the client's source, each with its source line |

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

## `deps`
Lists the files a map names statically, resolved through the same index as `scan` (so every name is a manifest name), searching
`cstrike/` before `valve/`:
- `world`: `maps/<map>.bsp`
- `wad`: the WADs from the worldspawn `wad` key that hold at least one of the map's external textures (miptex `offsets[0] == 0`).
  When a texture is in several WADs, the first listed WAD wins.
- `sky`: `gfx/env/<skyname>{rt,bk,lf,ft,up,dn}`, `.tga` if present, otherwise `.bmp`
- `entity`: `.mdl`, `.spr` and `.wav` paths in entity values. Not `*N` brush models or `!SENTENCE` names. Sounds get the `sound/` prefix.
- `res`, `res-entry`: `maps/<map>.res` and each path it lists
- `side-file`: `maps/<map>.txt`, `_detail.txt`, `.nav`, `overviews/<map>.txt`/`.bmp` when present

Output is TSV on stdout (`asset`, `size`, reasons), then `MISSING` lines for named files that don't exist. A summary per map goes to
stderr. It cannot see precaches the game library makes in code (gibs, debris and door sounds); `trace` adds those.
```sh
MOUNT="src=$HOME/path/to/game-data,dst=/data,readonly" \
  scripts/cargo.sh run -q --release -p csrs-assets -- deps /data de_dust2 cs_office
```

## `trace`
Runs the existing server image (default `csjs-public-server`, production entrypoint: Metamod + AMXX + ReGameDLL) for each map
in **one** throwaway container (`--rm`, game data mounted read-only, no published ports). `strace` is installed inside that
container only, so the container needs network access for `apt-get`. Each map runs for `--seconds` (default 25; the map loads in
about 1 s). The run fails unless the console log shows ReGameDLL's `Mapchange to <map>` line. Map names reach the shell as
arguments, never as script text. Writes `<dir>/<map>.opened.txt`: every path opened under the game data, unfiltered. `--all` traces
every `cstrike/maps/*.bsp`. It needs docker, so run the binary on the host, not through `scripts/cargo.sh`. The container's glibc
(2.36) is older than the host's, so the release build runs on the host:
```sh
scripts/cargo.sh build --release -p csrs-assets
target/release/csrs-assets trace ~/path/to/game-data --all -o private/traces
```

## `sets`
Reads every `<map>.opened.txt` in the traces folder, runs `deps` for each map, and writes the manifest with:
- each trace filtered to manifest names: directories, unshippable paths, and **all WADs and BSPs** are dropped (the server opens
  every WAD and every map at startup; `deps` names the map's own BSP and the WADs it really uses)
- `sets.global`: the intersection of all filtered traces
- `maps.<map>`: `(deps ∪ trace) − global`, with `bytes`. Global files are left out of map sets because the loader always holds `global`.

A manifest from other game data is refused (names or sizes that do not match).

## `plan-upload`
Re-hashes every manifest file (a stale manifest is refused), then decides each object's storage:
- key `a/<sha256[0..2]>/<sha256>` (hash of the uncompressed file); identical files share one object
- gzip in memory (best level, no name, mtime 0, so deterministic); stored gzipped only if that saves at least 10 % **and** 1 KiB
- `-o`: TSV `key, stored, size, stored_size, source, other_names`; `source` is relative to the game-data root, in its on-disk case
- `-m`: the manifest with `stored`/`stored_size` filled in

No network access. Writing the gzipped objects for upload is A0.5.
```sh
G=~/path/to/game-data
target/release/csrs-assets scan $G -o private/manifest.scan.json
target/release/csrs-assets sets $G private/manifest.scan.json private/traces -o private/manifest.sets.json
target/release/csrs-assets plan-upload $G private/manifest.sets.json -o private/upload-plan.tsv -m private/manifest.json
```

## `stage`
Writes the upload tree for a manifest into `<out-dir>`. The folder must be **outside any git work tree** (it holds game bytes):
`a/<xx>/<sha256>` (gzipped with the same deterministic `upload::gzip` when the manifest says so), `m/<build-id>.json` and
`m/latest.json`. Sources are re-hashed and gzipped sizes must equal `stored_size`. A rerun keeps objects of the right size.
Upload order and headers are in `docs/a0-hosting.md`.

## Manifest format 1 (frozen in A0.4)
`schema/manifest-v1.schema.json` (JSON Schema draft 2020-12) is the contract for the browser loader. `schema/example-v1.json` is a
synthetic example that sets every field.
- `format`: the major version, `1`. Readers refuse other values. A change that old readers would misread needs `2`.
- `build`: UTC `YYYY-MM-DDTHH:MM:SSZ`, stamped by every command that writes a manifest (`SOURCE_DATE_EPOCH` makes it reproducible).
  It will name `m/<build>.json` on the CDN.
- `files.<asset>`: `size`, `sha256` (of the uncompressed file), and optional `stored: "gzip"` + `stored_size`, always together.
  They are optional so the storage decision can change without a format change.
- `sets.base`, `sets.global` (the only set names), `maps.<map>` with `files` and `bytes`. Both are omitted when empty.
- Unknown fields are refused. `Manifest::from_json` also checks what a schema cannot express: set members exist in `files`, lists
  are sorted and unique, map `bytes` add up, and names are unique ignoring case.

Independent check with Python `jsonschema` in a throwaway container (it pulls `python:3.12-slim` and pip-installs `jsonschema`):
```sh
docker run --rm -v "$PWD/crates/csrs-assets/schema:/s:ro" -v "$PWD/private:/p:ro" python:3.12-slim \
  sh -c 'pip install -q --root-user-action=ignore "jsonschema==4.*" && python -I /s/check.py'
```

## Build and test
Everything runs in the `rust:1-bookworm` container as your user (`scripts/cargo.sh`, offline by default):
```sh
NET=1 scripts/cargo.sh fetch          # once, downloads crates into target/.cargo-home
scripts/cargo.sh test -p csrs-assets  # synthetic fixtures only
MOUNT="src=$HOME/path/to/game-data,dst=/data,readonly" \
  scripts/cargo.sh run --release -p csrs-assets -- scan /data -o /src/private/manifest.json
```
`private/` is gitignored. Manifests built from real game data stay there. Publishing one (names, sizes and hashes only) is a decision for A0.5.
