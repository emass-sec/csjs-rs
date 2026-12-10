# S3 results: protocol crates checked against real traffic

Status: **in progress** (started 2026-12-08, session 12, D18). Plan: `BUILD-PLAN.md`, stage S3.
Claim tags: **verified** (read in code, ran, measured), **inherited**, **inferred**.

## Approach (D18)

- **Oracle first.** The reference is traffic between the unmodified browser client and the **original ReGameDLL
  server**, recorded before any decoder exists. Every decoder is judged by re-encoding to the captured bytes.
- **Byte for byte.** Parse, then re-encode, then compare with the captured bytes. A decoder that only "looks plausible"
  does not pass.
- **Synthetic fixtures** in the tests: frames, packets and messages are built in the test from the format description.
  Captures are never test fixtures.
- **Private captures.** Under `private/s3/`, never committed. They can hold file-transfer bytes and peer addresses.

## Task 1: the capture proxy (`crates/csrs-capture`)

**Design** [verified, by tests]:
- A byte-transparent TCP proxy (std only, no new dependencies). Each connection gets one thread per direction.
  Bytes are forwarded unchanged first, then a copy goes to a passive RFC 6455 parser.
- The proxy never builds or edits a frame, so the capture cannot differ from what the two ends saw.
- The parser checks what this server's traffic must look like:
  - client frames masked, server frames not;
  - no RSV bits: the engine registers no WebSocket extension, so `permessage-deflate` is never negotiated
    (`engine/common/net_websocket.c:215-240`, no `extensions` in the context info);
  - fragments reassembled, with control frames allowed in between (the engine's receive path also reassembles,
    `net_websocket.c:163-169`).
  Anything else is recorded as an error, and the rest of that stream is kept as raw bytes.
- Capture file `CSRSCAP\0` version 1: records of kind, direction, connection, time in microseconds, and data
  (`src/format.rs`).
- `csrs-capture summary` classes each datagram by its first 32-bit word (`net_ws.h:46-48`): -1 out-of-band, -2 split,
  -3 compressed, otherwise netchan. It also lists the out-of-band commands. `dump` prints the first bytes of each
  record, for decoding by hand.

**Tests**: 12 (`tests/ws.rs` 9, `tests/format.rs` 2, `tests/proxy.rs` 1):
- every length form (7, 16 and 64 bits);
- a byte-at-a-time feed, and every two-piece split, give the same events as a whole feed;
- fragments with a ping in between;
- wrong masking for the side; RSV1; reserved opcodes; oversized lengths; plain HTTP (`/healthz`);
- file round trip and damaged files;
- a loopback run through the real proxy: bytes unchanged in both directions, both datagrams recorded in order.

**Harness**: `e2e/s3/capture.sh`. Two browsers (T and CT) play through the proxy on the original ReGameDLL. The
scenario covers the menus, buying, chat, knife, fire and reload, an HE grenade, two kills with round transitions, and
a level change. There is a per-browser memory cap and a watchdog on the VM's available memory.

**Session 13 changes** (after `cap1` ended in a VM restart, see "Captures" below):
- The watchdog also samples the Windows host's free commit and stops the browsers below 3000 MB. The run refuses
  to start below 10000 MB. Logs are `sync`ed each second.
- `csrs-capture summary|dump --prefix` reads a capture up to the first bad record, so a capture cut short by a
  crash is still usable.
- The reader rejects an all-zero record head. It used to parse as an empty Open record, and a lost page would have
  shown up as fake records. 13 tests.

## Captures (private, `private/s3/`, never committed)

| Run | What | Result |
|---|---|---|
| `cap1` | Full scenario, `SPY=1`, browsers capped at 4000 MB | **Cut short**: the WSL VM restarted about 2.5 min in, when the Windows host ran out of commit (`docs/headless-browser-memory.md`, session 13 addendum). 7,520 records readable with `--prefix`: about 140 s of both clients (join, menus, buying, chat, knife, firing, reload), 3,833 client datagrams and 4,412 server datagrams. No grenade, kills, round end or level change. Kept as a secondary reference. |
| `cap2` | Same scenario, host-commit watchdog on | **Complete, no VM restart.** Lowest host free commit 10,008 MB, lowest VM `MemAvailable` 3,735 MB; the watchdog never fired. 14,583 records. T: 344 s through the whole scenario, including the level change and a second sign-on. CT: 192 s, then kicked by the server's idle check, because T's script was stalled by the browser slowdown after firing (`mouse:1` took 46 s, `key:1` 80 s). The spy recorded 61 distinct user messages from ReGameDLL, including `Damage` (28), `DeathMsg` (CT killed T with the M4A1), `ClCorpse`, `TeamScore`, `SendAudio`, `TextMsg`, `RoundTime`, `ResetHUD`, `SayText` (all-chat and team chat) and `BarTime`, plus temp entities (`svc_temp_entity`, 15). The harness now sets `mp_autokick 0`. |

## First decodes by hand (the oracle)

From `cap2`, server to client, checked against `Netchan_TransmitBits` (`net_chan.c:1699-1760`) [verified]:
- **The netchan cookie is in use.** The browser client advertises `NET_EXT_NETCHAN_COOKIE` and the server accepts it
  (`sv_client.c:377-383`, `:482-507`). Every netchan packet starts with the 8-byte cookie, constant per connection.
  This is evidence for the plan's question "implement the cookie or decline it", which is the owner's
  decision. **Recommendation: implement it.** The unmodified client uses it today, and declining it would rely
  on the client's no-cookie path, which no capture has exercised (inferred).
- **Sequence numbers start at random values.** `Netchan_Setup` picks a random server outgoing sequence in
  1..2^27-1 (`net_chan.c:249-256`). A decoder cannot assume they start at 1.
- **Layout of one reliable, fragmented packet:**
  - 8 bytes of cookie;
  - `w1` = `0xc1ec3f3d`: bit 31 reliable, bit 30 fragments, then the sequence;
  - `w2` = `0x80000001`: the ack and the reliable-ack bit;
  - stream 0: byte 1, fragid `0x00010002` (buffer 1, 2 fragments), offset 0, length 10,928 bits;
  - stream 1: byte 0;
  - from byte 30, the fragment payload, which starts with `LZSS`.
- **LZSS streams in the capture:** 9 server packets (both connections) have an `LZSS` header at byte 30, where
  the first fragment payload starts when stream 0 has a fragment and stream 1 does not.

## Task 2b: LZSS (`crates/csrs-lzss`)

**Decision: own crate, not the `lzss` crate** [verified]:
- `lzss` 0.9.1 (MIT) uses the Okumura format: flag 1 means a literal, offsets are absolute positions in a
  space-filled ring, tokens are packed MSB first, and there is no header or terminator.
- The engine's format (`common.c:182-482`) has an `"LZSS"` header with the size, byte-aligned tokens, flag 1 for
  a match with a relative distance of 1-4096 and a length of 3-16, and a terminator token.
- Byte-exact re-encoding also needs the engine's exact match choice, which no general crate reproduces:
  - per-first-byte chains, newest first;
  - the first strictly longest match;
  - an early stop at 16;
  - giving up at `input - 16` bytes.

**Engine behaviours reproduced or noted:**
- The compressor's chain nodes are indexed by address modulo 4096. Positions are inserted in order, so the
  evicted node is always the one 4096 back, whatever the buffer's alignment. Distance 4096 is reachable;
  4097 is not (tested).
- The decompressor reads one byte past the end when a match token starts on the last input byte
  (`common.c:448-453`). The Rust decoder returns `Truncated` instead.
- Bytes after the terminator are ignored. `Decoded::end` reports where the terminator ended, so a re-encoder can
  tell.

**Tests:** 11, synthetic. They include two vectors worked out by hand, the terminator's flag position for every
fill of the command byte, tie-breaking (newest wins), longer-older-beats-newer, two-byte matches as literals, the
4096 window edge, give-up cases, round trips up to 20 kB, and every decoder error. **Not yet checked against the
captured streams.** That needs fragment reassembly (task 3), and it is the exit criterion "LZSS round-trips every
captured fragment".

## Task 2: the bit buffer (`crates/csrs-bitio`)

The engine's `sizebuf_t` reader and writer (`engine/common/net_buffer.c`, `net_buffer.h`), std only.

**The writer is byte-exact, including bits the engine never meant to send** [verified, in code and by test]:
- **Spill.** `MSG_WriteUBitLong` (`net_buffer.c:306-345`) clears the field's bits and then ORs the value in
  without masking it to the field width. A value wider than its field leaves ones in the following bits. Later
  writes clear their own bits, so only a spill past the last written bit survives, in the final byte.
  - The default signed form writes `0x80000000 + v` for a negative `v` (`net_buffer.c:352-373`), so every
    negative short spills.
  - The engine's own self-test vector (`net_buffer.c:858`) ends in `0x7a`. Its top three set bits are such a
    spill from `MSG_WriteShort(-0x3713)`, worked out by hand and reproduced by the test.
- **Pad bits.**
  - `MSG_Clear` (`net_buffer.h:60-64`) resets the position but does not zero the buffer.
  - `MSG_EndBitWriting` (`net_buffer.h:176-189`) pads by seeking.
  - So pad bits hold whatever was in the buffer before. `BitWriter::with_background` models a reused buffer.
- **Sign modes.**
  - The signed writers follow `iAlternateSign`.
  - `MSG_ReadChar/Short/Long` force the default form (`net_buffer.c:722-790`).
  - The alternate form is only switched on in the client's GoldSrc-protocol paths (`cl_main.c:863`,
    `cl_parse.c:1594`, `cl_parse_gs.c`). It is inert for this server's protocol 49 [verified by grep].

**Consequence for the decoders:** re-encoding byte for byte needs the bits a decoder does not interpret (spill and
pad), not only the values. The message crates must carry them through.

**Differences from the C, on purpose:**
- reads past the end return an error instead of 0 and a flag;
- the `ReadUBitLong(8)` "end of message" special case is not copied, so callers check `bits_left`.

**Tests**: 12 in `tests/bitio.rs`, synthetic only:
- the engine's self-test vector, written and read;
- bit order;
- unaligned round trips at every width;
- both sign forms;
- pad-by-seek;
- out-of-range spill;
- strings, angles, coords;
- overflow on write and read.

Clippy clean.

## Task 3: the netchan (`crates/csrs-netchan`), with `NET_EXT_NETCHAN_COOKIE` (D19)

Owner's decision D19 (2026-12-09):
- implement the cookie;
- support connections with and without it;
- keep the engine's negotiation, sequence arithmetic and bit serialization;
- separate the codec from the channel state;
- make randomness injectable;
- protocol 49 only.

**Layout:**
- `packet` (stateless): datagram class and the netchan header codec, `Netchan_Validate`, and cutting
  fragments out of a packet.
- `split`: `-2` datagrams, `NET_SendLong` and `NET_GetLong`.
- `cookie`: negotiation, both sides.
- `chan`: the stateful `netchan_t`.
- `random`: the engine's `COM_RandomLong` (`ran1`), behind a trait.
- `info`: `Q_atoi`, info strings, `COM_HexConvert`.

`csrs-bitio` gained `write_bits` (`MSG_WriteBits`, with its unmasked last byte), `read_bits`, `excise_bits`
(`MSG_ExciseBits`, which passes the engine's own self-test vectors), `seek`, `clear` and `into_data`.

**Cookie semantics, read in the source** [verified]:
- **The client generates the cookie** (`cl_main.c:1305-1315`): four `COM_RandomLong(0, 0xFFFF)`, packed
  big-endian. It sends the cookie as 16 hex digits in the `connect` protinfo, with `ext` 3 (SPLITSIZE | COOKIE).
- **The server** (`sv_client.c:377-391`, `:482-508`):
  - rejects a connection that advertises the cookie without a 16-character value;
  - parses the value with `COM_HexConvert`;
  - keeps `ext & 3`;
  - echoes `\ext\..\cheats\..\challenge\..\cookie\..`.
- **The client** ignores a reply whose echo is missing or different (`cl_main.c:2657-2688`).
- **Wire form:** every sequenced packet starts with the low dword, then the high dword, each little-endian
  (`net_chan.c:1719-1725`).
- **Receive:** with the cookie, packets under 16 bytes or with another cookie are dropped before anything else
  is read (`:1852-1871`), and the sequence window is off (`:1953`).
- **Lifecycle:** `Netchan_Setup` zeroes the cookie and `Netchan_SetCookie` sets it on each (re)connect
  (`:231-282`). A previous session's packets therefore fail the check.

**Engine quirks kept, with tests:**
- `COM_Nibble` returns the character `'0'` (0x30) for a non-hex digit. So a bad low digit ORs 0x30 into its
  byte, and a bad high digit vanishes in the truncation (`common.c:550-587`).
- `Netchan_AddBufferToList` never compares against the list head. A lower fragment id that arrives after a
  higher one lands behind it, and the buffer is reassembled out of order. The client engine reconnects on the
  gap it detects; the server does not (`net_chan.c:603-640`, `:789-815`). In practice the sender has one
  reliable fragment in flight, so the order holds.
- Sequences:
  - 32-bit unsigned, with the two flag bits masked off on receive;
  - the server starts at a random value in 1..2^27-1, the client at 1;
  - no wraparound handling. At 2^30 the unmasked outgoing value sets the "fragments" bit, and the receiver
    drops the packet as stale (sequence 0). The engine's comment accepts this (`net_chan.c:249-252`).
- Header reads past the end give 0 and processing goes on (`Netchan_Process` does not check for overflow).
- Short packets are padded to 16 bytes with `svc_nop`/`clc_nop` unless local. Never with the cookie, whose
  header alone is 16 bytes.
- The unreliable size check adds bytes to bits before shifting (`net_chan.c:1773`).
- The persistent `message` and `reliable_buf` are zeroed only at setup. Their old bits decide what spills into
  a datagram's last byte. They are modelled as zero-initialized buffers kept for the channel's life: no
  uninitialized memory.
- **Classification hazard (documented, not fixed):** receivers decide the packet class from the first dword.
  - `-1` means out-of-band on both sides; `-2` means split on the client.
  - With the cookie, that dword is the cookie's low half. A client cookie whose low 32 bits are `0xFFFFFFFF`
    (or `0xFFFFFFFE`, client side) would make the connection unusable. That is about 2 in 2^32 connections.
- **Split datagrams are never sent to WebSocket peers.** `NET_SendPacketEx` hands a WebSocket peer the whole
  datagram (`net_ws.c:1622-1628`); `NET_SendLong`'s split path is for UDP. The codec is implemented and tested,
  but no capture contains split datagrams.

**Left out on purpose:**
- rate and choke (`cleartime`, `Netchan_CanPacket`) and flow statistics: scheduling, not packet semantics;
- the file stream's file header (stream 1 is reassembled as raw bytes);
- bzip2 and munge (GoldSrc only).

**Tests** (synthetic, 21 in `csrs-netchan`, 4 more in `csrs-bitio`):
- the handshake end to end: generation, negotiation, the exact reply text, the echo check, wire bytes;
- rejection of missing, short and long cookies; extension masking; `Q_atoi`;
- the hex quirk;
- valid, invalid, missing, truncated and **previous-session** cookies, with no state change on a drop;
- qport;
- duplicates and out-of-order packets;
- the sequence window, without the cookie only;
- wraparound at 2^30 and at 2^32;
- the server's injected first sequence;
- padding;
- unaligned reliable and unreliable bits;
- resending a reliable message after a later packet is acknowledged without it;
- a 6000-byte buffer fragmented, LZSS-compressed, sent with acks and reassembled. The compressed bytes equal
  `csrs_lzss::compress`, and there is one fragment per 200-byte chunk;
- fragment reassembly in order, with a retransmitted fragment, and out of order (the head quirk);
- fragment header validation;
- the header codec;
- splits in any order, with duplicates, a restart on a new datagram and malformed ids;
- `ran1` against Park and Miller's check value (10000 steps from 1 give 1043618065).

**Checked against the captures** (`examples/verify_capture.rs`, counts only) [verified]:

| | `cap2` | `cap1` (prefix) |
|---|---:|---:|
| Sessions (connect/client_connect), all with the cookie | 3 | 2 |
| Reply rebuilt by `server_reply`, byte for byte | 3 of 3 | 2 of 2 |
| Netchan packets client to server, parsed, header re-encoded byte for byte, accepted | 5,943 of 5,943 | 3,072 of 3,072 |
| Netchan packets server to client, same | 8,587 of 8,587 | 4,412 of 4,412 |
| First sequence: client 1, server in 1..2^27 | 3 + 3 | 2 + 2 |
| Server LZSS buffers decompressed **and recompressed byte for byte** | 9 of 9 | 6 of 6 |
| Uncompressed buffers (both directions), for which LZSS would indeed not save bytes | 6 | 4 |
| Fragment buffers with equal chunks (but the last) | 15 | 10 |
| Split, compressed (`-3`) or pre-handshake packets | 0 | 0 |

**Observation, cause not found:** in both captures about 28 % of the client's packets follow a gap in its
sequence. The gaps are of 1 (1,149), 2 (507) and 3 (14) in `cap2`. Over TCP nothing is lost in transit, so the
client engine advances its sequence without the datagram reaching the socket. Checked and ruled out:
- the page's bridge refuses only when the socket is closed (`game/client/src/client.ts:1097-1101`);
- `NET_SendPacketEx` has no drop path for the browser.
The receivers treat these as ordinary losses, as the engine does, so it does not affect compatibility. Open.

**Exit criteria, status:**
- 100 % of packets parse in both directions: **done at the netchan layer** (headers, fragments,
  reassembly). Messages inside them: tasks 4-5.
- LZSS round-trips every captured fragment: **done** (15 compressed buffers in two captures).
- Re-encoding every message, `svc_packetentities` against a reference decode, fuzzing: not started.

## Task 4: delta encoding (`crates/csrs-delta`)

**Layout:**
- **Bit I/O** is `csrs-bitio`. Compression and the channel are `csrs-lzss` and `csrs-netchan`. Message dispatch
  belongs to `csrs-msg` (task 5).
- `layout`: the six structures as byte images in the engine's 32-bit memory layout, and the engine's per-struct
  field tables. A field's position in its table is its name index on the wire.
  - States are byte images, not Rust structs, because the engine reads a field at the width its **flag** names,
    not the member's width. For example, `entity_state_t.eflags` is a byte described as `DT_INTEGER`, so 3
    neighbouring bytes are read with it.
  - Sizes 52/72/160/476/88/340, equal to the C (`SIZES` in the oracle) and to `csrs-abi`'s `offset_of`
    layouts [verified].
- `script`, `table`: `delta.lst` read with the engine's tokenizer and grammar (`COM_ParseFile`, `Q_atoi`,
  `Q_atof`, `Delta_ParseTable`). Also the built-in `movevars_t` description, the `svc_deltatable` messages
  both ways, and the client's tables built from them.
- `num`, `field`: one field's compare, encode, read and copy, each with its own engine arithmetic
  (`net_encode.c:995-1454`).
- `codec`: the per-struct writers and readers with their framing bits, and `Delta_TestBaseline`
  (`net_encode.c:1532-2036`).
- `encoders`: ReGameDLL's `Entity_Encode`, `Player_Encode` and `Custom_Encode` (MIT, `client.cpp:4964-5123`),
  ported with their static state.
- `snapshot`: which state each update deltas from.
  - Client: the 64-frame ring, `svc_spawnbaseline`, baseline offsets, `CL_ValidateDeltaPacket`
    (`cl_parse.c`, `cl_frame.c`).
  - Server: `SV_FindBestBaseline` and the packet-entities and clientdata writers (`sv_frame.c`).

**Game data:** the server's `delta.lst` is read where the game keeps it, at run time only. The tests use
`tests/fixtures/synthetic-delta.lst`, written for this repository. It has every field type, signed and
unsigned fields, multipliers that are and aren't powers of two, post-multipliers, both time windows, strings,
and a deliberately glued `DT_SIGNED|DT_FLOAT`.

**Reference parity, two oracles:**

1. **The engine's own C** (`experiments/delta-oracle`) [verified, run]. A driver of ours is linked against the
   unmodified `net_encode.c`, `net_buffer.c` and `crtlib.c`, in an x87 and an SSE2 build.
   - With the real `delta.lst`, both emit the same 11,920 bits of `svc_deltatable`.
   - **7,631 random cases (real tables) and 7,613 (fixture) match the SSE2 build exactly**: every encoded and
     decoded byte, every bit count, every `Delta_TestBaseline` count. The cases cover all six structures,
     player, static and beam entities, removals, type changes, baseline offsets −64..63 and random encoder
     unset lists.
   - x87 differs in 159 and 575 encodes. These are float conversions out of range (D14), reported but not
     failed.

2. **The captures** (`examples/verify_capture.rs`, counts only) [verified, run]. *(Task 5 replaced this verifier
   and its searches with `crates/csrs-msg/examples/verify_capture.rs`, which reads every message in order. The
   numbers below are task 4's.)* The sign-on messages are located without a message parser:
   - The bits the server's `delta.lst` gives are searched for, bit by bit.
   - `svc_serverdata` must end exactly where they start; it supplies `maxclients`, `max_edicts` and the
     player slot.
   - `svc_spawnbaseline` is found by a validated search: a full parse with increasing entity numbers that
     re-encodes bit for bit.
   - Frames that follow reliable data in a packet are found the same way: a `svc_time` up to 2 s after the
     last one, then a full decode that re-encodes bit for bit. Each candidate runs on a copy of the client
     state.

| Strict (any difference fails) | `cap2` | `cap1` (prefix) |
|---|---:|---:|
| `svc_deltatable` runs found, bit for bit as the server's `delta.lst` gives them | 3 of 3 sessions | 2 of 2 |
| ... fields re-encoded bit for bit; client tables equal the server's | 720; 3 | 480; 2 |
| `svc_serverdata` parsed, ending where the tables start | 3 | 2 |
| `svc_deltamovevars` decoded and re-encoded bit for bit | 3 | 2 |
| ... **equal to the server's own movevars (spy) encoded from zeros** | 3 | 2 |
| `svc_spawnbaseline` found, decoded, re-encoded bit for bit (entities) | 3 (141) | 2 (94) |
| Usercmds in `clc_move`, decoded and re-encoded bit for bit | 64,945 | 33,029 |
| `svc_clientdata` with weapon data, decoded and re-encoded bit for bit (weapon updates) | 8,381 (8,501) | 4,290 (4,092) |
| `svc_packetentities` / `svc_deltapacketentities`, same (entity updates) | 9 / 8,372 (9,321) | 8 / 4,282 (5,117) |
| ... of them found after reliable data (validated search) | 282 | 168 |
| Mismatches | **none** | **none** |

Not decoded:
- 161 and 95 frames before the baselines arrived;
- 2 packets with reliable data where no frame was found (`cap2`);
- 2 unreliable packets not starting with `svc_time`, and 7 and 4 packets without a message.

| Measured (reported, not required) | `cap2` | `cap1` |
|---|---:|---:|
| Spy `PM_Move` commands found byte for byte among the decoded usercmds | 13,320 of 14,767 | 5,825 of 7,277 |
| ... of the rest: half of a decoded command over 50 ms, which the server runs in two (`sv_pmove.c:911-920`) | 954 | 1,244 |
| ... nearest decoded command differs only in `msec` / `lightlevel` (unexplained) | 404 / 89 | 200 / 8 |
| Usercmds re-encoded from the decoded **values**: same bits | 64,870 of 64,945 | 32,973 of 33,029 |
| Entities in two consecutive frames: our changed fields equal the server's | 36,564 | 17,539 |
| ... the server sent more fields (ours a strict subset; 7,875 of them `animtime`) | 7,919 | 3,943 |
| ... we would send a field the server did not | 0 | 0 |
| New entities: the server's baseline offset recomputed on the reconstructed frame agrees | 316 of 317 | 349 of 351 |
| Frames re-encoded from reconstructed values: same bits | 3,520 of 8,381 | 2,245 of 4,290 |

Reading of the measured rows:
- **The spy records the original server decoder's output**, as handed to the movement code. 13,320 and 5,825
  of those commands are byte-identical to commands decoded here.
  - 954 and 1,244 more are halves of a decoded command: the server splits commands over 50 ms after decoding
    (`sv_pmove.c:911-920`) [verified in code].
  - For 493 and 208, no counterpart was found. They may be commands the capture does not contain [inferred].
  - Each of those differs from its nearest decoded command in one field only (`msec` or `lightlevel`). A
    decoding error cannot be ruled out for them, but the strict re-encode rows make one unlikely.
- **Values do not always survive a round trip, and the protocol does not require it.**
  - The server compares raw float bits, so it sends changes smaller than a field's resolution. The client
    only ever sees the quantized values.
  - The time windows compare on an absolute 1/100 grid but encode relative to the frame time. That is the
    likely reason for the extra `animtime` fields [inferred].
  - Quantization with a multiplier that isn't a power of two is not idempotent. Example: ×3: 33.4 → 100 →
    33.333332 → 99 [verified, test].
  - The reconstructed state is therefore a correct *client* view, but a server cannot be replayed from it bit
    for bit. Byte parity holds for re-encoding what was sent (the strict rows).
- In the field-set comparison, our encoder never sends a field the server didn't (0 cases). The baseline
  choice agrees in 665 of 668 new entities, computed on quantized inputs.

**Engine behaviour: protocol, kept accident, possible defect.** "Protocol" means the peer depends on it.
"Kept" means it is reproduced for byte parity and could change without breaking the unmodified client.

| Behaviour | Where | Class | Test |
|---|---|---|---|
| Fields are read and written at the width the flag names, not the member's | `net_encode.c:1023-1142`, `:1198-1280` | protocol (layout of the wire) | oracle |
| Field order, bit widths, `bits − 1` in 5 bits, the multiplier only when `!Q_equal(m, 1.0)` | `:582-656` | protocol | `deltatable_round_trip...`, oracle |
| Integers compare after multiplier and clamp; floats and angles compare raw bits (+0 ≠ −0; sub-resolution changes are sent) | `:1023-1142` | kept: decides which fields are sent, the client accepts either | `float_compare_is_bitwise...` |
| Unsigned fields clamp only from above; a negative value reaches `MSG_WriteUBitLong` whole and spills into the next bits until they are written | `:995-1015`, `net_buffer.c:306-343` | kept accident (only pad bits can differ) | `integer_clamping_and_unsigned_spill` |
| A signed integer field with a multiplier is converted through an **unsigned** integer: a negative value is sent as 0 (compare sees a change), and the reader turns negative raw values into large positive ones. Applies to `weapon_data_t.iuser1` (×128) in the cstrike `delta.lst`; whether CS ever puts a negative value there is not checked | `:1198-1280`, `:1351-1443` | **possible defect**, kept | `multipliers_quantize...`, oracle |
| Out-of-range float conversions follow SSE2 `cvttss2si` (`i32::MIN`), written out explicitly rather than with Rust's saturating `as`; x87 differs | `num.rs`; D14 | kept, numeric baseline | `num` tests, oracle x87 diagnostics |
| Post-multiplier applied on read only | `:1351-1443` | protocol (the client's view) | `multipliers_quantize...` |
| `MSG_ReadString` turns `%` into `.` and stops after 4095 bytes; `Q_strncpy` leaves bytes after the terminator | `net_buffer.c:802-830`, `crtlib.h:234` | protocol (client safety measure); trailing bytes harmless | `strings_and_angles` |
| A field without a type flag is never sent nor copied; `DT_SIGNED|DT_FLOAT` without spaces is one unknown token, so the field has no flags | `:1023-1142`, `:1302-1350`, `crtlib.c:708-850` | kept parser accident | `fixture_parses_like_the_engine` |
| `//` starts a comment only where a token would start (`a//b` is one token) | `crtlib.c:708-850` | kept | `script` tests |
| A bit count outside 1..32 | `:660-797` | **deviation**: refused (`BadBits`). The engine would send `bits − 1` unmasked in 5 bits and the client would read another width. No such field in the real file | `malformed_delta_lst` |
| More fields than the struct has | `:798-830` (only an `Assert`) | **deviation**: refused (`TooManyFields`); the engine writes past its allocation | `malformed_delta_lst` |
| `usercmd` and `movevars`/`event` readers start from `*to = *from`; `clientdata` and `weapon_data` readers do not | `:1532-2036` | protocol detail | `framing...`, oracle |
| `COM_NormalizeAngles` after a usercmd read: one ±360 correction | `:1555-1575` | protocol (server's view) | `usercmd_angles_are_normalized_once` |
| Weapon slots the server does not list keep the frame slot's contents from 64 frames earlier, not the delta frame's | `cl_parse.c:1170-1205` | **possible defect**, kept; inferred, a capture cannot show client memory | `unlisted_weapons_keep...` |
| The client reads at most 64 weapons and then no end bit; the server always writes one | `cl_parse.c:1193-1205`, `sv_frame.c:578-595` | latent defect (CS has fewer weapons), kept | – |
| ReGameDLL's `Player_Encode` uses the indices `Entity_Encode` found in the *entity* table, all zero until that ran. Harmless with the cstrike tables: `origin` is at 2, 5, 6 in both | `client.cpp:5012-5056` | game-library accident, kept | `regame_player_encode...`, `real_delta_lst_has_origin...` |
| `Custom_Encode` compares `animtime` by whole seconds | `client.cpp:5072-5115` | game-library behaviour, kept | `regame_custom_encode` |
| With no current player (baselines at map load) entity 0 counts as the local player in `Entity_Encode` | `client.cpp:4953-5010` | game-library accident, kept | `regame_entity_encode` |
| `SV_FindBestBaseline`: up to 62 earlier entities of the same type, only a strictly lower `Delta_TestBaseline` count wins (ties go to the nearest), the estimate omits the offset and type bits | `sv_frame.c:179-230`, `net_encode.c:1144-1197` | kept encoder choice | `find_best_baseline...`, oracle `TESTBL` |
| Pad bits of a message's last byte hold leftovers of writes the server sought back over (unchanged weapons, entities) | `net_encode.c` seek-backs | kept; cannot be reproduced from a parse, only by encoding like the server | `unlisted_weapons...` (masked comparison) |

**Tests:** 29 in the crate.
- 4 unit tests (`num`, `script`).
- 21 synthetic tests: layouts against `csrs-abi`; parsing and malformed `delta.lst`; `svc_deltatable` round trip
  and malformed tables; clamping, spill, quantization thresholds, multipliers and post-multipliers, ±0,
  untyped fields, time windows, strings and angles; framing of unchanged structures; usercmd normalization;
  entity framing, removal and bad numbers; `Delta_TestBaseline`; the three ReGameDLL encoders; baselines and
  two frames through server and client with a removal, a new entity on a baseline offset and a refused delta;
  the cheapest-baseline search; stale weapon slots; truncated input and uninitialized tables.
- 4 oracle tests, skipped when the oracle is not built or the real file is not mounted (one checks the `origin`
  indices of the real tables).

**Sequence gaps (task 3 observation), checked in passing only:**
- In `clc_move`, `newcmds` equals the sequence gap + 1 in 5,701 of 5,704 packets (`cap2`) and 2,929 of 2,931
  (`cap1`).
- That fits `CL_WritePacket` advancing `outgoing_sequence` for held-back commands without sending
  (`cl_main.c:940-950`, `:1036-1039`) [inferred]. Not investigated further, as asked.
- The observation stays open and is not treated as a defect. It does not affect validation: every `clc_move`
  chains from the null command.

**Exit criteria, status (task 4):** delta definitions are parsed from the runtime game data; field order,
widths, signedness, quantization, scaling and rounding match the engine's C exactly. Baseline selection and
the reconstruction of entity, player, weapon and movement state are validated against both oracles. Every
captured delta-encoded payload in the walked messages re-encodes bit for bit. Not done here: the other
messages and events (done in task 5) and fuzzing (task 7).

## Task 5: messages (`crates/csrs-msg`)

**Layout** [verified, by tests and captures]:
- `client::ClientState` reads server messages **in order**, as `CL_ParseServerMessage` does
  (`engine/client/parse/cl_parse.c:2611-2753`): while 8 bits or more are left, a command byte, then its body.
  `server::ServerState` does the same for client messages, as `SV_ExecuteClientMessage` does
  (`engine/server/sv_client.c:3674-3752`).
- `svc` and `clc` hold one type per message, with a writer that gives the bits back. `user` is the user-message
  registry. Delta-coded bodies use `csrs-delta`'s readers and writers.
- Each message comes back with its bit range (`Located`). Reading stops at the first command the receiver would
  refuse, with a `Failed` naming the command byte, the bit where it started and why:
  - `Truncated`: the body runs past the end;
  - `Bad`: `svc_bad`, `clc_bad` or an unknown `clc` id;
  - `UnregisteredUserMessage`: an id above 59 that no `svc_usermessage` registered. Ids 27-29, 54 and 55 count
    too, because the engine treats them as user messages (`cl_parse.c:2304`, `:2316`);
  - `NoContext`: for example a frame before `svc_serverdata`;
  - `Rejected`: the engine's own `Host_Error` or dropped client, such as protocol ≠ 49 or 63 commands;
  - `Delta`: an error from the delta codec.

  Nothing is skipped. User-message and temp-entity bodies are kept as bytes. They are length-delimited on the wire
  (a registered size, a size word, or the size word the engine adds to `svc_temp_entity`: `sv_game.c:2539-2541`,
  `:2571-2576`). Their content is the game library's or the client DLL's business, not the engine's.

**Context, and where each part comes from** [verified in code]:

| Context | Source | Used by |
|---|---|---|
| Client delta tables | `svc_deltatable`. One sent after the tables were finalized starts a new set (`net_encode.c:617-660`); `svc_deltamovevars` and `svc_spawnbaseline` finalize (`cl_parse.c:240`, `:1225`) | every delta-coded body |
| `maxclients`, `max_edicts` | `svc_serverdata`, which also resets the frame state (`CL_ClearState`) | entity tables (player or not), the frame ring, `svc_voicedata` |
| Frames, baselines, statics | `csrs_delta::snapshot::Client` | `svc_clientdata`, packet entities, `svc_spawnstatic` offsets (`net_encode.c:1981-1984`) |
| Time base | the last `svc_time` | clientdata and entity deltas |
| Spectator | `svc_hltv` `HLTV_ACTIVE` | `svc_clientdata` has no body then |
| User messages | `svc_usermessage` (`CL_LinkUserMessage`, `cl_game.c:956-990`) | ids 60 and up, size |
| Server tables | the server's `delta.lst` | `clc_move` |
| Resource flags | `svc_resourcelist`: `rguc_reserved` is sent when not zero; the consistency list names exactly the `RES_CHECKFILE` resources (`sv_custom.c:243-279`) | the layout of `clc_fileconsistency` (`sv_custom.c:95-130`) |

**Kept separate:**
- **The netchan.** Nothing in `csrs-msg` reads packet headers or keeps sequence numbers. The caller passes one
  message's bits (the packet's message, then each reassembled fragment buffer, in `CL_ReadNetMessage`'s order) and
  the incoming sequence, which names the frame slot. Reliable and unreliable data share one message with no marker
  between them, so the reader needs no split.
- **Wire state and game state (for S4).** Messages keep wire values: 16-bit angles, coordinates as sent, delta
  fields as raw bits.
  - The client's reconstructed, quantized state is `snapshot::Client`. `ClientState::movevars` is the movevars as
    decoded, without the client's own `wateralpha` and `features` adjustments, which change no layout.
  - The server's authoritative, full-precision state never appears on the wire. As task 4 measured, values do not
    survive a round trip (3,520 of 8,381 frames re-encode to the same bits from reconstructed values).
  - So the S4 server must keep its own full-precision state and quantize only when encoding.

**Replaced: task 4's searches.** The bit search for the delta tables, the backward search for `svc_serverdata`, the
validated search for `svc_spawnbaseline` and the frame search after reliable data are gone, and
`crates/csrs-delta/examples/verify_capture.rs` with them. `crates/csrs-msg/examples/verify_capture.rs` reads every
message of both directions in order. It keeps task 4's measured comparisons and the spy comparison.

**Checked against the captures** (counts only) [verified, run]:

| Strict (any difference fails) | `cap2` | `cap1` (prefix) |
|---|---:|---:|
| Sessions | 3 | 2 |
| Server messages read in order to the end: reliable / unreliable / reassembled fragment buffers | 285 / 8,269 / 12 | 169 / 4,221 / 8 |
| ... with more than one command | 283 / 8,099 / 9 | 168 / 4,122 / 6 |
| ... reliable messages that also carry a frame (reliable, then unreliable data) | 282 | 168 |
| **Server commands read and re-encoded bit for bit** | **28,028** | **14,913** |
| ... user messages among them (57 names) | 1,684 | 1,220 |
| Client messages read in order to the end (netchan messages + reassembled fragment buffers; *corrected in task 6*, see below) | 5,934 + 3 | 3,066 + 2 |
| ... reliable `clc_stringcmd` followed by an unreliable `clc_move` in one message | 30 | 24 |
| **Client commands read and re-encoded bit for bit** (`clc_move` / `clc_delta` / `clc_stringcmd` / `clc_fileconsistency`; *corrected in task 6*) | **11,465** (5,704 / 5,704 / 54 / 3) | **5,900** (2,931 / 2,931 / 36 / 2) |
| Client tables built from `svc_deltatable` equal the server's `delta.lst` tables | 3 | 2 |
| Bits left unread after `svc_disconnect` (the client stops) | 1 message | 0 |
| Failures: unknown, unsupported, truncated or refused commands | **none** | **none** |

Server commands in `cap2`:

| Commands | Count |
|---|---:|
| `svc_time`, `svc_clientdata` | 8,381 each |
| `svc_deltapacketentities` / `svc_packetentities` | 8,372 / 9 |
| user messages | 1,684 |
| `svc_deltatable` | 720 |
| `svc_usermessage` | 252 |
| `svc_sound` | 65 |
| `svc_lightstyle` | 42 |
| `svc_temp_entity` | 20 |
| `svc_setangle` | 18 |
| `svc_setview` | 17 |
| `svc_roomtype` | 12 |
| `svc_updateuserinfo` | 9 |
| `svc_event_reliable` | 8 |
| `svc_deltamovevars`, `svc_print` | 7 each |
| `svc_stufftext` | 5 |
| `svc_serverdata`, `svc_resourcelist`, `svc_resourcerequest`, `svc_signonnum`, `svc_spawnbaseline`, `svc_voiceinit` | 3 each |
| `svc_disconnect` | 1 |

The other kinds (among them `svc_event`, `svc_pings`, `svc_spawnstatic`, `svc_particle`, and on the client side
`clc_nop`, `clc_voicedata`) do not occur in either capture. The synthetic tests cover them. *(Corrected in task 6: `clc_fileconsistency`
does occur, in the client's fragment buffers, which task 5's verifier reassembled but did not read.)*
Why weapon fire reached the clients as no `svc_event` was not looked into.

| Measured (reported, not required) | `cap2` | `cap1` |
|---|---:|---:|
| `clc_move` checksum recomputed the server's way (`CRC32_BlockSequence` over the packet bytes after the checksum byte, keyed by the incoming sequence, `sv_client.c:3349-3385`) matches | 5,704 of 5,704 | 2,931 of 2,931 |
| ... moves that start on a byte boundary of the packet | all | all |
| First `svc_deltamovevars` equals the server's movevars (spy) encoded from zeros | 3 of 3 | 2 of 2 |
| Baseline choice, field sets, value re-encodes of frames and usercmds | as task 4 | as task 4 |

**The command comparison, rerun as asked** [verified, run]. The spy records the commands the server's movement code
received; a command found means a byte-identical decoded command.

| Spy `PM_Move` commands | `cap2` | `cap1` |
|---|---:|---:|
| Found byte for byte among the decoded new commands | 13,320 of 14,767 | 5,825 of 7,277 |
| ... of the rest: half of a decoded command over 50 ms | 954 | 1,244 |
| ... **a quarter or smaller piece of a decoded command over 101 ms** | **484** | **200** |
| ... equal to a decoded backup command | 1 | 0 |
| ... nearest decoded command differs only in `lightlevel` (unexplained) | 8 | 8 |

Reading:
- **Full parsing adds no commands.** Every client message in both captures holds only `clc_delta`, `clc_move` and
  `clc_stringcmd`, so task 4's walker had already decoded every command. The found count is unchanged.
  *(Corrected in task 6: the client's fragment buffers also hold `clc_fileconsistency`, one per sign-on, but no
  `clc_move`, so the conclusion stands.)*
- **The ~700 are explained by the server, not by parsing.** `SV_RunCmd` splits a command over 50 ms by calling
  itself on each half (`sv_pmove.c:911-920`), so a command over 101 ms is halved again: 200 ms runs as four 50 ms
  pieces. Task 4's check looked one level deep. With the halving followed to the end, 484 and 200 of the 493 and
  208 match a decoded command in every byte but `msec` (and `impulse`, which the second half clears).
  - The match is verified. That each one *is* such a piece is inferred: it was not checked that all of a
    command's pieces appear in order.
  - Task 4's "nearest field" labels (`msec` 404 / 200, `lightlevel` 89 / 8) were a heuristic. Most of its
    `lightlevel` cases were deeper pieces too.
- One spy command (`cap2`) equals a decoded backup command. The 8 + 8 that differ only in `lightlevel` stay
  unexplained and were not investigated further, as asked.

**Engine behaviour: protocol, kept, possible defect** (same classes as task 4; legacy defects are listed apart
from what the protocol requires):

| Behaviour | Where | Class | Test |
|---|---|---|---|
| Commands follow each other with no length; each body's layout comes from the command and its context (above) | `cl_parse.c:2611-2753`, `sv_client.c:3674-3752` | protocol | captures; `a_sign_on_and_a_frame_parse_in_order` |
| Reliable and unreliable data share one message with no marker | netchan | protocol | captures (282 / 168, 30 / 24) |
| Fewer than 8 bits left ends the message; pad bits are not data | `cl_parse.c:2630`, `sv_client.c:3709` | protocol | all |
| `svc_temp_entity` has a word size in protocol 49 (the engine adds it), so its length does not depend on the `TE_` type | `sv_game.c:2539-2576`, `cl_tent.c:1855-1871` | protocol | `every_plain_message_round_trips` |
| `svc_usermessage` sends a word size, 65535 meaning variable; a variable body has a word size | `sv_game.c:3446-3451`, `cl_parse.c:1387-1423`, `:2330-2338` | protocol | sign-on test |
| `ScreenShake` and `ScreenFade` are read by the engine as 6 and 10 bytes, whatever size was registered | `cl_parse.c:2319-2328` | protocol (client) | sign-on test |
| `svc_disconnect` stops the client's parse | `cl_parse.c:2647-2650` | protocol | `disconnect_stops_the_client`; `cap2` (1) |
| `svc_clientdata` has no body for a spectator | `cl_parse.c:1164-1169` | protocol | `a_spectator_clientdata_has_no_body` |
| The server stops at a second `clc_move` in one message | `sv_client.c:3722` | protocol (anti-cheat) | `the_server_stops_at_a_second_move...` |
| `clc_fileconsistency` replies are laid out by the server's own resource flags | `sv_custom.c:95-130` | protocol | `client_messages_round_trip` |
| A string of 4,095 bytes leaves its NUL unread, and the NUL is then read as the next command | `net_buffer.c:802-823` | kept (client safety) | `a_string_of_4095_bytes...` |
| A user message of 2,048 bytes or more is not read, and its bytes become commands. The server allows exactly 2,048 | `cl_parse.c:2340`; `sv_game.c:3473-3480`, `:2672-2684` | **possible defect** (latent), kept | `an_oversized_user_message_is_not_read` |
| `svc_voicedata`: the client stops after the player byte when `player + 1 > maxclients`, and after the size when it is over 8,192 | `cl_parse.c:1951`, `:1971` | **possible defect** (needs a bad server), kept | `voicedata_for_a_player_out_of_range...` |
| ... a negative size compares as unsigned in `Q_min` and reads 8,192 bytes | `cl_parse.c:1978`, `xash3d_mathlib.h:82` | **possible defect**, kept | – |
| `clc_fileconsistency`: an index the server cannot place ends the list, and the rest is read as commands | `sv_custom.c:95-106` | **possible defect**, kept | `a_consistency_reply_for_an_unchecked...` |
| `clc_resourcelist`: a resource with a bad type or size ends the list the same way | `sv_client.c:3494-3499` | **possible defect**, kept | – |
| `clc_voicedata`: a size that is negative or over 4,096 reads no bytes | `sv_client.c:3613-3620` | **possible defect**, kept | – |
| The `clc_move` checksum is computed by the client over its own buffer and by the server over the packet's bytes at the move's byte offset. They agree only if the move starts on a byte boundary in both | `cl_main.c:971-1002`, `sv_client.c:3349-3385` | **latent defect** [inferred]: never occurred (all moves aligned) | captures (measured) |
| The consistency list's `Host_Error` when it walks past the client's resources | `cl_parse.c:1816-1888` | not modelled (cannot change a layout) | – |

**Deviations:** none new. Reading stops at the first refusal, where the engine raises a `Host_Error` or drops the
client.

**Tests:** 13 synthetic in the crate:
- a whole sign-on and a frame in one buffer, with the context they build (tables, movevars, registrations,
  baselines, frame state);
- every plain message kind round-tripped;
- unknown, bad, truncated, out-of-context and refused commands reported at the right bit;
- `svc_disconnect`; the `svc_voicedata` and oversized user-message quirks; a 4,095-byte string; a spectator's
  clientdata; a second sign-on restarting the tables;
- client messages round-tripped, including consistency replies laid out from a resource list; the second-move
  stop, unknown `clc` ids, too many commands and missing context; an unplaced consistency index;
- the checksum's CRC-32 (the standard check value) and its sequence salt.

Workspace: 201 passed, 1 ignored.

**Exit criteria, status (S3):**
- 100 % of packets parse in both directions: **done for both captures, down to the messages.**
- Re-encoding every parsed message reproduces the captured bits: **done**, except the pad bits after a message's
  last command, which hold the server's seek-back leftovers (task 4).
- `svc_packetentities` against a reference decode: the codec matches the engine's C (task 4), and every captured
  frame decodes and re-encodes.
- Fuzzing: task 7.

## Task 6: the sign-on (`crates/csrs-signon`)

**Layout** [verified, by tests and captures]:
- `client::Client`: the client's states (`cls.state`, `cls.signon`). Input: the server's connectionless replies, the
  sign-on events in its messages (`SignonEvent::from_svc` on `csrs-msg`'s `Svc`), and the resend timer. Output
  (`Out`): what the client engine sends next.
- `server`:
  - `admit` runs the checks of `SV_ConnectClient` in the engine's order;
  - `on_oob` answers the handshake datagrams;
  - `Slot` is one client slot (`cs_*`), moved by the client's string commands, by level changes and by drops;
  - `Shape` says what each sign-on reply holds, in order.
- `oob`: the handshake datagrams, read as the receiving engine reads them (one line, `%` read as `.`, tokenized
  like a console command), and written as the sending engine formats them. Anything not typed is kept whole as
  `Other`.
- `map_crc`: `CRC32_MapFile`, from `experiments/bsp-map-crc`, now with its handling of damaged headers.
- `cmd`: the engine's tokenizer and command-buffer line splitting.

**Kept apart from the transport and the engine.** The machines take typed messages and return typed answers. They
open no sockets, keep no clock and hold no game state. The caller supplies what only the engine knows:
- the challenge for an address (a salted MD5, `sv_client.c:75-147`);
- the spawn count;
- whether the client has the map and its resources.

It also builds the replies the machines name, with `csrs-msg`'s writers, and sets up the netchan when told to. The
crate depends only on `csrs-msg` (the `Svc` type) and `csrs-netchan` (cookie negotiation, `Q_atoi`, info strings,
`COM_RandomLong`). Both synthetic and capture tests run the two machines against each other with no transport.

**The sequence, protocol 49** [verified in code, and in both captures]:

| Step | Client | Server |
|---|---|---|
| 1 | `getchallenge steam\n`, at once on `connect`, again every 6 s, at most 5 times (`cl_main.c:1362-1368`, `:1377-1500`) | `challenge <n> 1`. The challenge is an MD5 of the address, a salt and the time window; the current and previous windows are accepted. The `1` asks for a bandwidth test when the test data is loaded (`sv_client.c:75-159`, `:3277`) |
| 2 | `bandwidth 49 1400 <n>\n`. On a wrong size, the next of 1400, 1200, 1000, 800, 508 every 2 s (`:1331-1360`) | `testpacket\0`, a CRC, then the first bytes of `gfx.wad` up to the asked size. The CRC is CRC-32 **without** the initial and final inversion (`sv_init.c:855-915`, `sv_client.c:861-905`). Sizes of 508 or less, or over 1400, get `challenge <n> 0` instead |
| 3 | On a pass (right size, CRC checks), `connect 49 <n> "<protinfo>" "<userinfo>"\n` at the next frame. Protinfo: `\d\v\b\o\a\uuid`, then `\qport\..\ext\3\cookie\<16 hex>`. The cookie is four `COM_RandomLong(0, 0xffff)` draws (`:1238-1328`) | Checks in order: protocol, address, challenge, protinfo, user agent, cookie, userinfo, HLTV, password, slot. Then `client_connect \ext\3\cheats\0\challenge\<n>\cookie\<echo>` (`sv_client.c:321-536`). A refusal is `errormsg`, `print`, `disconnect` (`:211-224`) |
| 4 | Checks the challenge and cookie echoes, sets up the netchan with the cookie, sends `new` (`cl_main.c:2602-2700`, `:1740-1775`) | `cs_connected`. `new` gets one fragmented buffer: build banner, `svc_serverdata`, delta tables, movevars, user-message registrations, light styles, `fullserverinfo`, player infos (`sv_client.c:1478-1609`) |
| 5 | Checks protocol, slot, `maxclients` and the **map CRC** against its own BSP. Sends `sendres <spawncount>\n` (`cl_parse.c:844-1049`) | The resource request with the spawn count, then the resource list with the consistency list (`sv_custom.c:544-560`). Only once per connection (below) |
| 6 | `ca_validate`. With nothing to download, one fragmented buffer: `clc_fileconsistency`, then `spawn <spawncount>` (`cl_parse.c:1736-1814`, `:541-550`) | With the current spawn count: `cs_spawning`, and one buffer with the signon buffer built at map load (exactly one `svc_spawnbaseline`; the voice codec; static entities, decals and game `MSG_INIT` messages), `svc_setview`, `svc_signonnum 1` (`sv_client.c:1300-1420`, `:2146-2175`). With another count: step 4 again |
| 7 | `svc_signonnum 1`: sends `begin`. The first frame it applies: signon 2, then `ca_active` (`cl_parse.c:216-230`, `cl_frame.c:895-911`, `cl_main.c:336-347`) | `cs_spawned` (`sv_client.c:2177-2198`) |
| Level change | `reconnect` from `ca_active`: `disconnect` three times outside the reliable stream, then step 1 at once **on the same WebSocket** (the CSJS change at `cl_main.c:1966-1971`). From `ca_connected`: same netchan, `new` again | Spawning and spawned slots go back to `cs_connected` (`sv_frame.c:929-960`). `svc_stufftext "reconnect\n"` is sent twice outside the reliable stream (`sv_main.c:1104-1142`). The new map gets a new spawn count |
| Kick, drop | `svc_disconnect`: `disconnect` three times, then disconnected | `errormsg` connectionless, then `svc_disconnect`. The slot becomes a zombie, which a new `connect` does not reuse (`sv_client.c:594-712`, `:428-449`) |

**Checked against the captures** (counts only; strict: any difference fails) [verified, run]:

| | `cap2` | `cap1` (prefix) |
|---|---:|---:|
| Sign-ons, from `getchallenge` to the client's `ca_active`, all with the cookie | 3 (T, CT, T after the level change) | 2 |
| Connectionless datagrams parsed and re-encoded byte for byte (client / server; includes 2 server-browser `info` queries each) | 11 / 12 | 8 / 8 |
| Client datagrams as the client machine predicted: `getchallenge`, `bandwidth`, `connect` (byte for byte, cookie drawn as the capture's) | 3, 3, 3 | 2, 2, 2 |
| Server datagrams as the server machine predicted: challenge form, `client_connect` (byte for byte) | 3, 3 | 2, 2 |
| Test packets of the asked size whose CRC checks | 3 | 2 |
| Netchans set up with the cookie the client machine accepted, and all their traffic decoded | 3 | 2 |
| Sign-on commands as the client machine predicted: `new`, `sendres <n>`, `spawn <n>` (in a fragment buffer after `clc_fileconsistency`), `begin` | 3 each | 2 each |
| Server replies to `new`, `sendres`, `spawn` as the server machine predicted, each in the engine's shape | 3 each | 2 each |
| `svc_serverdata` map CRC equals `CRC32_MapFile` of the server's `de_dust2.bsp` | 3 | 2 |
| Level change: `reconnect` (2 copies), slot spawned → connected, client `disconnect` (3 copies) and a new handshake; new spawn count | 1 | – |
| Kick (CT, idle): `errormsg`, `svc_disconnect`, slot dropped, client `disconnect` (3 copies) | 1 | – |
| Predicted sends not seen at the end, steps not predicted | **none** | **none** |

What the check learns from the capture rather than predicts:
- the challenge's value, which is the server's secret;
- the identity part of the client's protinfo and its userinfo (client settings);
- the cookie's random draws.

It predicts everything else: forms, order, echoes, spawn counts, the presence of the consistency reply, reply
shapes and the CRCs. A deliberate change to one format (`sendres` without its newline) makes every later step of the affected
sign-ons fail the check (tried once, then reverted).

**Correction to task 5.** Its verifier reassembled the client's fragment buffers but did not read them. They hold
the `clc_fileconsistency` and `spawn` of each sign-on: 3 buffers in `cap2`, 2 in `cap1`. Now read:
- client commands are 11,465 in `cap2` (6 more: 3 `clc_fileconsistency`, 3 `clc_stringcmd`) and 5,900 in `cap1`
  (4 more), all re-encoded bit for bit;
- task 5's tables are corrected in place;
- its spy conclusion is unchanged, because no `clc_move` is in a fragment buffer.

**Engine behaviour: protocol, kept, possible defect.** The machines reproduce how the engine *reacts*, including
the defects below. They never *produce* a defective message: each message they name is one the engine sends in
normal operation.

| Behaviour | Where | Class | Test |
|---|---|---|---|
| The client's datagrams end in `\n`; the server's do not; `info`, `errormsg` and `print` put a newline after the command | `net_chan.c:469-488`, the senders | protocol | `oob` round trips; captures |
| Connectionless text is read as one line, `%` read as `.`, and tokenized like a console command | `net_buffer.c:802-835`, `cmd.c:574-625` | protocol | `read_like_the_engine` |
| The test packet's CRC has no inversion. Its payload is the server's `gfx.wad`, but the client only checks size and CRC, so any bytes would do [inferred from `cl_main.c:2539-2600`] | `sv_init.c:903-905` | protocol | captures (5) |
| Sizes of 508 or less, or over 1400, are not tested: the server answers with a challenge that asks for no test, and the client connects | `sv_client.c:886-890`, `cl_main.c:2748-2763` | protocol | synthetic |
| `spawn` and `clc_fileconsistency` go as fragments; `sendres` and `spawn` echo the spawn count; the server ignores the one in `sendres` | `cl_parse.c:1736-1814`, `sv_client.c:2021-2044` | protocol | captures |
| `spawn` with another spawn count gets `new`'s reply again | `sv_client.c:2151-2156` | protocol | `server_slot_transitions...` |
| At a level change the browser client reconnects from `getchallenge` on the same WebSocket; the dropped slot is not reused | `cl_main.c:1947-1980`, `sv_client.c:428-449` | protocol (CSJS) | `cap2` |
| **`sendres` after a level change is ignored in multiplayer.** `FCL_SEND_RESOURCES` is set once and cleared only when a connection is accepted. A client that answers `reconnect` from `ca_connected` (same netchan, no new `connect`) gets no resource list and stalls [inferred effect; the browser client reconnects from `ca_active` with a new `connect`] | `sv_client.c:2032-2035`, `sv_frame.c:929-960` | **possible defect**, kept | `server_slot_transitions_and_kept_quirks` |
| **The bandwidth test's fallback is unreachable.** A test can only fail at the retry limit, and the resend checks that limit before "failed: send `connect` and hope for the best", so the client disconnects instead. The server's no-test challenge at 508 bytes hides it | `cl_main.c:1432-1440`, `:1459-1468`, `:2559-2565`, `:2588-2594` | **possible defect**, kept | `bandwidth_test_retries...` |
| **A late duplicate `client_connect`** is ignored only in `ca_connected`. In `ca_validate` or `ca_active`, one without a challenge echo (or echoing 0) sets the netchan up again and restarts the sign-on [inferred; not seen] | `cl_main.c:2602-2700` | **possible defect**, kept | `duplicate_client_connect` |
| In `SV_New_f`, the check for `cs_spawned` (to call the game's `ClientDisconnect`) follows a return for every state but `cs_connected`, so it never runs | `sv_client.c:1561-1569` | dead code, noted | – |
| An info string is refused only above 256 bytes. One of exactly 256 is accepted, then cut to 255 by the copy. `Info_IsValid` cuts keys and values at 127 bytes and skips the next byte as if it were a separator | `sv_client.c:362-366`, `:400-404`; `infostring.c:90-128` | kept | `info_strings` |
| A `//` comment in a command line also swallows the newline, and tokenizing goes on with the next line | `crtlib.c:776-782` | kept | `tokens` |
| The map CRC of a damaged BSP: a lump offset outside the file is read from where the previous lump ended; a lump past the end gives the bytes up to the end | `mod_bmodel.c:4040-4063`, `filesystem/io.c:520-540` | kept (both ends compute the same) | `damaged_headers...` |

**Not modelled:**
- the loopback client (no challenge, no cookie);
- GoldSrc protocol 48 and the Steam broker;
- HLTV;
- a loaded single-player game's spawn reply (`svc_setangle`, `svc_restore`, `svc_weaponanim`);
- resource downloads, modelled only as "missing" or "ready";
- the resend of `connect` 6 s after a lost `client_connect`, which the timer would send and the captures do not show.

**Deviations:** none.

**Tests:** 22 in the crate (8 unit, 14 synthetic):
- both machines signing on against each other in memory;
- the handshake datagrams byte for byte;
- challenges with and without a test, test retries and the unreachable fallback, the `getchallenge` retry limit;
- every admission refusal in order;
- challenge and cookie echo checks;
- map CRC and slot checks in `svc_serverdata`;
- signon numbers, missing resources and the first frame;
- `reconnect` from each state, the duplicate `client_connect`;
- the server slot's transitions and quirks, and the server's handshake answers.

Workspace: 223 passed, 1 ignored.

**For S4.** The S4 engine supplies the challenge MD5, the timers and the contents of each reply. The machines give
it the sign-on's control flow. The engine builds the contents with `csrs-msg` and checks them with
`server::Shape`.
