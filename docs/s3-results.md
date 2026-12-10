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

2. **The captures** (`examples/verify_capture.rs`, counts only) [verified, run]. The sign-on messages are
   located without a message parser:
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
messages (task 5), events (`svc_event`, decodable with `codec::read_event` once `csrs-msg` walks them), and
fuzzing (task 7).
