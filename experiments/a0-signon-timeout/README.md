# a0-signon-timeout (task A0.0)

**Question.** If the browser loader holds sign-on inside `Module.onMapResources` while it downloads a map's files, what drops the
connection, and after how long? Candidates: the engine client's `cl_timeout` (60 s without a packet), the server's WebSocket idle
timer (60 s without a received message, `net_websocket.c:160`, `:183`), the server's sign-on timeout (`sv_connect_timeout`, 60 s
from the start of sign-on, `sv_main.c:44-46`, `:536-543`), or the Cloudflare tunnel in production.

**Method.**
- **Client:** the unmodified, already-built CSJS browser client (`~/code/csjs/game/client/dist`, read only), copied into the
  gitignored `work/`.
  - The copy gets one patch (`prepare.sh`): it passes a page-defined `onMapResources` into the Emscripten Module options, which is
    where the engine's `CL_PrepareBrowserAssets` looks for the hook.
  - The probe page (`page.html`) implements the hook as "wait N seconds, then resolve". It downloads no files, since `valve.zip` is
    already unpacked.
- **Browser:** headless Chromium (Playwright 1.65.1 image, SwiftShader WebGL), driven by `probe.mjs`. It logs client events and
  counts WebSocket frames in each 5 s window.
- **Server:** the unmodified `csjs-public-server` image (production entrypoint: Metamod, AMXX and ReGameDLL) on `de_dust2`.
- **Network:** both containers run on an `--internal` Docker network, with no internet access and no published ports. Game data is
  mounted read-only, and every container uses `--rm`.
- **Runs:** holds of 0, 30, 60 and 120 s with default server settings, then 60 and 120 s again with `+sv_connect_timeout 180`
  (the A/B check).

**Commands.**
```sh
./prepare.sh                      # copy the client, patch the copy, install the Playwright driver into work/
GAME_DATA=~/path/game-data VALVE_ZIP=~/path/valve.zip ./run.sh                  # holds 0 30 60 120
GAME_DATA=... VALVE_ZIP=... HOLDS="60 120" TAG=-sct180 SERVER_ARGS="+sv_connect_timeout 180" ./run.sh
# the proposed server.cfg change (patches/csjs/), mounted read-only over the image's server.cfg:
GAME_DATA=... VALVE_ZIP=... HOLDS=120 TAG=-cfg180 SERVER_CFG=/abs/path/to/patched/server.cfg ./run.sh
```
Output goes to `out/` (gitignored). It contains event logs, console lines and the server log, with file names only.

**Result.** Default server: holds of 0 and 30 s become playable; holds of 60 and 120 s are dropped 61 s after the WebSocket opens. With `+sv_connect_timeout 180`, holds of 60 and 120 s become playable, and so does a 120 s hold with the patched `server.cfg` (`patches/csjs/`). See `docs/a0-results.md` for the full table. In short: the server's `sv_connect_timeout` drops a held sign-on 61 s
after the WebSocket opens. During the hold both sides keep exchanging about 60 packets/s, so neither the WS idle timer nor
`cl_timeout` fires. The Cloudflare tunnel was not tested (owner action).

**Not in this repo.** The client copy, the Playwright driver and all output stay in gitignored `work/` and `out/`.
