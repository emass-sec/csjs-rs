# PT phase 2: the intermittent movement anomaly

Opened 2026-12-16 (session 34, S4-R). The owner's manual PT phase 2 session passed all 15 checklist items (D37). One
issue remained. About once every one or two minutes, the player saw a small forward teleport or a sudden speed-up in
turning: "briefly fast-forwarding rather than sustained rubberbanding". This document records what the session's
recording shows, what it cannot show, and the comparison sessions that close the gap.

Session: `private/play-logs/20261216-020626-rust-local` (not committed). Rust server at the S4-R head, de_dust2,
eight bots, two people in two Chromium browsers on the same machine, `sv_unlag 1`, 1,386 s, 16 rounds.
Tags: **[verified]** means measured from the recording; **[inferred]** means it fits the evidence but was not measured.

## Method

The recording holds every datagram each client sent, with the server frame it arrived in. The replay is
deterministic (0 differing steps over 138,775 frames), so a move log written during the replay is exactly what the
live server ran. `MOVELOG=1 scripts/play-replay.sh <session>` writes it, and two replays give byte-identical logs.
The move log (`csrs-server --movelog`, a new observer-only option) has one JSON line per client move packet. Each line
holds the msec and view angles of every command in the packet, the sequence number, drops, backups run again,
clock-gate refusals, the origin and velocity after the packet, the life state, and the lag-compensation counters.
`scripts/movelog-report.py` reduces the log per client.

## Findings, per question

| Question | Result | Tag |
|---|---|---|
| Server frame time and scheduling spikes | 10 seconds out of 1,386 had a frame over 10 ms (longest 12.7 ms) or a gap over 20 ms (longest 22.7 ms). None is near a reported event. The worst gap in the seconds holding a view jump (below) is normal: median 15 ms, against 14.5 ms over all seconds | verified |
| usercmd.msec | Mostly 6 ms (about 166 Hz browser frames). Commands of 33 ms or more: 10 and 12 per client, mostly at join and reconnect. While alive: client 8 had 36, 36, 55, 114 and 154 ms; client 9 had 39 to 250 ms. In all but one, the player was standing still afterwards (horizontal speed 0) | verified |
| Commands accumulated or processed in bursts | None. No two packets from one client arrived in the same server frame. The client clock ran at 0.9989 and 0.9887 of the server's. The clock gate refused 0 commands | verified |
| Duplicate, dropped or delayed commands | The sequence number always advanced by the packet's command count, except at client 9's reconnect. Backups were run again only at join and reconnect (1 and 2 packets). Packet gaps: median 39.9 ms, 99th percentile 50 ms. Gaps of 100 ms or more: 5 per client, at join, reconnect and the 3.0 s and 2.8 s stalls of client 9 (505 s and 508 s) | verified |
| WebSocket delivery and batching | Each packet carries 6 commands, about every 40 ms. No bursts (above). Server-to-client timing is not in the recording (it keeps a digest of sent data, not times). The capture comparison sessions measure it | verified, part |
| Client prediction corrections | Not visible to the server. The comparison sessions turn on `cl_showerror 1` | not observable here |
| Browser rendering stalls and accumulated mouse input | Rendering stalls show up as long commands (above), and none came while moving. Accumulated mouse input shows up as **view jumps** (next row) | verified |
| Lag-compensation rewind and restore | Players moved 248,816 and 257,796 times. Every one was put back, and none was left where the game put it. The restore check (R3) never fired | verified |

The two symptoms are investigated separately below (D38): the turning speed-up is in the recording; the forward
displacement is not.

### Turning acceleration: the view jumps

Single commands turn the view by 45 to 75 degrees in the middle of a smooth turn. A normal command turns it by 1 to 6
degrees. The jump goes the same way as the turn, and the turn then carries on at its old rate, from the new direction
[verified].
- Client 8: 27 jumps while alive, one every 43 s of play. Client 9: 18, one every 64 s. This matches the reported rate.
- Each adds 44 to 70 degrees to the command's normal turn (median 58 and 59 degrees).
- Every one of these commands has a normal msec (4 to 8 ms). They sit at every position in a packet (0 to 5 of 6),
  after normal packet gaps (at most 50 ms), in seconds with normal server frames. So they are not about server or
  network timing [verified].
- The angles are the client's own. The server takes the angles from the command and cannot change them
  (`client.rs` `plan_move`, as `SV_ParseClientMove`, `sv_client.c:3341-3437`) [verified].

**Cause: not established.** The angles come from the client, so the jump is made on the client side of the network:
in the browser's mouse input, in the browser client's handling of it, or in how the two interact. Nothing yet tells
these apart, and no cause is attributed (D38). Hypotheses, each with the comparison that would test it:

| Hypothesis | Evidence for it | What would confirm or refute it |
|---|---|---|
| H1. The browser reports a false pointer-lock movement (a `movementX` of about half the window) | Reports by others of such values in Chromium and Firefox (sources below); half the window at the client's sensitivity fits about 60 degrees [inferred]; the client asks for pointer lock without `unadjustedMovement` | `browser-diag.js` logs a `movement spike` within a frame or two of each jump, on both servers; a browser without the issue shows no jumps |
| H2. The browser client turns one frame's movement into too large a turn (mouse handling, filtering or accumulation in the Emscripten build) | None yet | Jumps with no matching `movement spike` (the browser's own values are normal, the client's angle is not) |
| H3. Something in the session setup: two browsers on one machine, focus or pointer-lock changes | Both people played on one machine | Jumps at `pointer lock on/off` lines or focus changes; a one-browser session without jumps |
| H4. The server | Refuted for the angles: the server copies them from the command [verified] | (not needed) |

Same server, different browser (H1 against H2 and H3), and same browser, different server (the C reference: jumps
should appear there too if the cause is client-side) are the comparisons that count. The recording here has no
browser-side timing, so none of these can be checked from it.

### Forward displacement

**Not in the server's data [verified]:** with the dead and observer camera filtered out, no packet moved faster than
320 units/s, and every start-of-packet jump over 8 units was a respawn. Candidates, none confirmed:
- F1. A prediction correction on the client: the client drew itself somewhere the server then disagreed with. The
  client shows it only on screen (`cl_showerror 1` with `developer 1`: "prediction error" or "player teleported",
  `cl_pmove.c:210-222`, a notify line, not the console log), so it needs your eye or an offline replay of the
  client's prediction from the capture (not built: the capture has the commands and the server's states, and the
  movement port could replay them).
- F2. A rendering stall while moving: the next frame draws all the motion at once. None in this session (long
  commands came while standing); `browser-diag.js` logs `long frame` lines with exact times.
- F3. The view jump itself, felt as a lurch while running (if F-marks coincide with T-marks and yaw jumps).
A forward mark (F8, below) with no yaw jump, no long frame and no server-side position jump near it points to F1.

## Comparison sessions and diagnostic mode

These tools were added to measure the client side, at almost no cost to play:
- `e2e/s4r/browser-diag.js`: paste it into each browser's DevTools console. It only listens and changes nothing in
  the client or the page. It logs `[diag]` lines for pointer-lock movement over a quarter of the window, rAF gaps over
  40 ms, long tasks and pointer-lock changes, and your marks with the browser's exact time: F8 at a forward jump,
  F9 at a turning jump (D38). `play-browser.sh` keeps them in the browser's console log.
- `scripts/play-pt2.sh` options:
  - `SERVER=c`: the original image, with the same zBot profile and settings, no hibernation and the game log on.
  - `UNLAG=0|1`: lag compensation off or on.
  - `CAPTURE=1`: the capture proxy in front of either server. The capture holds both directions, with times.
  - The Rust server writes its move log live by default (`PLAY_MOVELOG`).
- `verify_capture --movelog`: decodes a capture into the same move-log fields, plus server-to-client datagram
  times, for either server.
- `movelog-report.py --browser <log>`: places each `[diag]` line on the server's clock. It matches each movement
  spike to the nearest view jump within 1 s, and each long frame to the nearest long command. For each mark it lists,
  apart, the yaw jumps, long commands and browser events from 3 s before to 0.5 s after it (checked on a synthetic
  log: a turn mark 0.36 s after the session's known 62-degree jump at 228.2 s finds it).

Checked: the C and Rust (`UNLAG=0`) comparison sessions were smoke-tested with a headless probe through the proxy.
- C: 8 bots split 4 and 4, hits logged, the capture decoded.
- Rust: the replay matched with 0 differing steps, and the live and replayed move logs were byte-identical.
- The `--browser` matching was checked on a synthetic `[diag]` line placed at a known jump.

The steps are in `docs/playtest-pt2.md`, "Movement anomaly: comparison sessions". Only if the spikes match the jumps
on both servers, and a browser without such spikes shows no jumps, would the cause be placed in the browser's input
(H1); a fix (asking for `unadjustedMovement`, where supported) would then belong to the browser client, outside this
repo's S4-R scope, and the decision is the owner's.

## Sources (read 2026-12-16)

- https://web.dev/articles/disable-mouse-acceleration (`unadjustedMovement`)
- https://groups.google.com/a/chromium.org/g/blink-dev/c/cQn7OwcMQ64 (the Blink intent for raw pointer-lock input)
- https://redirect.github.com/w3c/pointerlock/issues/36 (spec issue on large movement values)
- https://kiwix.lema.org/stackoverflow.com_en_all_2023-11/questions/47985847/javascript-mouseevent-movementx-and-movementy-large-spikes
- https://bugzilla.mozilla.org/show_bug.cgi?id=1085567, https://bugzilla.mozilla.org/show_bug.cgi?id=2055058
