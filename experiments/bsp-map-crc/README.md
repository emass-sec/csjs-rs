# bsp-map-crc

**Question.** Can a few dozen lines of dependency-free Rust, written from the documented behaviour, read a GoldSrc BSP header
and produce the *same* map CRC the engine sends in `svc_serverdata`, which the client checks against its own copy of the map?

**Background (verified in source).** `CRC32_MapFile` (`~/code/csjs/game/engine/engine/common/mod_bmodel.c:4000-4067`) seeds CRC-32
with 0xFFFFFFFF, feeds lumps 1 to 14 (everything except the entities lump 0) in order, and never calls `CRC32_Final`, so the
value on the wire is the raw register without the final XOR. Single-player games use the constant `"HSAX"` instead.

**Command** (run from this folder; `GAME_DATA` is your own game-data directory, mounted read-only):
```sh
GAME_DATA=~/code/csjs/website/public/game-data ./run.sh
```
Ground truth from the unmodified engine (no network, `--rm`, stops after 25 s):
```sh
docker run --rm --network none --mount "type=bind,src=$GAME_DATA,dst=/data,readonly" \
  --entrypoint timeout csjs-public-server -s INT 25 /csjs/xash -game cstrike -rodir /data \
  -dll /csjs/cs_server.so -console +log on +mp_logecho 1 +maxplayers 16 +map de_dust2 | grep 'Started map'
```

**Result (2026-11-28, `de_dust2`).**
| Source | Value |
|---|---|
| This Rust program (`map_crc_engine`) | `1159425449` |
| Python `zlib.crc32` over the same lumps, XORed with 0xFFFFFFFF | `1159425449` (standard CRC-32 = `3135541846`) |
| Unmodified engine log (`sv_init.c:656`) | `Started map "de_dust2" (CRC "1159425449")` |

All three agree. BSP version 30.

**Conclusion.** The map CRC is a solved, tiny problem for a Rust server. Gotchas: skip lump 0, and do not apply the final XOR.
Only metadata is printed. No map content is written anywhere.

**Follow-up (S3 task 6).** The computation is now `crates/csrs-signon/src/map_crc.rs`, read in full from
`CRC32_MapFile` including its handling of damaged headers, and checked against the map CRC in every
`svc_serverdata` of the reference captures.
