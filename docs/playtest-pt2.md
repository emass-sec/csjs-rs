# The final PT phase 2 manual playtest: runbook

Revised 2026-12-16 (session 33, S4-R, D36) for the owner's interactive session on branch `s4/r`. This version adds bots,
several people at once and the memory safeguard. The 2026-12-15 version (two players, no bots) is in Git history.

The session completes PT phase 2 (`BUILD-PLAN.md` PT, *Done when*): "a full round on de_dust2 with two players, you
plus a probe or a second browser, produces the report, and one recorded session replays to the same server output".
It also checks radio playback, blood effects, combat against moving bots and other people, and responsiveness.
Everything runs on this machine: the server, the page and the game files, all on 127.0.0.1. Nothing is uploaded.

## The session's settings

`scripts/play-pt2.sh` starts it. The settings:

| Setting | Value | Change with |
|---|---|---|
| Map | de_dust2 | |
| Bots | 8, split 4 and 4 by zBot's own team balance (`bot_join_team any`, `mp_autoteambalance 1`) | `BOTS=…`; live `bot_quota N` |
| Bot difficulty | 1 (normal; 0 easy, 2 hard, 3 expert) | `BOT_DIFFICULTY=…`; live `bot_difficulty N`, then `bot_kick` (the bots come back at the new level) |
| Player slots | 16. Bots and people share them, and zBot keeps one free, so 8 bots leave room for 7 people | `MAXPLAYERS=…` (at most 32) |
| Start money | $16,000 | |
| Freeze time | 1 s | `FREEZETIME=…` |
| Lag compensation | on (`sv_unlag 1`; the browser's `cl_lc` is 1 by default) | |
| Placement | none: normal spawns, no duel placement | |
| Game files | this machine: the zBot stage (standard radio, 45 files; bot chatter, 487) over the standard stage | |
| Recording | `session.rec`, `metrics.jsonl`, the console, the report: always on | |

Live changes go through `scripts/play-console.sh "<line>"`. They are kept in the recording, so the replay runs them at
the same moment.

## Before you start

1. **Branch and build** (the server was last built at `d9c6efb`; rebuild only if the code changed):
   ```sh
   cd ~/code/csjs-rs && git switch s4/r
   docker run --rm --network none -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/src/target/.cargo-home \
     -e CARGO_NET_OFFLINE=true -v "$PWD:/src" -w /src csrs-rust-i686 \
     cargo build -q --release --target i686-unknown-linux-gnu -p csrs-host --bin csrs-server -p csrs-fs-stdio
   scripts/cargo.sh build --release -p csrs-assets -p csrs-host
   ```
2. **Memory.** The session refuses to start when Windows has less than 8,000 MB of free commit. While it runs, the
   server is stopped if free commit falls under 3,000 MB or the VM's available memory under 2,000 MB. The watch runs
   for four hours (`PLAY_MAX_S`). Close memory-heavy programs first. Each extra browser costs memory, so watch the
   monitor's `RES` lines before opening another.
3. **Browsers:** normal Microsoft Edge on Windows, hardware-accelerated, started by `scripts/play-browser.sh`. There is
   no headless Chromium in this session.

## The session (one terminal each)

1. **Server, page and game files:**
   ```sh
   scripts/play-pt2.sh                       # or: BOTS=10 BOT_DIFFICULTY=2 scripts/play-pt2.sh
   ```
   It prints the session folder (`private/play-logs/<time>-rust-local/`) and the host's free commit, then serves:
   - the game server: `ws://localhost:27016/ws`;
   - the page: **http://localhost:8080/play**;
   - the game files: `http://127.0.0.1:8081/`.

   The bots join and start playing at once, before anyone connects.
2. **Monitor:** `scripts/play-monitor.sh`. It prints live:
   - `HIT` and `KILL` (hit registration from the game's log);
   - `ROUND`, `TEAM` and `OBJ` (bomb events);
   - `GAP` (a stall of 100 ms or more);
   - `STATUS` (each client's state);
   - `RES` (the server's CPU and memory, and the host's available memory);
   - `ALERT` and `ERROR`;
   - `MARK`.
3. **You:** `scripts/play-browser.sh`. It opens http://localhost:8080/play in its own profile. Pick a team.
4. **Each additional person:** a new terminal with a profile name of its own:
   ```sh
   PLAY_PROFILE=p2 scripts/play-browser.sh
   PLAY_PROFILE=p3 scripts/play-browser.sh
   ```
   Each profile is a separate Edge process, with its own game-file cache (the first load fetches the files from this
   machine) and its own console log (`private/play-logs/browser-p2-<time>.log`). Set a different name in each game
   console (`~`): `name p2`. A second player with the same name is renamed `name (1)`, as in C.
   - An InPrivate window (Ctrl+Shift+N in an open session browser) also works. It needs no terminal, but its console
     messages go to the same log as the window it came from [inferred, not tried], and its file cache is discarded
     when it closes.
   - Another person on another computer is not supported: everything listens on 127.0.0.1 only (D35 (9)).
5. **Prediction errors:** in each browser's game console, type `developer 1; cl_showerror 1`. Corrections then show as
   red lines at the top left ("prediction error: N units", "player teleported"). The server cannot see them, so mark
   them (below).

## What to check

| Check | What to do | Pass |
|---|---|---|
| **Combat against moving bots** | Fight normally, with rifles, pistols and grenades | Hits land where you aim. The monitor shows a `HIT` for each one. Mark any shot that hit on your screen but not in the log, or the reverse |
| **Combat against people** | Two browsers on opposite teams | The same, both ways |
| **Full rounds** | Play several rounds to their end: eliminations, the bomb, the time | Each round ends and the next starts (`ROUND` lines) |
| **Radio** | Every entry of the three radio menus (`z`, `x`, `c`, then the number), a few seconds apart, and the automatic calls: round start, "Fire in the hole", "Bomb has been planted", team wins. Listen for the bots' chatter too | Each call plays in full. Mark any silent or cut-short call, by name |
| **Blood** | Shoot bots and people, body and head | Blood sprays from the hits and leaves decals on nearby walls. Mark "blood ok" or "no blood" |
| **Responsiveness** | Move, turn, strafe and jump around corners and doorways | No rubber-banding, stutter or delayed input. Mark anything you feel, even small |

**While playing:** mark anything odd the moment you see it, for example
`scripts/play-mark.sh "hit not registered: m4a1 on Pat, B doors"`. The mark goes into the server's log, its recording
and the report, at that moment. `scripts/play-console.sh "status"` prints the server's state.

## Ending

1. Ctrl-C in terminal 1. It stops the server, the page and the asset server, ends the memory watch, and writes
   `report.txt` in the session folder.
2. Close the browsers. Each `play-browser.sh` then keeps its console log.
3. Run the offline replay: `scripts/play-replay.sh` (by default the latest session). It replays the recording, with
   the bots' profile folder, and must print `"differing_steps":0`. It refreshes `report.txt`.

The report contains:
- each mark, with the server's log around it;
- the anomalies: fail-stops, panics, engine errors, stalls;
- combat and rounds: hits by person and bot in each direction with damage, kills, each person's hits given and
  taken by weapon, rounds started and ended, and team wins;
- the replay result;
- performance: frame cost, gaps, traffic, entities, the server's CPU and memory.

## What I need afterwards

The session folder's name, and anything you noticed but did not mark. I read the report, the marks with the log around
them, the browsers' console logs and the replay, and write them up as PT phase 2's result, or as what to fix first.

## Result (2026-12-16, D37)

PT phase 2 was completed manually by the owner in session `20261216-020626-rust-local`, which passed all 15
checklist items:
- two people at once, against each other and against bots;
- bots moving, fighting, planting and defusing;
- hit registration on moving targets, headshots and blood;
- complete radio calls and bot chatter, with positional audio;
- 16 rounds and over 20 minutes without a crash;
- stable performance, and an offline replay with 0 differing steps.

One issue is outstanding: about once every one or two minutes, a small forward teleport or a sudden speed-up in
turning. `docs/pt2-movement-anomaly.md` has the analysis. The recording shows single-command view jumps of 45 to 75
degrees that come from the client's own commands; the forward teleport is not in the server's data.

## Movement anomaly: comparison sessions

These are three sessions of about 10 minutes each: Rust with lag compensation, Rust without, and the C reference. Use
the same browser, the same window size, the same settings and the same eight bots for all three, and the unmodified
browser client. Run them one at a time, because they share port 27016. The two symptoms are checked separately
(`docs/pt2-movement-anomaly.md`): the turning jumps are measured from the capture; the forward displacement needs
your marks. One person is enough; a second browser on the same machine adds a variable (H3).

1. Terminal 1 (one of these each time):
   ```sh
   CAPTURE=1 scripts/play-pt2.sh                   # Rust, sv_unlag 1
   CAPTURE=1 UNLAG=0 scripts/play-pt2.sh           # Rust, sv_unlag 0
   CAPTURE=1 SERVER=c scripts/play-pt2.sh          # the C reference, the same profile and settings
   ```
   `CAPTURE=1` puts the capture proxy in front of the server. The capture holds both directions with times, for
   either server. The Rust server also writes its move log live.
2. Terminal 2: `scripts/play-monitor.sh`. Terminal 3: `scripts/play-browser.sh` (the same browser and window size each
   time).
3. In the game console (`~`): `developer 1; cl_showerror 1`.
4. In DevTools (F12, Console): paste the contents of `e2e/s4r/browser-diag.js` once the game has loaded. A
   `[diag] on` line confirms it. It only listens.
5. Play the same routine each time, so the sessions compare: about 3 minutes running in long straight lines with
   little turning (forward displacement), 3 minutes of fast turning, standing and running (turning), then normal play
   against the bots. Mark in the game, with the browser's exact time:
   - **F8** at a forward jump (a teleport or fast-forward in position);
   - **F9** at a turning jump (the view speeds up);
   - if a red `prediction error` or `player teleported` line shows at the top left, press F8 as well and, when you
     can, `scripts/play-mark.sh "prediction error"` with the number.
6. Ctrl-C, and close the browser.

Then for each session (I can run these; `GAME_DATA` is the game-data root the other scripts use):
```sh
D=private/play-logs/<session>
MOUNT="src=$GAME_DATA,dst=/data,readonly" scripts/cargo.sh run -q --release -p csrs-msg --example verify_capture -- \
  /src/$D/capture.cap --delta-lst /data/cstrike/delta.lst --movelog /src/$D/capture-movelog.jsonl
python3 scripts/movelog-report.py $D/capture-movelog.jsonl --browser private/play-logs/browser-<time>.log
python3 scripts/movelog-report.py $D/movelog.jsonl         # Rust only: the server's own view (rewind counters)
```
Reading the result: for turning, the yaw jumps per minute on each server, and how many have a browser movement spike
next to them; for forward displacement, what each F8 mark has next to it (a yaw jump, a long frame, a server-side
position jump, or nothing, which points to a client prediction correction). A cause is only attributed when the
comparison supports it: the same jumps on C and Rust put the cause on the client side; spikes at the jumps point to
the browser's input, and only a browser without spikes and without jumps would confirm that (not one of these three
sessions).

## Checked before handing over (2026-12-16) [ran]

The server side was smoke-tested with exactly these settings, with the server only and no browser:
- In 150 s, 8 bots joined and split 4 and 4. They played 3 full rounds (57 hits, 14 kills), with no fail-stop, panic
  or engine error, and no stall over 17.5 ms.
- `scripts/play-replay.sh` replayed all 15,027 frames with 0 differing steps.
- The report's combat section was also checked on log lines with people in them.

The browser side, people joining, the radio and the blood are what your session checks.
