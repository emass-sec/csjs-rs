# patches

Changes proposed for the read-only reference trees. This repo never applies them. The owner reviews each patch and applies it
in their own checkout.

| Patch | Target | What | Verified by |
|---|---|---|---|
| `csjs/0001-sv-connect-timeout-180.patch` | CSJS fork, `server/defaults/cstrike/server.cfg` (copied into the image by `server/Dockerfile:95`) | `sv_connect_timeout 180`: the server's sign-on timeout, raised from 60 s so a browser can download map files inside `onMapResources` (task A0.0) | `experiments/a0-signon-timeout`: patched `server.cfg` mounted over the image's, 120 s hold becomes playable (`docs/a0-results.md`) |

**Status:** `0001` was applied by the owner as fork commit `0a99082` (2026-11-28), and `csjs-public-server:latest` was rebuilt from it.

Apply from the root of the CSJS checkout: `git apply ~/code/csjs-rs/patches/csjs/0001-sv-connect-timeout-180.patch`, then
rebuild the server image.
