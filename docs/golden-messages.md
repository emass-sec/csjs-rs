# Golden user messages (S0.5)

Status: **verified** (recorded from the real ReGameDLL through the spy, 2026-12-07; encoding read in the engine source).

These are the bytes the server's game library sends for the eight messages the S1 slice needs (`docs/interfaces.md:126-127`).
A Rust game library passes S1's message checks when it sends the same payloads in the same situations.

## How they were recorded

- Setup: the unmodified engine from the `csjs-public-server` image loads `crates/csrs-spy` with `-dll`. The spy loads the image's
  `/csjs/cs_server.so` (ReGameDLL, built from the fork's `game/cs16-client`, `server/Dockerfile:24-31`). There is no Metamod and no AMX
  Mod X: this is the minimal server.
- Session: `e2e/s05/run.sh` run 4 on `de_dust2`. Two headless clients join, one T and one CT, choose a class, buy a rifle, armor and
  ammo, then walk, jump, duck, shoot and reload. The session stays until three rounds have ended by time (`#Target_Saved`).
  Raw logs are kept in the gitignored `private/s05/session4/`.
- The spy records the arguments of each `pfnWrite*` call, in order, between `pfnMessageBegin` and `pfnMessageEnd`.
  `spy-report` (in the crate) converts them to the bytes the engine appends, following the rules below.
- Message ids depend on registration order. These are the ids this build assigns (user messages start at 60:
  `svc_lastmsg` is 59, `engine/common/protocol.h:82`, numbered in `sv_game.c:3498`).

## Wire encoding of the arguments (engine side)

| Write call | Bytes | Source |
|---|---|---|
| byte, char | 1 (the value cut to 8 bits) | `sv_game.c:2717-2742` |
| short, entity | 2, little-endian, cut to 16 bits | `sv_game.c:2744-2755`, `:2814-2830` |
| long | 4, little-endian | `sv_game.c:2757-2769` |
| angle | 1: `(int)(degrees * 256 / 360) & 255` | `sv_game.c:2771-2778` |
| coord | 2: `(int)(value * 8)`; `rint(value)` only with the "Big World Support" feature, which is **off** here (the server log lists only the step-lerp feature) | `net_buffer.c:441-447` |
| string | the bytes, then a NUL | `sv_game.c:2799-2812` |

Framing (also verified):
- Each message starts with its id, 8 bits (`net_buffer.c:463-489`).
- A message registered with size -1 (variable) then carries a 16-bit little-endian payload length. The engine reserves it in
  `pfnMessageBegin` (`sv_game.c:2571-2575`) and fills it in `pfnMessageEnd`. In this engine's own protocol the client reads a 16-bit
  word; only the GoldSrc protocol mode reads a single byte (`cl_parse.c:2333-2337`).
- A fixed-size message carries no length. The engine checks that the written size matches the registered one, and drops the message
  with an error when it does not (`sv_game.c`, `pfnMessageEnd`). No such error appears in this run's server log.
- The network buffer is a bit stream, so a payload is not necessarily byte-aligned inside a datagram. The byte lists below are the
  payload as the client's `READ_*` calls consume it.

Destinations: ONE = only the target player, ALL = every client, INIT = the signon data a client gets when it
connects. Times are server time in seconds since the map started.

## The eight messages

Field layouts are paraphrased from the game source (`game/cs16-client/3rdparty/ReGameDLL_CS/regamedll/dlls/`, fork commit `16f4dbc`);
registration and sizes are in `client.cpp:148-177`.

### ResetHUD (id 75, fixed size 0: no length on the wire; 12 recorded, 1 distinct payloads)

Fields: no fields. Sent to one player after each spawn (spawn sets a flag, `player.cpp:6704`; the message is sent at `:7587`). Source: `player.cpp`.

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 23.80 | ONE | 12 |  | `` |

### InitHUD (id 76, fixed size 0: no length on the wire; 2 recorded, 1 distinct payloads)

Fields: no fields. Sent right after ResetHUD, but only until the player's game HUD has been initialized once (`player.cpp:7590-7593`).

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 23.80 | ONE | 2 |  | `` |

### Health (id 66, fixed size 1: no length on the wire; 6 recorded, 2 distinct payloads)

Fields: One byte: the health the client shows (the game clamps it to the byte range before sending). Source: `player.cpp:2554`, `:3927`.

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 23.80 | ONE | 4 | byte 100 | `64` |
| 35.83 | ONE | 2 | byte 1 | `01` |

### CurWeapon (id 62, fixed size 3: no length on the wire; 131 recorded, 70 distinct payloads)

Fields: Three bytes: state (1 = the active weapon, 0 = not active; all three 0 means "no weapon"), weapon id, ammo in the clip (255 / -1 for weapons without a clip). The client also uses state 0 rows to refresh weapons it holds. Source: `weapons.cpp:1381-1383`, `player.cpp:1922-1926`.

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 31.36 | ONE | 7 | byte 0, byte 0, byte 0 | `00 00 00` |
| 31.36 | ONE | 4 | byte 0, byte 6, byte -1 | `00 06 ff` |
| 31.36 | ONE | 8 | byte 0, byte 29, byte -1 | `00 1d ff` |
| 31.36 | ONE | 3 | byte 1, byte 17, byte 20 | `01 11 14` |
| 35.83 | ONE | 1 | byte 0, byte 255, byte 255 | `00 ff ff` |
| 39.08 | ONE | 1 | byte 1, byte 16, byte 12 | `01 10 0c` |
| 43.76 | ONE | 3 | byte 0, byte 17, byte 20 | `00 11 14` |
| 43.76 | ONE | 3 | byte 1, byte 28, byte 30 | `01 1c 1e` |
| 49.41 | ONE | 4 | byte 0, byte 16, byte 12 | `00 10 0c` |
| 49.41 | ONE | 6 | byte 1, byte 22, byte 30 | `01 16 1e` |
| 56.51 | ONE | 1 | byte 1, byte 28, byte 29 | `01 1c 1d` |
| 56.59 | ONE | 1 | byte 1, byte 28, byte 28 | `01 1c 1c` |
| 56.71 | ONE | 1 | byte 1, byte 28, byte 27 | `01 1c 1b` |
| 56.83 | ONE | 1 | byte 1, byte 28, byte 26 | `01 1c 1a` |

(56 more distinct payloads not shown)

### WeaponList (id 74, variable size: 16-bit length before the payload; 29 recorded, 29 distinct payloads)

Fields: Sent once per weapon when a client connects (destination INIT, the signon buffer). A NUL-terminated class name, then eight bytes: primary ammo type, primary ammo maximum, secondary ammo type, secondary ammo maximum (-1 = none), HUD slot (0-based), position in the slot, weapon id, flags. Source: `player.cpp` (`SendWeaponList`, comments at `:3411-3418`).

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 1.00 | INIT | 1 | string "weapon_ak47", byte 2, byte 90, byte -1, byte -1, byte 0, byte 1, byte 28, byte 0 | `77 65 61 70 6f 6e 5f 61 6b 34 37 00 02 5a ff ff 00 01 1c 00` |
| 1.00 | INIT | 1 | string "weapon_aug", byte 4, byte 90, byte -1, byte -1, byte 0, byte 14, byte 8, byte 0 | `77 65 61 70 6f 6e 5f 61 75 67 00 04 5a ff ff 00 0e 08 00` |
| 1.00 | INIT | 1 | string "weapon_awp", byte 1, byte 30, byte -1, byte -1, byte 0, byte 2, byte 18, byte 0 | `77 65 61 70 6f 6e 5f 61 77 70 00 01 1e ff ff 00 02 12 00` |
| 1.00 | INIT | 1 | string "weapon_c4", byte 14, byte 1, byte -1, byte -1, byte 4, byte 3, byte 6, byte 24 | `77 65 61 70 6f 6e 5f 63 34 00 0e 01 ff ff 04 03 06 18` |
| 1.00 | INIT | 1 | string "weapon_deagle", byte 8, byte 35, byte -1, byte -1, byte 1, byte 1, byte 26, byte 0 | `77 65 61 70 6f 6e 5f 64 65 61 67 6c 65 00 08 23 ff ff 01 01 1a 00` |
| 1.00 | INIT | 1 | string "weapon_elite", byte 10, byte 120, byte -1, byte -1, byte 1, byte 5, byte 10, byte 0 | `77 65 61 70 6f 6e 5f 65 6c 69 74 65 00 0a 78 ff ff 01 05 0a 00` |
| 1.00 | INIT | 1 | string "weapon_famas", byte 4, byte 90, byte -1, byte -1, byte 0, byte 18, byte 15, byte 32 | `77 65 61 70 6f 6e 5f 66 61 6d 61 73 00 04 5a ff ff 00 12 0f 20` |
| 1.00 | INIT | 1 | string "weapon_fiveseven", byte 7, byte 100, byte -1, byte -1, byte 1, byte 6, byte 11, byte 0 | `77 65 61 70 6f 6e 5f 66 69 76 65 73 65 76 65 6e 00 07 64 ff ff 01 06 0b 00` |
| 1.00 | INIT | 1 | string "weapon_flashbang", byte 11, byte 2, byte -1, byte -1, byte 3, byte 2, byte 25, byte 24 | `77 65 61 70 6f 6e 5f 66 6c 61 73 68 62 61 6e 67 00 0b 02 ff ff 03 02 19 18` |
| 1.00 | INIT | 1 | string "weapon_g3sg1", byte 2, byte 90, byte -1, byte -1, byte 0, byte 3, byte 24, byte 0 | `77 65 61 70 6f 6e 5f 67 33 73 67 31 00 02 5a ff ff 00 03 18 00` |
| 1.00 | INIT | 1 | string "weapon_galil", byte 4, byte 90, byte -1, byte -1, byte 0, byte 17, byte 14, byte 32 | `77 65 61 70 6f 6e 5f 67 61 6c 69 6c 00 04 5a ff ff 00 11 0e 20` |
| 1.00 | INIT | 1 | string "weapon_glock18", byte 10, byte 120, byte -1, byte -1, byte 1, byte 2, byte 17, byte 0 | `77 65 61 70 6f 6e 5f 67 6c 6f 63 6b 31 38 00 0a 78 ff ff 01 02 11 00` |
| 1.00 | INIT | 1 | string "weapon_hegrenade", byte 12, byte 1, byte -1, byte -1, byte 3, byte 1, byte 4, byte 24 | `77 65 61 70 6f 6e 5f 68 65 67 72 65 6e 61 64 65 00 0c 01 ff ff 03 01 04 18` |
| 1.00 | INIT | 1 | string "weapon_knife", byte -1, byte -1, byte -1, byte -1, byte 2, byte 1, byte 29, byte 0 | `77 65 61 70 6f 6e 5f 6b 6e 69 66 65 00 ff ff ff ff 02 01 1d 00` |
| 1.00 | INIT | 1 | string "weapon_m249", byte 3, byte 200, byte -1, byte -1, byte 0, byte 4, byte 20, byte 0 | `77 65 61 70 6f 6e 5f 6d 32 34 39 00 03 c8 ff ff 00 04 14 00` |
| 1.00 | INIT | 1 | string "weapon_m3", byte 5, byte 32, byte -1, byte -1, byte 0, byte 5, byte 21, byte 32 | `77 65 61 70 6f 6e 5f 6d 33 00 05 20 ff ff 00 05 15 20` |
| 1.00 | INIT | 1 | string "weapon_m4a1", byte 4, byte 90, byte -1, byte -1, byte 0, byte 6, byte 22, byte 0 | `77 65 61 70 6f 6e 5f 6d 34 61 31 00 04 5a ff ff 00 06 16 00` |
| 1.00 | INIT | 1 | string "weapon_mac10", byte 6, byte 100, byte -1, byte -1, byte 0, byte 13, byte 7, byte 0 | `77 65 61 70 6f 6e 5f 6d 61 63 31 30 00 06 64 ff ff 00 0d 07 00` |
| 1.00 | INIT | 1 | string "weapon_mp5navy", byte 10, byte 120, byte -1, byte -1, byte 0, byte 7, byte 19, byte 0 | `77 65 61 70 6f 6e 5f 6d 70 35 6e 61 76 79 00 0a 78 ff ff 00 07 13 00` |
| 1.00 | INIT | 1 | string "weapon_p228", byte 9, byte 52, byte -1, byte -1, byte 1, byte 3, byte 1, byte 0 | `77 65 61 70 6f 6e 5f 70 32 32 38 00 09 34 ff ff 01 03 01 00` |
| 1.00 | INIT | 1 | string "weapon_p90", byte 7, byte 100, byte -1, byte -1, byte 0, byte 8, byte 30, byte 0 | `77 65 61 70 6f 6e 5f 70 39 30 00 07 64 ff ff 00 08 1e 00` |
| 1.00 | INIT | 1 | string "weapon_scout", byte 2, byte 90, byte -1, byte -1, byte 0, byte 9, byte 3, byte 0 | `77 65 61 70 6f 6e 5f 73 63 6f 75 74 00 02 5a ff ff 00 09 03 00` |
| 1.00 | INIT | 1 | string "weapon_sg550", byte 4, byte 90, byte -1, byte -1, byte 0, byte 16, byte 13, byte 0 | `77 65 61 70 6f 6e 5f 73 67 35 35 30 00 04 5a ff ff 00 10 0d 00` |
| 1.00 | INIT | 1 | string "weapon_sg552", byte 4, byte 90, byte -1, byte -1, byte 0, byte 10, byte 27, byte 0 | `77 65 61 70 6f 6e 5f 73 67 35 35 32 00 04 5a ff ff 00 0a 1b 00` |
| 1.00 | INIT | 1 | string "weapon_smokegrenade", byte 13, byte 1, byte -1, byte -1, byte 3, byte 3, byte 9, byte 24 | `77 65 61 70 6f 6e 5f 73 6d 6f 6b 65 67 72 65 6e 61 64 65 00 0d 01 ff ff 03 03 09 18` |
| 1.00 | INIT | 1 | string "weapon_tmp", byte 10, byte 120, byte -1, byte -1, byte 0, byte 11, byte 23, byte 0 | `77 65 61 70 6f 6e 5f 74 6d 70 00 0a 78 ff ff 00 0b 17 00` |
| 1.00 | INIT | 1 | string "weapon_ump45", byte 6, byte 100, byte -1, byte -1, byte 0, byte 15, byte 12, byte 0 | `77 65 61 70 6f 6e 5f 75 6d 70 34 35 00 06 64 ff ff 00 0f 0c 00` |
| 1.00 | INIT | 1 | string "weapon_usp", byte 6, byte 100, byte -1, byte -1, byte 1, byte 4, byte 16, byte 0 | `77 65 61 70 6f 6e 5f 75 73 70 00 06 64 ff ff 01 04 10 00` |
| 1.00 | INIT | 1 | string "weapon_xm1014", byte 5, byte 32, byte -1, byte -1, byte 0, byte 12, byte 5, byte 32 | `77 65 61 70 6f 6e 5f 78 6d 31 30 31 34 00 05 20 ff ff 00 0c 05 20` |

### SetFOV (id 91, fixed size 1: no length on the wire; 12 recorded, 2 distinct payloads)

Fields: One byte: field of view in degrees (0 means "use the default"). Source: `player.cpp`.

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 23.80 | ONE | 11 | byte 90 | `5a` |
| 35.83 | ONE | 1 | byte 0 | `00` |

### TeamInfo (id 82, variable size: 16-bit length before the payload; 22 recorded, 4 distinct payloads)

Fields: Player index byte, then the team name as a NUL-terminated string (seen in this run: `UNASSIGNED`, `TERRORIST`, `CT`). Source: `player.cpp`, `client.cpp`.

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 23.62 | ALL | 4 | byte 1, string "UNASSIGNED" | `01 55 4e 41 53 53 49 47 4e 45 44 00` |
| 28.09 | ALL | 3 | byte 2, string "UNASSIGNED" | `02 55 4e 41 53 53 49 47 4e 45 44 00` |
| 28.31 | ALL | 7 | byte 1, string "TERRORIST" | `01 54 45 52 52 4f 52 49 53 54 00` |
| 32.81 | ALL | 8 | byte 2, string "CT" | `02 43 54 00` |

### ScoreInfo (id 81, fixed size 9: no length on the wire; 24 recorded, 4 distinct payloads)

Fields: Player index byte, then four 16-bit little-endian values: frags, deaths, a class field the game always sends as 0, team number (1 = T, 2 = CT). Source: `player.cpp:4590-4598`.

| first t | dest | count | arguments | payload bytes |
|---:|---|---:|---|---|
| 23.62 | ALL | 5 | byte 1, short 0, short 0, short 0, short 0 | `01 00 00 00 00 00 00 00 00` |
| 28.09 | ALL | 4 | byte 2, short 0, short 0, short 0, short 0 | `02 00 00 00 00 00 00 00 00` |
| 31.36 | ALL | 7 | byte 1, short 0, short 0, short 0, short 1 | `01 00 00 00 00 00 00 01 00` |
| 35.83 | ALL | 8 | byte 2, short 0, short 0, short 0, short 2 | `02 00 00 00 00 00 00 02 00` |

## Observations

- **Health 1, SetFOV 0 and CurWeapon `00 ff ff` at 35.83 s** go to the CT, who joined after the round had started and is put into
  dead-observer mode until the "Game Commencing" restart respawns everyone. The same moment carries `#Spec_Mode2`, `Spectator` and
  `HideWeapon` (verified in the run's message log). These are ordinary values of the same messages, so a Rust game library needs no
  special case for them, only the same observer behaviour.
- **No `weapon_shieldgun` entry was sent in this run.** The source has a conditional extra WeaponList entry for the tactical shield
  (`player.cpp:3408-3418`, only in builds with ReGameDLL's fixes enabled, and only on that code path); all 29 entries seen here are
  the normal weapons, sent at 1.00 s into the signon data.
- **CurWeapon is the busiest** of the eight (131 messages, 70 distinct payloads): one message per shot, because the clip count changes.
- Only the eight slice messages are listed here. The spy recorded every message: 54 user-message names and two engine message types
  (`svc_temp_entity` 23 and `svc_roomtype` 37, `engine/common/protocol.h:45`, `:59`) in this run, all in `private/s05/session4/spy/messages.jsonl`.
