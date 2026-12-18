// SPDX-License-Identifier: GPL-3.0-or-later
//! The client's side of the sign-on (`cls.state` and `cls.signon`, `engine/client/cl_main.c`,
//! `cl_parse.c`), protocol 49 only.
//!
//! ```text
//!  Disconnected ─start─▶ Connecting: getchallenge ─challenge─▶ [bandwidth ⇄ testpacket] ─▶ connect
//!                                                                      │ client_connect
//!                                                                      ▼
//!  Active ◀─first frame (signon 2)─ … ◀─signonnum 1: begin─ … ◀─resourcelist: spawn─ … ◀─serverdata: sendres─ Connected: new
//!    │ reconnect (level change): disconnect ×3, then Connecting again with a new getchallenge
//! ```
//!
//! [`Client`] takes what the server sent ([`ServerOob`], [`SignonEvent`]) and timer ticks, and
//! returns what the client engine sends ([`Out`]). It does no I/O and keeps no clock: the caller
//! says when the resend timer fires ([`Client::resend_delay`]).

use crate::cmd::{lines, name};
use crate::oob::{ClientOob, Connect, ServerOob, PROTOCOL_VERSION};
use csrs_netchan::cookie::{self, ClientEcho, NET_EXT_NETCHAN_COOKIE, NET_EXT_SPLITSIZE};
use csrs_netchan::info::{q_atoi, value_for_key};
use csrs_netchan::random::RandomLong;

/// `CL_CONNECTION_RETRIES`, `CL_TEST_RETRIES` (`cl_main.c:38-39`).
pub const CONNECTION_RETRIES: u32 = 5;
pub const TEST_RETRIES: usize = 5;
/// The bandwidth test's fragment sizes, by retry (`CL_GetTestFragmentSize`, `cl_main.c:1331-1343`).
pub const TEST_SIZES: [i32; TEST_RETRIES] = [1400, 1200, 1000, 800, 508];
/// `SIGNONS` (`client.h:102`).
pub const SIGNONS: u8 = 2;
/// `MAX_CLIENTS`.
pub const MAX_CLIENTS: u8 = 32;

/// The client's settings the sign-on reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// The protinfo keys before `qport` as the client writes them: `\d\..\v\..\b\..\o\..\a\..`
    /// (not on loopback) and `\uuid\..` (`cl_main.c:1259-1305`).
    pub ident: String,
    /// `net_qport`.
    pub qport: i32,
    /// `cls.userinfo`, with `name` set from the cvar. Both strings must be info strings the engine
    /// could build ([`crate::oob::Connect::sendable`]); otherwise the `connect` the client names is
    /// refused by [`ClientOob::encode`] and never sent.
    pub userinfo: String,
    /// `cl_test_bandwidth` (default 1).
    pub test_bandwidth: bool,
    /// `cl_require_challenge_echo` resolved: the engine default (-1) means no (`cl_main.c:2636-2650`).
    pub require_challenge_echo: bool,
}

/// The sign-on progress once the netchan is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signon {
    /// `cls.signon`: 0, then 1 at `svc_signonnum 1`, then [`SIGNONS`] at the first frame.
    pub signon: u8,
    /// `cl.servercount` from the last `svc_serverdata`, echoed in `sendres` and `spawn`.
    pub servercount: Option<i32>,
    /// The netchan cookie, if negotiated.
    pub cookie: Option<u64>,
}

/// The bandwidth test (`cls.bandwidth_test`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BandwidthTest {
    pub challenge: i32,
    pub started: bool,
    pub passed: bool,
    pub failed: bool,
    pub retry: usize,
}

/// The handshake before the netchan exists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Connecting {
    /// `cls.connect_retry`: `getchallenge` sends so far.
    pub retries: u32,
    pub test: BandwidthTest,
    /// The fragment size asked for in the last `bandwidth` (`cls.max_fragment_size`).
    pub asked: i32,
    /// The cookie sent in the last `connect` (`cls.netchan_pending_cookie`), 0 if none.
    pub pending_cookie: u64,
    /// The next resend fires at once (`connect_time = MAX_HEARTBEAT`).
    pub due: bool,
}

/// `cls.state`, protocol 49.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Disconnected,
    Connecting(Connecting),
    /// `ca_connected`: the netchan is up; waiting for or reading the sign-on data.
    Connected(Signon),
    /// `ca_validate`: checking (or downloading) the resources of the resource list.
    Validate(Signon),
    Active(Signon),
}

/// What the client engine sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Oob(ClientOob),
    /// Set up the netchan to the server, with the cookie if the server accepted one.
    SetupNetchan { cookie: Option<u64> },
    /// Clear the netchan (`Netchan_Clear`, `CL_Reconnect(false)`), keeping its setup.
    ClearNetchan,
    /// A `clc_stringcmd` in the reliable stream (`CL_ServerCommand`).
    StringCmd(String),
    /// One buffer sent as reliable fragments (`CL_RegisterResources`, `cl_parse.c:1736-1814`):
    /// `clc_fileconsistency` when the server sent a consistency list, then `spawn <servercount>`.
    Spawn { servercount: i32, consistency: bool },
    /// `disconnect` as a `clc_stringcmd`, sent three times outside the reliable stream
    /// (`CL_SendDisconnectMessage`, `cl_main.c:1651-1671`); the netchan is then cleared.
    Disconnect,
}

/// What a server message means to the sign-on (from [`csrs_msg::svc::Svc`] with
/// [`SignonEvent::from_svc`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignonEvent {
    ServerData { protocol: i32, spawncount: i32, map_crc: u32, playernum: u8, maxclients: u8 },
    /// `svc_resourcelist`, and whether its consistency list names any resource.
    ResourceList { consistency: bool },
    SignonNum(u8),
    /// `svc_stufftext`: the text goes to the command buffer.
    StuffText(Vec<u8>),
    /// A frame (`svc_packetentities` or `svc_deltapacketentities`) the client applied.
    Frame,
    Disconnect,
}

impl SignonEvent {
    pub fn from_svc(m: &csrs_msg::svc::Svc) -> Option<SignonEvent> {
        use csrs_msg::svc::Svc;
        Some(match m {
            Svc::ServerData(d) => SignonEvent::ServerData {
                protocol: d.protocol,
                spawncount: d.spawncount,
                map_crc: d.map_crc as u32,
                playernum: d.playernum,
                maxclients: d.maxclients,
            },
            Svc::ResourceList(l) => SignonEvent::ResourceList { consistency: !l.checked().is_empty() },
            Svc::SignonNum(n) => SignonEvent::SignonNum(*n),
            Svc::StuffText(t) => SignonEvent::StuffText(t.bytes.clone()),
            // Only a frame the client applied counts (`cl_frame.c:895-911`).
            Svc::PacketEntities(pe) if pe.applied => SignonEvent::Frame,
            Svc::Disconnect => SignonEvent::Disconnect,
            _ => return None,
        })
    }
}

/// What the client knows that the server does not send.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    /// The CRC of the client's own copy of the map ([`crate::map_crc`]), `None` if it has none.
    pub map_crc: Option<u32>,
    /// Whether resources of the list are missing and must be downloaded first.
    pub missing_resources: bool,
}

/// How soon [`Client::resend`] should be called (`CL_CheckForResend`, `cl_main.c:1377-1500`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resend {
    Never,
    Now,
    /// Seconds after the last send: 2 during the bandwidth test, else `cl_resend` (6, bounded
    /// to 1.5-20).
    After(f32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub config: Config,
    pub state: State,
}

impl Client {
    pub fn new(config: Config) -> Self {
        Client { config, state: State::Disconnected }
    }

    /// `connect <server>` (`CL_Connect_f`): connecting, and the first resend fires at once.
    pub fn start(&mut self, rng: &mut impl RandomLong) -> Vec<Out> {
        self.state = State::Connecting(Connecting { due: true, ..Default::default() });
        self.resend(rng)
    }

    pub fn resend_delay(&self) -> Resend {
        match self.state {
            State::Connecting(c) if c.due => Resend::Now,
            State::Connecting(c) if c.test.started && !c.test.passed && !c.test.failed => Resend::After(2.0),
            State::Connecting(_) => Resend::After(6.0),
            _ => Resend::Never,
        }
    }

    /// The resend timer fired (`CL_CheckForResend`).
    ///
    /// **Kept, possible defect:** the retry limit is checked before "test passed or failed, send
    /// `connect`" (`cl_main.c:1432-1440`, `:1459-1468`). A test can only fail at the limit
    /// ([`TEST_RETRIES`]), so a failed test, or a pass after the last retry, ends in a disconnect;
    /// the engine's "use default method" fallback is unreachable. In practice the server answers
    /// the 508-byte sizes with a challenge that asks for no test, and the client connects on that.
    pub fn resend(&mut self, rng: &mut impl RandomLong) -> Vec<Out> {
        let State::Connecting(mut c) = self.state else { return vec![] };
        c.due = false;
        if c.test.started {
            if c.test.retry >= TEST_RETRIES {
                return self.disconnect();
            }
            if c.test.passed || c.test.failed {
                let out = self.connect_packet(&mut c, rng);
                self.state = State::Connecting(c);
                return vec![out];
            }
            c.test.retry += 1;
            c.asked = test_size(c.test.retry);
            self.state = State::Connecting(c);
            return vec![Out::Oob(ClientOob::Bandwidth { protocol: PROTOCOL_VERSION, size: c.asked, challenge: Some(c.test.challenge) })];
        }
        if c.retries >= CONNECTION_RETRIES {
            return self.disconnect();
        }
        c.retries += 1;
        self.state = State::Connecting(c);
        vec![Out::Oob(ClientOob::GetChallenge)]
    }

    /// `CL_SendConnectPacket` for protocol 49 (`cl_main.c:1238-1328`): draws the cookie.
    fn connect_packet(&self, c: &mut Connecting, rng: &mut impl RandomLong) -> Out {
        let ext = NET_EXT_SPLITSIZE | NET_EXT_NETCHAN_COOKIE;
        c.pending_cookie = cookie::client_cookie(rng);
        let protinfo = format!("{}\\qport\\{}\\ext\\{ext}\\cookie\\{}", self.config.ident, self.config.qport, cookie::format_cookie(c.pending_cookie));
        Out::Oob(ClientOob::Connect(Connect {
            protocol: PROTOCOL_VERSION,
            challenge: c.test.challenge,
            protinfo,
            userinfo: self.config.userinfo.clone(),
        }))
    }

    /// A connectionless datagram from the server being connected to.
    pub fn on_oob(&mut self, m: &ServerOob, datagram_len: usize, rng: &mut impl RandomLong) -> Vec<Out> {
        match m {
            ServerOob::Challenge { challenge, bandwidth_test } => {
                // `CL_Challenge`, `cl_main.c:2711-2765`: only while connecting.
                let State::Connecting(mut c) = self.state else { return vec![] };
                c.test.challenge = *challenge;
                let out = if self.config.test_bandwidth && !c.test.passed && *bandwidth_test {
                    c.test.started = true;
                    c.test.retry = 0;
                    c.asked = test_size(0);
                    Out::Oob(ClientOob::Bandwidth { protocol: PROTOCOL_VERSION, size: c.asked, challenge: Some(c.test.challenge) })
                } else {
                    self.connect_packet(&mut c, rng)
                };
                self.state = State::Connecting(c);
                vec![out]
            }
            ServerOob::TestPacket(t) => {
                // `CL_HandleTestPacket`, `cl_main.c:2539-2600`. Whatever the outcome, nothing is
                // sent now: the resend timer sends `connect` (at once after a pass) or the next
                // test.
                let State::Connecting(mut c) = self.state else { return vec![] };
                if c.asked as usize != datagram_len {
                    if c.test.retry >= TEST_RETRIES {
                        c.test.failed = true;
                        c.due = true;
                    }
                } else if t.passes(datagram_len) {
                    c.test.passed = true;
                    c.due = true;
                } else if c.test.retry >= TEST_RETRIES {
                    c.test.failed = true;
                }
                self.state = State::Connecting(c);
                vec![]
            }
            ServerOob::ClientConnect(protinfo) => self.client_connect(protinfo),
            ServerOob::Reject => match self.state {
                // `CL_Reject`: only while connecting.
                State::Connecting(_) => self.disconnect(),
                _ => vec![],
            },
            // Printed; "always followed by disconnect message" (`cl_main.c:2802-2803`).
            ServerOob::ErrorMsg(_) | ServerOob::Print(_) | ServerOob::Info(_) | ServerOob::Other(_) => vec![],
        }
    }

    /// `CL_ClientConnect` (`cl_main.c:2602-2700`).
    ///
    /// **Kept, possible defect:** only `ca_connected` ignores a duplicate. A late duplicate in
    /// `ca_validate` or `ca_active` sets the netchan up again and restarts the sign-on with `new`
    /// (inferred from the code; not seen in the captures).
    fn client_connect(&mut self, protinfo: &str) -> Vec<Out> {
        let pending = match self.state {
            State::Disconnected => return vec![],
            State::Connected(_) => return vec![],
            State::Connecting(c) => (c.pending_cookie, c.test.challenge),
            // The pending cookie and challenge are still the last ones the client sent.
            State::Validate(_) | State::Active(_) => (0, 0),
        };
        let echo = value_for_key(protinfo, "challenge");
        if echo.is_empty() {
            if self.config.require_challenge_echo {
                return vec![];
            }
        } else if q_atoi(echo) != pending.1 {
            return vec![];
        }
        let ClientEcho::Accept { use_cookie, cookie } = cookie::client_check_reply(pending.0, protinfo) else { return vec![] };
        let cookie = use_cookie.then_some(cookie);
        self.state = State::Connected(Signon { signon: 0, servercount: None, cookie });
        vec![Out::SetupNetchan { cookie }, Out::StringCmd("new".into())]
    }

    fn signon(&self) -> Option<Signon> {
        match self.state {
            State::Connected(s) | State::Validate(s) | State::Active(s) => Some(s),
            _ => None,
        }
    }

    /// A server message that takes part in the sign-on.
    pub fn on_svc(&mut self, ev: &SignonEvent, local: &Local) -> Vec<Out> {
        let Some(mut s) = self.signon() else { return vec![] };
        match ev {
            SignonEvent::ServerData { protocol, spawncount, map_crc, playernum, maxclients } => {
                // `CL_ParseServerData`, `cl_parse.c:844-1049`: back to `ca_connected`, keeping
                // `signon`. A wrong protocol is a `Host_Error`; bad slots and a different map
                // disconnect.
                if *protocol != PROTOCOL_VERSION
                    || *playernum >= MAX_CLIENTS
                    || *maxclients == 0
                    || *maxclients > MAX_CLIENTS
                    || local.map_crc.is_some_and(|c| c != *map_crc)
                {
                    return self.disconnect();
                }
                s.servercount = Some(*spawncount);
                self.state = State::Connected(s);
                vec![Out::StringCmd(format!("sendres {spawncount}\n"))]
            }
            SignonEvent::ResourceList { consistency } => {
                // `CL_ParseResourceList` then `CL_StartResourceDownloading`: `ca_validate`. With
                // nothing to download, `CL_RegisterResources` answers at once (`cl_parse.c:541-550`).
                self.state = State::Validate(s);
                if local.missing_resources {
                    return vec![];
                }
                self.register_resources(*consistency)
            }
            SignonEvent::SignonNum(n) => {
                // `CL_ParseSignon`, `cl_parse.c:216-230`: a number not above the current one
                // disconnects.
                if *n <= s.signon {
                    return self.disconnect();
                }
                s.signon = *n;
                self.set_signon(s);
                if *n == 1 {
                    vec![Out::StringCmd("begin".into())]
                } else {
                    vec![]
                }
            }
            SignonEvent::Frame => {
                // `CL_ParsePacketEntities` (`cl_frame.c:904-911`), then `CL_CheckClientState`
                // on the next client frame (`cl_main.c:336-347`): active.
                if s.signon == SIGNONS - 1 {
                    s.signon = SIGNONS;
                }
                self.set_signon(s);
                if s.signon == SIGNONS && !matches!(self.state, State::Active(_)) {
                    self.state = State::Active(s);
                }
                vec![]
            }
            SignonEvent::StuffText(text) => {
                let mut out = vec![];
                for line in lines(text) {
                    if name(&line) == b"reconnect" {
                        out.extend(self.reconnect());
                    }
                }
                out
            }
            SignonEvent::Disconnect => self.disconnect(),
        }
    }

    fn set_signon(&mut self, s: Signon) {
        match &mut self.state {
            State::Connected(x) | State::Validate(x) | State::Active(x) => *x = s,
            _ => {}
        }
    }

    /// The downloads the resource list asked for are done (`CL_BatchResourceRequest`'s end).
    pub fn resources_ready(&mut self, consistency: bool) -> Vec<Out> {
        match self.state {
            State::Validate(_) => self.register_resources(consistency),
            _ => vec![],
        }
    }

    /// `CL_RegisterResources` (`cl_parse.c:1736-1814`): nothing when already active.
    fn register_resources(&mut self, consistency: bool) -> Vec<Out> {
        let Some(s) = self.signon() else { return vec![] };
        if s.signon == SIGNONS && matches!(self.state, State::Active(_)) {
            return vec![];
        }
        vec![Out::Spawn { servercount: s.servercount.unwrap_or(0), consistency }]
    }

    /// `reconnect` (`CL_Reconnect_f`, `cl_main.c:1947-1980`), as the server's level change sends it.
    /// From `ca_connected`, the sign-on restarts on the same netchan with `new`. From
    /// `ca_validate` or `ca_active`, the client disconnects (sending `disconnect`) and connects
    /// again from `getchallenge`, on the same transport (the CSJS change at `:1966-1971`).
    pub fn reconnect(&mut self) -> Vec<Out> {
        match self.state {
            State::Disconnected => vec![],
            State::Connected(s) => {
                self.state = State::Connected(Signon { signon: 0, ..s });
                vec![Out::ClearNetchan, Out::StringCmd("new".into())]
            }
            State::Connecting(c) => {
                // Already connecting: the handshake restarts, with the bandwidth test state kept.
                self.state = State::Connecting(Connecting { due: true, ..c });
                vec![]
            }
            State::Validate(_) | State::Active(_) => {
                self.state = State::Connecting(Connecting { due: true, ..Default::default() });
                vec![Out::Disconnect]
            }
        }
    }

    /// `CL_Disconnect`: `disconnect` to the server if a netchan was up, then disconnected.
    pub fn disconnect(&mut self) -> Vec<Out> {
        let had_chan = self.signon().is_some();
        self.state = State::Disconnected;
        if had_chan {
            vec![Out::Disconnect]
        } else {
            vec![]
        }
    }
}

fn test_size(retry: usize) -> i32 {
    TEST_SIZES.get(retry).copied().unwrap_or(508)
}
