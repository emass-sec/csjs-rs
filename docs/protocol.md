# Network protocol (as implemented in this tree)

Date checked: 2026-11-28. Paths are relative to `~/code/csjs/game/engine/engine/` unless stated. Everything here is
**[verified]** by reading the source unless tagged. Descriptions are in my own words; see the cited lines for the code.

The browser client is this same engine compiled to wasm (`~/code/csjs/game/client/Dockerfile`), so this is the protocol
the unmodified client speaks. It is **Xash3D FWGS protocol 49**, not GoldSrc 48 (see the end of this file).

## Protocol version
- `PROTOCOL_VERSION` 49 (`common/protocol.h:19`). The server rejects any other value in `connect` and in the info query
  (`server/sv_client.c:342-344`, `:867-869`). `PROTOCOL_GOLDSRC_VERSION` 48 exists (`protocol.h:287`), but the server-side
  checks compare only against 49. The GoldSrc paths are used by the *client* when it joins a GoldSrc server [inferred
  from `client/cl_main.c:1707`].

## Packet types on the wire
Every datagram (UDP or one WebSocket message) starts with a 32-bit little-endian header word:
- `-1` (`NET_HEADER_OUTOFBANDPACKET`, `common/net_ws.h:46`): a connectionless text command (`getchallenge`, `connect`,
  `info`, ...).
- `-2` (`NET_HEADER_SPLITPACKET`): one piece of a datagram that was too big. Header `{net_id, sequence_number, u16 packet_id}`,
  packed (`common/net_ws.c:97-103`). The minimum split size is 508 bytes (`net_ws.c:56`) and the routeable maximum is 1400
  (`net_ws.c:55`). **UDP only**, see the WebSocket section.
- `-3` (`NET_HEADER_COMPRESSEDPACKET`): a compressed datagram (`net_ws.h:48`).
- Anything else: a **sequenced netchan packet**, with the header below.

## Netchan (reliable and unreliable channel), `common/net_chan.c`
Packet layout as written by `Netchan_TransmitBits` (`net_chan.c:1698-1760`):
1. Optional **64-bit cookie** (two 32-bit words), only if the connection negotiated `NETCHAN_USE_COOKIE`
   (`net_chan.c:1721-1725`). The receiver drops packets whose cookie does not match (`Netchan_Process`, around
   `net_chan.c:1852-1870`). This is a per-connection anti-spoof extension (`NET_EXT_NETCHAN_COOKIE`, `common/protocol.h:284`)
   that the client offers in `connect` and the server accepts (`server/sv_client.c:482`, `:492-496`). A Rust server must
   implement it or decline it, and must cope either way.
2. Word 1: outgoing sequence number. Bit 31 = "this packet carries reliable data". Bit 30 = "reliable data is in fragments".
3. Word 2: last sequence received from the peer. Bit 31 = the peer's reliable bit being acknowledged.
4. Client to server only: a 16-bit **qport** (`net_chan.c:1731-1734`), which the server checks (`net_chan.c:1880-1886`).
5. When bit 30 is set: per stream (`MAX_STREAMS` 2: normal and file, `common/netchan.h:30`, `:118-119`), a flag byte, then
   fragment id and offset and length (32-bit each in Xash mode, 16-bit `>>3` in GoldSrc mode, `net_chan.c:1737-1757`).
6. Reliable payload (if any), then the unreliable datagram payload.

**Reliability model** (classic Quake/GoldSrc style): one reliable message in flight at a time, retransmitted until the
peer acknowledges it by echoing the reliable bit; `reliable_sequence` flips 0/1 (`net_chan.c:1605`, `:1984`).
Reliable data that does not fit is split into **fragments** (`Netchan_CreateFragments`, `net_chan.c:734`). Fragmented reliable
data and file transfers are **LZSS-compressed** when the connection uses LZSS (`net_chan.c:679-692`, `:857`, `:1007`; decompress
at `:1181-1192`, `:1348-1361`). LZSS itself is in `common/common.c:182-` (header id `"LZSS"`, 4096-byte window, `LZSS_LOOKSHIFT` 4).
The server enables LZSS for every non-local client (`server/sv_client.c:490-491`). BZip2 compression exists in the code but
compressing with it is client-only (`#if !XASH_DEDICATED`, `net_chan.c:661-677`).

**Munging:** `COM_Munge2` obfuscation of the payload is only used when `NETCHAN_USE_MUNGE` is set, which the client sets for
GoldSrc servers (`client/cl_main.c:1707`). The Xash path does not munge [verified flags; inferred that the server never sets it,
because `sv_client.c:490-494` sets only LZSS and COOKIE].

## Connection handshake and sign-on
Connectionless phase (`server/sv_client.c`, dispatcher `SV_ConnectionlessPacket` at `:3205`):
1. Client -> `getchallenge`. Server -> `challenge <n> <0|1>` (`sv_client.c:158`; the second number asks for a bandwidth test).
2. Client -> `connect <protocol> <challenge> "<protinfo>" "<userinfo>"`. The server checks the protocol (49), the challenge,
   bans and slots, then sets up the netchan with flags LZSS and, if offered, COOKIE (`sv_client.c:446-496`), and replies
   `client_connect <protinfo>` (`sv_client.c:511`, `S2C_CONNECTION`, `common/protocol.h:356`).
   CSJS adds one extra connectionless command, `csjs_global_bans_reload` (`sv_client.c:3222`).

Netchan phase (client string commands in `clc_stringcmd`; table at `sv_client.c:3075-3098`):
3. Client -> `new` (`client/cl_main.c:1757`). Server `SV_New_f` -> `svc_serverdata` (`sv_client.c:1478-1533`), which contains:
   protocol, spawn count, **map CRC** (`:1495`), player slot, maxclients, max edicts, max models, map name, map message,
   background flag, game folder, engine feature flags, the 4 player hulls as mins and maxs (`:1506-1511`), **the delta
   descriptions** (`Delta_WriteDescriptionToClient`), full movevars, **user-message registrations** (`SV_SendUserReg`),
   and lightstyles. Then `fullserverinfo` via `svc_stufftext` and a full update for every spawned player.
4. The client checks the map CRC against its own copy of the BSP (`client/parse/cl_parse.c:947`) and sends `sendres`
   (`cl_parse.c:1037-1041`). The server sends the resource list (`svc_resourcelist`, `server/sv_custom.c:558`) and consistency
   requests.
5. Client -> `spawn <servercount> [crc]` (`cl_parse.c:1804-1806`). The server sends the signon buffer (baselines,
   `svc_spawnbaseline` built at `server/sv_init.c:511`), `svc_setview`, then `svc_signonnum 1`.
6. Client -> `begin` (`client/cl_main.c:426`). The client is now spawned and receives `svc_packetentities` or
   `svc_deltapacketentities` and `svc_clientdata` every frame.

## Message opcodes
- Server -> client `svc_*` 0-59 (`common/protocol.h:22-82`). User messages take ids above `svc_lastmsg` 59. There are at most
  197 user messages (`MAX_USER_MESSAGES`, `protocol.h:125`).
- Client -> server `clc_*` 0-10 (`protocol.h:85-96`): `clc_move` (user commands), `clc_stringcmd`, `clc_delta` (ack for
  delta compression), `clc_resourcelist`, `clc_fileconsistency`, `clc_voicedata`, cvar-query replies.

## Delta encoding, `common/net_encode.c`
- Field lists come from `delta.lst` (`net_encode.c:27`, loaded at `:853`). Built-in table names: `event_t`, `movevars_t`,
  `usercmd_t`, `clientdata_t`, `weapon_data_t`, `entity_state_t` (`net_encode.c:362-367`), plus `entity_state_player_t` and
  `custom_entity_state_t` named in `delta.lst` with game-DLL encoders (see interfaces.md section 5).
- The server **sends the delta descriptions to the client** during sign-on, so both sides use the server's table. This is good
  for a Rust server: a byte-compatible encoder only has to agree with the tables it sends itself, and the client adapts. The bit
  encoding of each field type (integer, float with multiplier, angle, string, timewindow) must still match `net_encode.c`.
- Entity updates are deltas against a baseline or a previous frame the client acknowledged (`clc_delta`).

## WebSocket transport versus UDP (CSJS-specific), `common/net_websocket.c` (307 lines)
- A libwebsockets listener on its own port (`EXPOSE 27016/tcp` in the server Dockerfile) accepts only the path `/ws`
  (`net_websocket.c:120-123`) and answers `GET /healthz` with 200 (`:206`). At most 64 peers (`:11`).
- **Framing: one binary WebSocket message carries exactly one engine datagram**, with no extra application header.
  Text frames and messages under 4 bytes close the connection (`net_websocket.c:165-170`). The browser side does the same,
  one `socket.send(packet)` per datagram (`~/code/csjs/game/client/src/client.ts:1048-1049`, `:1097-1100`).
  *Correction to an inherited claim:* the wasm study's "2-byte frame header" (31 B on WS versus 29 B on UDP) is the standard
  RFC 6455 WebSocket frame header, not a CSJS framing layer.
- WebSocket peers get a distinct address type `NA_WEBSOCKET`/`NA_WEBSOCKET6` (`net_websocket.c:129`), compared like IP
  addresses elsewhere (`net_ws.c:732-763`). Sends to such addresses go to the WebSocket queue and **bypass split packets**
  (`net_ws.c:1622-1628`), so WS datagrams can be up to `NET_MAX_FRAGMENT` (65535, `common/netchan.h:45`).
- Behind the local Nginx, the real client address comes from `X-Forwarded-For`, trusted only from loopback
  (`net_websocket.c:135-151`). There is a 60 s idle timer per peer (`:160`, `:183`), and 128 queued packets or 512 KiB per peer
  and globally (`:12-13`).
- The receive path is polled once per frame with no blocking (`NET_WebSocketPoll`, `:262-268`).

**Consequence for Rust** [inferred]: a Rust server only needs a WebSocket listener that maps one binary message to one
datagram and one connection to one peer address. UDP and split packets can come later or never, if only the browser client
matters.

## What a protocol-compatible Rust server needs (summary)
Out-of-band text commands; netchan with sequence and ack bits, qport, the optional cookie, fragments and LZSS; the sign-on
sequence above with the map CRC; delta encoding compatible with `net_encode.c` and the tables from `delta.lst`; svc and clc
opcode parsing; and user messages by name. Testing method (plan stage 2): capture real WebSocket traffic between the browser
client and the native server and replay it against the Rust crates.
