# Headless browser: slowdown and memory growth after firing (open issue)

Status: **observed** (measured in the S0.5 runs on 2026-12-07); **cause narrowed, not found** (S4 6c part 5, 2026-12-13:
the addendum at the end and `docs/s4-results.md` 6c-17).
Affects: the e2e harness (`e2e/a0/drive.mjs`, `e2e/s05/run.sh`): headless Chromium in the
`mcr.microsoft.com/playwright:v1.65.1-noble` image, the fork's browser client, two clients on one machine (4 cores, 11 GiB).
It does not affect the server: game state, messages and movement records stay correct (`docs/s05-results.md`).

## What happens

In every S0.5 run where the players fired, the same pattern appears:
1. All scripted input runs on schedule until a player first holds the fire button.
2. After that, each Playwright input call takes longer and longer. Each call returns only when the page has handled the event, so the
   delay is in the page. See the run 4 timings below.
3. The browser's memory grows until the container's memory limit is reached. The kernel's cgroup OOM killer then stops the Chrome
   process (`Memory cgroup out of memory: Killed process ... (chrome-headless)` in `journalctl -k`). The process killed each time held
   **3.1 to 3.7 GB of anonymous memory** (`anon-rss`): the page's own heap, not the GPU or browser process.
4. The client disconnects. The server drops it normally.
5. Variant seen in run 5: the page stops responding but its browser is not killed, and the Playwright call never returns. The script
   then waits until its outer timeout. Fixed in the harness: `drive.mjs` takes a `DEADLINE` and exits by itself, and `e2e/s05/run.sh`
   names the browser containers and stops them on any exit.

Run 4, terrorist client (seconds since page load, start of each action; the planned durations are in the action names):

| action | started | gap to next | planned |
|---|---:|---:|---:|
| `hold:KeyA:2` | 44.2 | 2.1 | 2 |
| `mouse:2` (fire) | 46.3 | 3.2 | 2 |
| `hold:KeyS:2` | 49.5 | 7.4 | 2 |
| `hold:KeyD:2` | 56.9 | 14.7 | 2 |
| `mouse:1` (fire) | 71.6 | 26.3 | 1 |
| `key:KeyR` (reload) | 97.9 | 54.0 | ~1 |
| `wait:3` | 151.9 | 3.0 | 3 |

The counter-terrorist client in the same run looks the same (fire at 46.0, reload key at 122.0, next action at 192.8). Run 3 matches
too.

## Evidence it is tied to input or firing, not to session length

- Run 1: no input reached the game (`docs/s05-results.md`, run history). Both browsers stayed connected for more than 3 minutes,
  with no slowdown and no kill.
- Runs 2-5: every run with firing slowed down after the first shot, and was killed (or hung, run 5) 2-3 minutes later.
- A0 runs (`docs/a0-results.md`): single-browser visits without input, up to 60 s in game, peaked at about 1.9 GiB.
- `fps_max 30` (applied in runs 4-5, confirmed by the server accepting it) did not change the pattern.

| Run | Memory limit per browser | OOM kills | Killed process anon-rss |
|---|---|---:|---|
| 2 | 4 GiB | 2 | 3.29 GB, 3.10 GB (plus one small helper process) |
| 3 | 4.5 GiB | 2 | 3.67 GB, 3.73 GB |
| 4 | 4.5 GiB | 2 | 3.72 GB, 3.69 GB |
| 5 | 4.5 GiB | 1 (plus one small helper process) | 3.69 GB; the other browser **hung** instead: its `mouse:3` input call never returned |

(Kills counted from `journalctl -k` by time window. The kernel log does not name the container, so the run is matched by time.)

## Possible causes (inferred, none tested)

- Weapon effects in the WebGL renderer under software rendering (SwiftShader in headless Chromium): decals, muzzle flashes, temporary
  entities, each allocating textures or buffers that are not freed.
- Sound: each shot starts a sound. With no audio device, a Web Audio path could queue buffers that never play out.
- A leak in the client's JavaScript glue that only fast, repeated events trigger (input events, sound starts, console traffic).
- Pointer lock or mouse events in headless mode: the mouse button is the first non-keyboard input in the script.

## How to narrow it down (not done; a separate task)

1. Same script, one browser, with Chrome's heap and performance tools attached, as the `anon-rss` growth would show there.
2. Firing with sound muted (`volume 0` or the engine's no-sound option), then with decals off, then with a headed browser using the
   real GPU.
3. Holding a movement key for the same time, without firing, to see whether any input does it or only firing.
4. The same actions in a normal desktop browser on the public build, to see whether real players are affected.

## Impact and workaround

- It did not block S0.5. The movement coverage sessions C1-C4 use no browser: the spy's director drives fake players on the server
  (`docs/movement-coverage.md`). The defect stays open as its own item.
- S0.5 is complete despite this. The runs end with the kills, but by then the scripted actions and three timed rounds are already
  recorded.
- Later stages that need long headless sessions with firing (S1 checks, S4 "no prediction errors in 10 min") must fix or avoid this
  first. Today's workaround is short runs with a memory limit per browser, so the machine stays usable.

## Addendum (S1, 2026-12-08): the same kill after a level change

- **What happens.** After `changelevel`, the headless client stops producing frames 12-30 s later. The cgroup
  out-of-memory killer then stops `chrome-headless`, with 1.9-2.3 GB anonymous memory in `journalctl -k`.
- **Measured** [verified]:
  - the wasm heap stays at 256 MB;
  - JavaScript keeps answering while frames stop;
  - a DevTools pause during the stall lands in an idle event listener, not in the engine;
  - Chromium's own log shows nothing before the kill;
  - a 7 GB cap only delays it.
- **Not the game library.** It happens with the Rust library and with ReGameDLL (`e2e/s1/out/mapchange-*`,
  `docs/s1-results.md`). The ReGameDLL client survived a 45 s wait only while it sat in the team menu.
- **Cause still unknown.** The growth is outside the wasm heap, in the renderer or GPU (SwiftShader) side [inferred].
- **Workaround in `e2e/s1/run.sh`.** Move right after the change (about 10 s of movement on the second map).

## Addendum (session 12, 2026-12-08): the whole WSL VM restarted during a short run

- **What happened** [verified from what was left behind]: the session crashed during `e2e/s1/run.sh d18-smoke`
  (Rust library, one movement cycle, no map change, `BROWSER_MEM` 4500m). The output stops at the start: empty
  `player.jsonl`, empty `spy/`. The harness's `csrs-s1` network was left behind because the cleanup trap never ran.
  `uptime` afterwards showed the WSL VM had restarted at about 21:45, two minutes after the run started.
- **Not known:** the cause. The VM's kernel log does not survive the restart. The VM has 12 GB and 8 GB swap
  (`.wslconfig`), and the browser container was capped, so a plain cgroup OOM inside the VM should not have taken
  the VM down [inferred]. Session 6's crash (`docs/STATUS.md`) had the same signature during a browser run.
- **Consequence for S3** [proposal]: browser runs get a host-memory watchdog that stops the browser container when the
  VM's `MemAvailable` falls below a floor. STATUS.md is updated and work is committed **before** each live run, so a
  crash costs only the run.

## Addendum (session 13, 2026-12-09): the VM restarts are host commit exhaustion

- **What happened.** The first S3 reference capture (`cap1`, two browsers on ReGameDLL) ended in a third WSL
  VM restart, about 2.5 minutes in. The new VM-side watchdog did not fire: its last saved sample showed
  5.0 GB `MemAvailable` in the VM, far above its 2 GB floor. The last ~16 s of that log, and the last
  2 KB of the capture, were lost as NUL bytes. Their pages never reached the disk.
- **The cause, from the Windows event log** [verified]: `Microsoft-Windows-Resource-Exhaustion-Detector`,
  event 2004, "low virtual memory condition":
  - logged at **22:05:22** on 2026-12-08, the minute of the `cap1` crash;
  - also at **21:43:27**, matching the session 12 restart ("about 21:45");
  - 16 such events since 2026-12-03, several during earlier sessions.
  Each event names the top consumers: the WSL VM (`vmmemWSL`, 1.6-10.3 GB) and a Windows desktop
  application unrelated to this project, whose memory grows over days (4.6-20.5 GB).
- **Why the VM-side watchdog could not see it** [verified for the settings, inferred for the mechanism]:
  - The host's commit limit is about 32.2 GB on 31.9 GB of RAM: a fixed 256 MB pagefile, not system-managed.
  - The VM's memory is committed on the host as the guest touches it, page cache included. So the
    guest can report gigabytes "available" while the host has none left to give.
  - When the host runs out of commit, the VM is what dies.
- **What this changes.**
  - The browsers' growth while firing is still real (the sections above). It is what pushes the VM's host
    footprint up.
  - The restarts need the other application's footprint as well.
  - A plain cgroup OOM inside the VM (S0.5 runs 2-5) does not restart the VM.
- **Harness changes** (`e2e/s3/capture.sh`):
  - one long-lived `powershell.exe` samples the host's free commit (`Win32_OperatingSystem.FreeVirtualMemory`)
    each second;
  - the watchdog stops the browsers below `HOST_FLOOR_MB` (3000);
  - the run refuses to start below `HOST_START_MB` (10000);
  - the logs are `sync`ed each second;
  - `HOST_WATCH=0` turns the host side off: no `powershell.exe` is started and nothing on Windows is
    queried. Only the VM-side watchdog then remains, and it did not prevent the restarts.
  Checked: the sampler gives 1 value per second, and killing it from WSL ends the Windows process.
- **Owner's options** (host settings, not changed by this project): a system-managed or larger pagefile, or
  closing the growing application before browser runs. Either removes the cause. The watchdog only keeps a
  run from taking the VM down.
- `cap1` is still useful. `csrs-capture summary --prefix` reads its 7,520 records up to the lost page: about
  140 s of two clients through join, menus, buying, chat and firing.

## Addendum (S4 6c part 5, 2026-12-13): measured per process, against C, with the causes removed one at a time

Details and tables: `docs/s4-results.md` 6c-17; runs `private/s4/net/{bm4,bm8,ab4-ab7}-*`; harness
`e2e/s4/browser-memory.sh` and `.py`, `e2e/lib/session-watch.sh` [verified, ran].
- **It is the browser's main process**, not the page. Sampled per process from the host every 5 s: from the spawn the
  browser process grows at 14-29 MB/s; the page's wasm memory (256 MB) and JavaScript heap (12 MB), node, the GPU
  process and the utility processes stay flat. The renderer grows in some sessions, later or alongside. The earlier
  "page's heap" reading above was inferred from the killed process's size.
- **Both servers:** the C reference (Xash hosting ReGameDLL) grows the same way as the Rust server.
- **Not the cause (removed, growth stayed):** input (idle after the spawn), firing (none in these runs), console
  output, the page metrics polling, the capture proxy, Playwright's `--disable-ipc-flooding-protection`, the
  viewport's size (400x300), game sound, the verbose diagnostics. All DevTools traffic is about 0.05 MB/s.
- **8000 MB only delays it:** the same rates, not levelling off; exhaustion at 200-328 s instead of 92-257 s.
- **Observed with it:** the browser process's main and IO threads busy in game (about 1 core, against 0.04 in the
  lobby), input calls stretching because input passes through that process, and in one run memory falling again
  (a backlog that drains, inferred).
- **Next step, if pursued** (not done): Chromium's tracing or a heap profile of the browser process, to see what it
  queues; or a headed browser with a real GPU, to see whether software rendering is part of it.
- **Harness:** sessions are now stopped from outside the container (deadline, memory stall, no progress) with the
  evidence kept, and the host sampler can no longer go stale silently (`e2e/lib/guard.sh`).
