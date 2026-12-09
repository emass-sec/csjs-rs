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
