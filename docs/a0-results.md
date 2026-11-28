# Stage A0 results (in progress: A0.0 and A0.1 done)

Branch `stage/a0`. Tags: **[verified]** ran or measured in this stage; **[inferred]** reasoning; **[untested]** not run.
Paths into the CSJS tree are relative to `~/code/csjs/game/engine/engine/` unless stated.

## A0.0 Sign-on timeout probe (2026-11-28)

**Question.** If the loader downloads a map's files *inside* `Module.onMapResources` (that is, during sign-on), what drops the
connection, and when? This was the stage's riskiest assumption (`BUILD-PLAN.md` risk 4). Method and commands are in
`experiments/a0-signon-timeout/README.md`. In short:
- the unmodified built client (a patched **copy** that installs a hook which waits N s)
- headless Chromium
- the unmodified `csjs-public-server` on `de_dust2`
- an offline Docker network

### Results [verified]
Times are seconds from page load. In every run the WebSocket opened at about 11.7 s and the hook was called about 1.6 s later,
with **476 resources** for `de_dust2`.

| Hold | Server setting | Hook resolved | Outcome | Time from WS open to the event |
|---|---|---|---|---|
| 0 s | default | 13.7 | **playable** at 21.2, still connected 20 s later | 9.2 s |
| 30 s | default | 43.3 | **playable** at 51.0, still connected 20 s later | 39.3 s |
| 60 s | default | (73.3, too late) | **dropped** at 72.7: "Game engine disconnected before the game became playable." | 61.0 s |
| 120 s | default | never | **dropped** at 73.0 | 61.0 s |
| 60 s | `sv_connect_timeout 180` | 73.5 | **playable** at 81.1, still connected 20 s later | 69.3 s |
| 120 s | `sv_connect_timeout 180` | 133.3 | **playable** at 141.0, still connected 20 s later | 129.3 s |

- **Traffic keeps flowing during the hold.** Both directions carried about 300 WebSocket frames per 5 s (about 60 packets/s)
  for the whole hold. So the server's 60 s WebSocket idle timer (reset by every received message, `common/net_websocket.c:183`)
  and the client's `cl_timeout` (60 s since the last received packet, `client/cl_main.c:3180`) never come close to firing.
- **The cause is the server's sign-on timeout.** `SV_CheckTimeouts` (`server/sv_main.c:509-560`) drops a client still in
  `cs_connected` or `cs_spawning` once `sv_connect_timeout` seconds (default 60, `sv_main.c:45`) have passed since
  `connection_started`, unless a file-download fragment was acknowledged more recently. Browser-side downloads acknowledge no
  fragments, so they get no extension. The drop at exactly 61 s in both default runs matches this, and the A/B rows above
  confirm it.
- **Map changes get a fresh budget.** On `changelevel`, every connected client's `connection_started` is reset
  (`server/sv_init.c:632-639`), so the delta download for the next map gets its own 60 s [verified in code, not run].
- **Upstream difference.** Upstream Xash3D FWGS (`engine/server/sv_main.c` at `5d406526`, read 2026-11-28) also has
  `sv_connect_timeout 60`, but `sv_connect_timeout_ban` defaults to **1** there: a timed-out sign-on also bans the IP for
  2 minutes. CSJS sets the default to 0 and adds the download-acknowledgment extension. A future Rust engine (S4) must not copy
  the upstream ban default.
- **Not tested:** the Cloudflare tunnel and any reverse proxy in production. These are owner actions; the plan does not allow
  touching Cloudflare. A WebSocket that carries 60 packets/s is not idle, so an idle timeout there is unlikely to fire first
  [inferred].

### What this means for the loader [inferred from the measurements]
- **Budget inside the hook:** 60 s, minus about 1.6 s from WS open to the hook, minus about 7.7 s from resolving the hook to
  playable (precache and spawn must also finish before `cs_spawned`). That leaves about **50 s** on this machine. Headless
  SwiftShader is slow, so a real browser probably has a little more.
- At 50 s, the `de_dust2` map set (43.5 MB) needs about 7 Mbit/s. Global plus map set (90.6 MB, a first visit with nothing
  cached) needs about 15 Mbit/s. Both are uncompressed sizes; gzip on the wire lowers them.
- **Mitigations, in order:**
  1. **Prefetch before connecting** (already the design in `assets.md` 4.3 step 2). Ask the server for its map (`info` query),
     download base, global and the map set, then connect. Sign-on then finds everything cached and the hook resolves at once.
  2. **Watchdog inside the hook.** If the remaining downloads will not finish in about 40 s, reject the hook (the engine
     disconnects with a clear message), finish downloading, then reconnect automatically. The reconnect is cheap because the
     files are now cached.
  3. **Server-side cvar (owner choice).** `sv_connect_timeout 180` in `server.cfg` needs no code change. The cost is that slots
     held by stuck sign-ons are freed later.
  4. **Map changes** cannot be prefetched by the map name the client is joining. Use the `nextmap` / mapcycle value when the
     server exposes it, and otherwise rely on the fresh 60 s and the fact that `halflife.wad` is shared (the `cs_office` delta
     is about 13 MB).

## A0.1 `csrs-assets scan` (2026-11-28)

- `crates/csrs-assets`: `scan <game-data> [-o manifest.json]` reproduces the CSJS packer's filter, lowercasing and font renaming
  (`scripts/prepare-assets.py`), and checks every name against the browser loader's rules (`game/client/src/assets.ts:41-44`).
  It writes `{"format": 1, "files": {name: {size, sha256}}}`, sorted. Dependencies: `serde`, `serde_json`, `sha2`, all
  MIT/Apache (`docs/dependencies.md`).
- **Tests:** 5 unit tests and 7 integration tests, all on synthetic trees generated by the tests. They cover the filter rules,
  the SHA-256 test vector, hashing in chunks larger than the 1 MiB read buffer, case duplicates, required files, symlinks
  (neither followed nor shipped), and JSON round-trip and determinism. All pass [verified].
- **Check against real data** (run locally, output in gitignored `private/`, not committed). `scan` on CSJS's prepared
  `game-data` gives **5,095 files, 761,972,562 bytes**. That is identical to `valve.zip`'s entry list: same names, every size
  equal, 0 extra and 0 missing. 202 sampled SHA-256 values (200 random files plus `halflife.wad` and `de_dust2.bsp`) match
  hashes of the zip entries. The run took 8 s [verified].
- **Correction to the study:** the unpacked size is **762 MB (727 MiB)** by the sum of file sizes. The study's "739 MB" figure
  was a different measure (probably disk usage). The 5,095 file count stands.
- **Effort:** A0.0 about half a day, as guessed. A0.1 well under a day. The CLI as a whole is still within the 3-5 day guess.
