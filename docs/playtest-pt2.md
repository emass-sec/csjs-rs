# The final PT phase 2 manual playtest: runbook

Prepared 2026-12-15 (session 31) for the owner's session that completes PT phase 2 (`BUILD-PLAN.md` PT, *Done when*:
"a full round on de_dust2 with two players, you plus a probe or a second browser, produces the report, and one
recorded session replays to the same server output"). It also checks the radio fix, the blood fix and session
recording. Everything stays on this machine. The page loads the game files from the private R2 bucket (mode `r2`), or
from this machine (mode `local`).

## What this session checks

| Check | Why | What to do | Pass |
|---|---|---|---|
| **Radio playback** | The third playtest heard radio voices cut short. 6e-3 found 36 radio files missing from the delivered sets. The manifest with all 42 is on R2 since 2026-12-15 (6e-13) | Every entry of the three radio menus (`z`, `x`, `c`, then the number), a few seconds apart. Also listen for the automatic calls: round start ("Let's go", "Move out", "Lock and load"), "Fire in the hole" when you throw an HE grenade, "Bomb has been planted", and the team-win calls | Each call plays in full. **Mark any call that is silent or cut short** (below), naming the call |
| **Blood** | 6e-5 registered `violence_hblood` and three related variables. Before, the game read them as 0 and drew no blood. Never yet seen in a browser | Shoot the companion (body and head) | Blood sprays from the hits and leaves decals on nearby walls. Mark "blood ok" or "no blood" |
| **A full round, two players** | PT phase 2's *Done when* | You and the companion probe, until the round ends (one of you dies, the bomb, or the time) | The round ends and the next one starts |
| **Session recording** | The other half of *Done when* | Nothing: `SERVER=rust` records automatically | `scripts/play-replay.sh` reports `differing_steps: 0` |
| Also, if you have time | Untested by hand (6e-4, 6d-22) | Defuse a bomb with and without a kit; break a crate, and check it is back next round | as in normal play |

## Before you start

- Branch `s4/task-6e`. If the code changed since the last build, rebuild:
  - the i686 server: `docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home -e CARGO_NET_OFFLINE=true -v "$PWD:/src" -w /src csrs-rust-i686 cargo build -q --release --target i686-unknown-linux-gnu -p csrs-host --bin csrs-server -p csrs-fs-stdio`
  - the host tools: `scripts/cargo.sh build --release -p csrs-assets -p csrs-host`
- Memory: Windows needs at least 8,000 MB free commit (the guard of `docs/headless-browser-memory.md`). If it is lower,
  close programs first. The scripts do not force past it.
- The browser profile of `scripts/play-browser.sh` keeps its game-file cache. The new manifest differs from the old
  one by 39 radio files only (1,281,648 bytes), so the first page load fetches those and nothing else.

## The session (four terminals)

1. **Server and page:** `SERVER=rust scripts/play-local.sh r2`
   - If the R2 page fails to load, use `SERVER=rust scripts/play-local.sh local` instead: the same manifest, served
     from this machine.
   - It prints the session folder (`private/play-logs/<time>-rust-r2/`).
2. **Monitor:** `scripts/play-monitor.sh` (server status, kills and hits, marks, live).
3. **Browser:** `scripts/play-browser.sh`. It opens `http://localhost:8080/play` and keeps the browser's console in
   `private/play-logs/browser-<time>.log`. Join the counter-terrorists.
4. **Companion:** `scripts/play-probe.sh`. A second player on the terrorists walks around. For the blood check,
   `PROBE_MOVE=stand scripts/play-probe.sh` makes it stand at its spawn. Ctrl-C stops it, and you can start it again
   at any time.

**While playing:** mark anything odd the moment you see it, with a short note:
`scripts/play-mark.sh "radio cut: Enemy spotted"`. The mark goes into the server's log, its recording and the
report, at that moment. `scripts/play-console.sh "status"` shows the server's state.

**Ending:** Ctrl-C in terminal 1. It stops the server, the page and the asset server, and writes `report.txt` in the
session folder. Then run `scripts/play-replay.sh` (by default the latest session). It replays the recording offline
and must print `"differing_steps":0`.

## What I need afterwards

The session folder's name, and anything you noticed that you did not mark. I read the report, the marks with the log
around them, the browser's console log and the replay. Then I write them up as PT phase 2's result (or as what to fix
first).
