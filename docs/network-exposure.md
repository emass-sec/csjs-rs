# Network exposure: requirements before untrusted clients

S4-R A2 (D35). Sources: `docs/s4-independent-completion-review.md` M7, M8, section 8 (untrusted input) and section 14;
E16 and E17 from `docs/s4r-independent-review.md` N5 and N6 (D41).

**The Rust server is for trusted local use.** Nothing in this document is optional before **any** client that the
operator does not control can reach it: a public address, a shared LAN, a tunnel, a reverse proxy open to the internet
or a Cloudflare host. Until every item marked **open** below is done and tested, the server listens on loopback by
default (`csrs-server`, `--listen 127.0.0.1:27016`) and the scripts publish container ports on 127.0.0.1 only.

## 1. Done in S4-R (A1)

Each has a test; departures from C are listed in `docs/s4r-remediation.md` section 4.

| Bound | Value | Where | Test |
|---|---|---|---|
| Default listen address | loopback | `csrs-host/src/bin/csrs-server.rs` | (by reading) |
| WebSocket frame or message | `NET_MAX_FRAGMENT` (65,535 bytes), refused when the length is read | `csrs-ws/src/parse.rs` `with_max_message`, `csrs-host/src/ws.rs` | `ws::tests::a_frame_above_the_datagram_limit_is_refused_when_its_length_is_read` |
| Queued output per connection, pong replies included | 512 KiB, then the connection closes | `csrs-host/src/ws.rs` | `ws::tests::pings_that_are_never_read_close_the_connection_at_the_queue_limit` |
| Connections that have not finished the upgrade | at most 64, each released 10 s after accept | `csrs-host/src/ws.rs` | `ws::tests::unfinished_upgrades_are_limited_in_number_and_time` |
| Closing connections | released 5 s after the close decision, flushed or not | `csrs-host/src/ws.rs` | `ws::tests::a_closing_connection_whose_peer_never_reads_is_released_after_the_deadline` |
| Netchan fragments held per client stream | one engine message (`NET_MAX_MESSAGE`); a stream past it is discarded | `csrs-netchan/src/chan.rs` | `netchan::a_server_holds_at_most_one_message_of_fragments_per_stream` |
| Duplicate names that the info string refuses | no endless loop (R1, H1) | `csrs-engine/src/signon.rs` | `client_safety::thirty_two_clients_named_alike_with_dots_join_with_distinct_names` |
| Consistency answers for another map | the client is dropped, as in C (R1, H2) | `csrs-engine/src/consistency.rs` | `client_safety::a_consistency_answer_for_another_maps_list_drops_the_client_and_the_server_goes_on` |

## 2. Mandatory before exposure (open)

| # | Requirement | Why (evidence) | Acceptance |
|---|---|---|---|
| E1 | **Enforce `sv_password`.** | It is advertised to clients but not checked: a client with no password joins (review 3.2) [review: ran] | A wrong or missing password is refused at `connect` with C's message; a test for each |
| E2 | **Authentication.** Decide who may join, and check it before a slot is given: for example a signed, expiring join token issued by the game page, or an access proxy that the server verifies itself. | There is no identity: the CD-key hash is client-chosen, and `userid` is a counter | Unauthenticated upgrade or `connect` refused; token expiry and replay tested |
| E3 | **`Origin` handling.** An allowlist of page origins on the WebSocket upgrade; requests without an allowed `Origin` refused. | No `Origin` check (review M7) [read] | Test with an allowed, a foreign and a missing `Origin` |
| E4 | **Per-address limits.** Connections per source address, and new connections per second. | 64 peer places in all; one source can take all of them and refuse everyone else (review 3.2: 64 peers held, a new client refused) [review: ran] | A single source cannot hold more than a configured share |
| E5 | **Rate limits on client input.** Datagrams per second per peer; string commands per frame; sign-on commands (`new`, `sendres`, `spawn`) repeated only as the sign-on state allows. | One 1,268-byte datagram with 250 `new` commands took 14.2 ms, over the 10 ms tick (review 3.2) [review: ran] | A flood costs a bounded share of a frame; test with the review's datagram |
| E6 | **CPU budget per frame.** A frame that exceeds its budget is measured and the costliest peer identified; repeated overruns drop that peer. | Bounded input per peer is not enough when many peers arrive at once | Metric and test |
| E7 | **Transport security.** TLS (`wss://`) terminated by a reverse proxy; `X-Forwarded-For` believed only from that proxy (already only from loopback). | Plain WebSocket today | Configuration documented and tested once |
| E8 | **Fuzz targets** for the WebSocket handshake and frame parser, run before release. | No fuzz target for the WebSocket layer (review section 8) | Targets in `fuzz/`, seeds, a recorded run |
| E9 | **Maps from strangers stay out**, or get memory and time limits first. | A crafted 187 KB map took 1.9 GB and 4.5 s (review M8) [review: ran] | Only operator-chosen maps; or limits with a test using the crafted case |
| E10 | **Navigation meshes pinned** (S4-R R6). | The bundled C++ loader corrupts memory on a malformed `.nav` (review 11.3) | R6's criteria |
| E11 | **Random seed** from the operating system for play (L9); the fixed seed stays for tests and recordings. | The default seed is 1234 (`csrs-host/src/server.rs`) | A play server never starts with a fixed seed unless asked |
| E12 | **Integer overflow checks** in release builds of parsers, or checked arithmetic there (L7). | No `[profile]` setting: release builds wrap | Profile setting or a reviewed list of parser arithmetic |
| E13 | **Private temporary folder** for the loaded library (L1; S4-R A5). | `fs.rs` used a predictable shared folder | A5's test |
| E14 | **Fuzz targets for WAD, sprite and `.res`** before any of them can come from a client or a stranger. | Not client-supplied today (review section 8) | Targets and a recorded run |
| E15 | **A long and full server run**: 32 players or bots for an hour, memory and frame times recorded. | Unmeasured beyond a few players and about 12 minutes (review section 14) | A recorded run |
| E16 | **Bytes read per connection per poll.** Cap what `ws.rs` `service` reads from one socket in one poll, before frames are parsed and collected, and keep the rest for the next poll. | One connection sending 4-byte messages holds the listener in its read loop: longest poll 27 ms at 50 MB/s; at 100 MB/s the poll did not return in 3.2 s and memory reached 1.2 GB; unlimited reached 13.8 GB. No frames run meanwhile. E5 acts after this loop and does not stop it (S4-R targeted review N5) [review: ran] | A flood test from one connection: polls stay bounded, memory stays bounded, other clients keep getting frames |
| E17 | **The peer limit counts pending upgrades.** The 64-peer limit is checked at accept only. | With 63 peers and 64 pending upgrades, 127 were connected (S4-R targeted review N6) [review: ran] | A test that fills the peers and the pending upgrades; the total never exceeds the limit |

The asset store and its access control (review 12.1, owner action O3) are a separate decision: access control decides
who can download, not whether the files may be shared.

## 3. Not in scope here

Cloudflare hosting (S6b, dropped by D8; `exp/s4-cf`) has its own isolation and limits. If it is taken up again, every
item above still applies to the engine it runs.
