// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's side of the sign-on: admission of a `connect` (`SV_ConnectClient`,
//! `engine/server/sv_client.c:321-536`) and one client slot's states (`cs_*`, `server.h:85-92`)
//! with the string commands that move it (`SV_New_f`, `SV_SendRes_f`, `SV_Spawn_f`, `SV_Begin_f`,
//! `SV_Disconnect_f`, dispatched by `SV_ExecuteClientCommand`, `sv_client.c:3106-3175`).
//!
//! ```text
//!          connect accepted                        spawn <spawncount>            begin
//!   Free ───────────────────▶ Connected ─────────────────────────▶ Spawning ──────────▶ Spawned
//!    ▲                         │  ▲  new: serverdata                  │                    │
//!    │                         │  │  sendres: resources (once)        │  level change      │
//!    │ (engine timer)          │  └───────────────────────────────────┴────────────────────┘
//!  Zombie ◀────────────────────┴── drop (disconnect, kick, refused by the game)
//! ```
//!
//! The machine decides; it does not build or send anything. Each step returns a [`Reply`] naming
//! what the engine sends at that point, and [`Shape`] says what such a reply holds, in order, so a
//! caller (the future engine, or a capture check) can build or check it.

use crate::cmd::tokenize;
use crate::oob::{ClientOob, Connect, ServerOob, PROTOCOL_VERSION};
use csrs_netchan::cookie::{self, Negotiated};
use csrs_netchan::info::{q_atoi, value_for_key};

/// `MAX_INFO_STRING`.
pub const MAX_INFO_STRING: usize = 256;
const MAX_KV_SIZE: usize = 128;

/// One client slot (`sv_client_t::state`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Can be given to a new connection.
    Free,
    /// Dropped; the engine frees it after a few seconds and does not reuse it before.
    Zombie,
    /// Has a netchan, is not in the game: the sign-on commands `new`, `sendres` and `spawn` work
    /// here only.
    Connected(Connected),
    /// Put in the server (`spawn`), waiting for `begin`.
    Spawning,
    /// In the game.
    Spawned,
}

/// What a connected slot remembers across sign-on commands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Connected {
    /// `FCL_SEND_RESOURCES` (`sv_client.c:2032-2035`). Cleared only when a connection is
    /// accepted (the slot is wiped), **not** by a level change: see [`Reply::ResourcesAlreadySent`].
    pub resources_sent: bool,
}

/// The server state the sign-on reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct World {
    /// `svs.spawncount`, sent in `svc_serverdata` and `svc_resourcerequest`; the client echoes it
    /// in `spawn` (and in `sendres`, where the server ignores it).
    pub spawncount: i32,
    pub maxclients: u8,
}

/// The engine's answer to one string command from this client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// `new`: the sign-on data, [`Shape::NEW`], as one fragmented reliable buffer. The game library
    /// may still refuse the client in `ClientConnect`; the caller then calls [`Slot::drop_client`]
    /// after sending the rejection (`sv_client.c:1576-1582`).
    ServerData,
    /// `sendres`, the first time: [`Shape::RESOURCES`].
    Resources,
    /// `spawn` with the current spawn count: [`Shape::SPAWN`]; the slot becomes `Spawning`.
    PutInServer,
    /// `spawn` with another spawn count, "a level changing while a client was connecting": the
    /// server sends [`Shape::NEW`] again and the slot stays `Connected` (`sv_client.c:2151-2156`).
    ServerDataAgain,
    /// `begin`: the slot becomes `Spawned`. Nothing is sent; the next frame goes out as usual.
    Spawned,
    /// `disconnect`: `svc_disconnect`, and the slot becomes `Zombie`.
    Dropped,
    /// A sign-on command in a state that does not take it. The engine prints "'cmd' is not valid
    /// from the console" and changes nothing.
    NotValid,
    /// **Kept, possible defect.** `sendres` after resources were sent once, in multiplayer: ignored
    /// silently. The flag survives a level change, so a client that answers `reconnect` from
    /// `ca_connected` (without a new `connect`) asks again and gets nothing (inferred; the browser
    /// client reconnects from `ca_active` with a new `connect`, which wipes the flag).
    ResourcesAlreadySent,
    /// Not a sign-on command: another engine command or the game's `ClientCommand`.
    NotSignon,
}

/// The sign-on commands, by name (`ucmds`, `sv_client.c:3073-3099`).
pub const SIGNON_COMMANDS: [&str; 5] = ["new", "sendres", "spawn", "begin", "disconnect"];

impl Slot {
    /// One `clc_stringcmd` from this client.
    pub fn string_cmd(&mut self, text: &[u8], world: &World) -> Reply {
        let toks = tokenize(text);
        let Some(name) = toks.first() else { return Reply::NotSignon };
        let connected = matches!(self, Slot::Connected(_));
        match name.as_slice() {
            b"new" if connected => Reply::ServerData,
            b"sendres" => match self {
                Slot::Connected(c) if c.resources_sent && world.maxclients > 1 => Reply::ResourcesAlreadySent,
                Slot::Connected(c) => {
                    c.resources_sent = true;
                    Reply::Resources
                }
                _ => Reply::NotValid,
            },
            b"spawn" if connected => {
                let count = toks.get(1).map(|t| q_atoi(&String::from_utf8_lossy(t))).unwrap_or(0);
                if count != world.spawncount {
                    Reply::ServerDataAgain
                } else {
                    *self = Slot::Spawning;
                    Reply::PutInServer
                }
            }
            b"begin" if *self == Slot::Spawning => {
                *self = Slot::Spawned;
                Reply::Spawned
            }
            b"disconnect" => {
                self.drop_client();
                Reply::Dropped
            }
            b"new" | b"spawn" | b"begin" => Reply::NotValid,
            _ => Reply::NotSignon,
        }
    }

    /// `SV_DropClient` (`sv_client.c:641-712`): kick, timeout, refusal or `disconnect`. A zombie
    /// stays a zombie.
    pub fn drop_client(&mut self) {
        if *self != Slot::Free {
            *self = Slot::Zombie;
        }
    }

    /// `SV_InactivateClients` (`sv_frame.c:929-960`) at a level change: spawning and spawned slots
    /// go back to `Connected`, keeping `resources_sent`. Returns whether the slot gets the
    /// reconnect message ([`Shape::reconnect`]): every slot from `Connected` up.
    pub fn level_change(&mut self) -> bool {
        match self {
            Slot::Spawning | Slot::Spawned => {
                // The flag is not touched: a spawned slot had sent its resources.
                *self = Slot::Connected(Connected { resources_sent: true });
                true
            }
            Slot::Connected(_) => true,
            Slot::Free | Slot::Zombie => false,
        }
    }

    /// The engine frees a zombie after its timeout.
    pub fn free(&mut self) {
        if *self == Slot::Zombie {
            *self = Slot::Free;
        }
    }
}

/// Where a `connect` lands (`sv_client.c:428-449`): the slot already held by the same address and
/// qport (or port), which is wiped and reused ("reconnect"); a free slot; or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Reuse,
    New,
    Full,
}

/// The server's policy checks, which are not part of the protocol: they decide, the protocol only
/// says where in the order they come and what the rejection says.
pub trait Policy {
    /// `SV_CheckIPRestrictions` (`sv_lan`).
    fn address_allowed(&self) -> bool {
        true
    }
    /// `SV_ValidateChallenge`: an MD5 of the address, a secret salt and the time window, the
    /// current window or the one before (`sv_client.c:75-147`).
    fn challenge_valid(&self, challenge: i32) -> bool;
    /// `SV_ProcessUserAgent` (`sv_main.c:863-`), with its own rejection text.
    fn user_agent(&self, _protinfo: &str) -> Result<(), String> {
        Ok(())
    }
    /// `sv_password`, if set.
    fn password(&self) -> Option<&str> {
        None
    }
    fn placement(&self) -> Placement;
    /// `sv_cheats`, echoed in `client_connect`.
    fn cheats(&self) -> bool {
        false
    }
}

/// A connection the server accepts: what it sets up, and its reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub placement: Placement,
    pub negotiated: Negotiated,
    pub challenge: i32,
    /// `client_connect` with the server's protinfo.
    pub reply: ServerOob,
}

/// `Info_IsValid` (`engine/common/infostring.c:90-128`), with its handling of over-long keys and
/// values: a key or value is read up to 127 bytes, and whatever byte follows is skipped as if it
/// were the separator.
pub fn info_valid(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'\\'));
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    while at(i) != 0 {
        let mut n = 0;
        while n < MAX_KV_SIZE - 1 && at(i) != 0 && at(i) != b'\\' {
            i += 1;
            n += 1;
        }
        if at(i) == 0 {
            return false;
        }
        i += 1;
        n = 0;
        while n < MAX_KV_SIZE - 1 && at(i) != 0 && at(i) != b'\\' {
            i += 1;
            n += 1;
        }
        if n == 0 {
            return false;
        }
        if at(i) != 0 {
            i += 1;
        }
    }
    true
}

/// `SV_ConnectClient`'s checks, in the engine's order, up to the reply. A rejection carries the
/// engine's text; the server sends it with [`ServerOob::rejection`].
pub fn admit(c: &Connect, policy: &impl Policy) -> Result<Accepted, String> {
    if c.protocol != PROTOCOL_VERSION {
        return Err(format!("unsupported protocol ({} should be {PROTOCOL_VERSION})\n", c.protocol));
    }
    if !policy.address_allowed() {
        return Err("LAN servers are restricted to local clients (class C)\n".into());
    }
    if !policy.challenge_valid(c.challenge) {
        return Err("no challenge for your address\n".into());
    }
    if c.protinfo.len() > MAX_INFO_STRING || !info_valid(&c.protinfo) {
        return Err("invalid protinfo in connect command\n".into());
    }
    policy.user_agent(&c.protinfo)?;
    let negotiated = cookie::server_negotiate(&c.protinfo).map_err(|r| r.0.to_string())?;
    if c.userinfo.len() > MAX_INFO_STRING || !info_valid(&c.userinfo) {
        return Err("invalid userinfo in connect command\n".into());
    }
    if q_atoi(value_for_key(&c.userinfo, "hltv")) != 0 {
        return Err("HLTV proxies are not supported\n".into());
    }
    if let Some(p) = policy.password() {
        if value_for_key(&c.userinfo, "password") != p {
            return Err("invalid password\n".into());
        }
    }
    let placement = policy.placement();
    if placement == Placement::Full {
        return Err("server is full\n".into());
    }
    let text = cookie::server_reply(&negotiated, policy.cheats(), c.challenge);
    let reply = ServerOob::ClientConnect(text[cookie::S2C_CONNECTION.len() + 1..].to_string());
    Ok(Accepted { placement, negotiated, challenge: c.challenge, reply })
}

/// The server's connectionless answer to a client datagram during the handshake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OobAnswer {
    /// Send these datagrams.
    Send(Vec<ServerOob>),
    /// A connection is accepted: set up the slot ([`Slot::Connected`]) and the netchan, then send
    /// the reply.
    Accept(Accepted),
    /// The bandwidth test datagram for this size.
    TestPacket { size: i32 },
    /// The server's info reply (its contents are server state, not the protocol's).
    Info,
    /// Nothing the handshake answers.
    None,
}

/// The handshake part of `SV_ConnectionlessPacket` (`sv_client.c:3205-3313`). `challenge` is what
/// `SV_CreateChallenge` gives this address now; `test_packet` whether `sv_allow_testpacket` is on
/// and the test data loaded.
pub fn on_oob(m: &ClientOob, challenge: i32, test_packet: bool, policy: &impl Policy) -> OobAnswer {
    let challenge_msg = |test: bool| ServerOob::Challenge { challenge, bandwidth_test: test };
    match m {
        ClientOob::Info { .. } => OobAnswer::Info,
        ClientOob::GetChallenge => OobAnswer::Send(vec![challenge_msg(test_packet)]),
        ClientOob::Bandwidth { protocol, size, challenge: c } => {
            // `SV_TestBandWidth`, `sv_client.c:861-905`. An unusable size (or no test data) is
            // answered with a challenge that asks for no test. The offset check against the test
            // data's length is the caller's (its data).
            if *protocol != PROTOCOL_VERSION {
                let t = format!("unsupported protocol ({protocol} should be {PROTOCOL_VERSION})\n");
                OobAnswer::Send(ServerOob::rejection(&t).to_vec())
            } else if c.is_none() {
                OobAnswer::Send(vec![challenge_msg(false)])
            } else if !policy.challenge_valid(c.unwrap_or(0)) {
                OobAnswer::Send(ServerOob::rejection("no challenge for your address\n").to_vec())
            } else if !test_packet || *size <= 508 || *size > 1400 {
                OobAnswer::Send(vec![challenge_msg(false)])
            } else {
                OobAnswer::TestPacket { size: *size }
            }
        }
        ClientOob::Connect(c) => match admit(c, policy) {
            Ok(a) => OobAnswer::Accept(a),
            Err(t) => OobAnswer::Send(ServerOob::rejection(&t).to_vec()),
        },
        ClientOob::ConnectIncomplete(_) => OobAnswer::Send(ServerOob::rejection("insufficient connection info\n").to_vec()),
        ClientOob::Other(_) => OobAnswer::None,
    }
}

/// What a sign-on reply holds, in order, by `svc` name (user messages by `user:<name>`). Built by
/// the engine in one buffer and sent as fragments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape(pub &'static [Part]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    One(&'static str),
    Optional(&'static str),
    /// Zero or more.
    Many(&'static str),
    OneOrMore(&'static str),
    /// The signon buffer the server built while loading the map (`sv.signon`): whatever was
    /// written to it, in that order, which is exactly one `svc_spawnbaseline` (`SV_CreateBaseline`,
    /// `sv_init.c:459-540`) and any number of other commands: the voice codec (`:466-467`), static
    /// entities, decals, sounds, and messages the game sent with `MSG_INIT` during the load
    /// (`sv_game.c:368-376`). It ends at the first of the names given.
    Signon { until: &'static [&'static str] },
}

impl Shape {
    /// `SV_New_f` (`sv_client.c:1550-1609`) with `SV_SendServerdata` (`:1478-1540`): the build
    /// banner (multiplayer or developer), `svc_serverdata`, the delta tables, the full movevars,
    /// the user-message registrations, the light styles, `fullserverinfo` and one user-info update
    /// per spawned player.
    pub const NEW: Shape = Shape(&[
        Part::Optional("svc_print"),
        Part::One("svc_serverdata"),
        Part::OneOrMore("svc_deltatable"),
        Part::One("svc_deltamovevars"),
        Part::Many("svc_usermessage"),
        Part::Many("svc_lightstyle"),
        Part::One("svc_stufftext"),
        Part::Many("svc_updateuserinfo"),
    ]);
    /// `SV_SendResources` (`sv_custom.c:544-560`): the request with the spawn count, the download
    /// URL if `sv_downloadurl` is set, the resource list with its consistency list.
    pub const RESOURCES: Shape = Shape(&[
        Part::One("svc_resourcerequest"),
        Part::Optional("svc_resourcelocation"),
        Part::One("svc_resourcelist"),
    ]);
    /// `SV_PutClientInServer` (`sv_client.c:1300-1420`) for a new game: an optional CD track
    /// command, the signon buffer, the view entity and `svc_signonnum 1`. (A loaded single-player
    /// game adds angles, restore and weapon animation first; not modelled.)
    pub const SPAWN: Shape = Shape(&[
        Part::Optional("svc_stufftext"),
        Part::Signon { until: &["svc_setview", "svc_signonnum"] },
        Part::One("svc_setview"),
        Part::One("svc_signonnum"),
    ]);

    /// Whether the names, in order, have this shape. Matching is greedy, which is exact here:
    /// no part can take a name the next part needs, except the optional CD-track `svc_stufftext`
    /// before a signon buffer, which the buffer may hold as well.
    pub fn matches(&self, names: &[&str]) -> bool {
        let mut i = 0;
        for part in self.0 {
            let run = |want: &str, i: usize| names[i..].iter().take_while(|&&n| n == want).count();
            match *part {
                Part::One(w) if run(w, i) >= 1 => i += 1,
                Part::One(_) => return false,
                Part::Optional(w) => i += run(w, i).min(1),
                Part::Many(w) => i += run(w, i),
                Part::OneOrMore(w) if run(w, i) >= 1 => i += run(w, i),
                Part::OneOrMore(_) => return false,
                Part::Signon { until } => {
                    let n = names[i..].iter().take_while(|n| !until.contains(n)).count();
                    if names[i..i + n].iter().filter(|&&n| n == "svc_spawnbaseline").count() != 1 {
                        return false;
                    }
                    i += n;
                }
            }
        }
        i == names.len()
    }

    /// The level-change message (`SV_FinalMessage`, `sv_main.c:1104-1142`), sent twice outside
    /// the reliable stream: `svc_stufftext "reconnect\n"` in multiplayer, `svc_changing` in single
    /// player.
    pub fn reconnect(maxclients: u8) -> &'static str {
        if maxclients <= 1 {
            "svc_changing"
        } else {
            "svc_stufftext"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_strings() {
        assert!(info_valid(""));
        assert!(info_valid("\\a\\b\\c\\d"));
        assert!(info_valid("a\\b"));
        assert!(!info_valid("\\a"));
        assert!(!info_valid("\\a\\"));
        assert!(!info_valid("\\a\\b\\c"));
        // A 127-byte value is cut, the next byte skipped as a separator, and reading goes on:
        // here the remainder "x\\y" reads as a key "x" and a value "y".
        let v = "v".repeat(127);
        assert!(info_valid(&format!("\\k\\{v}wx\\y")));
        assert!(!info_valid(&format!("\\k\\{v}wx")));
    }

    #[test]
    fn shapes() {
        assert!(Shape::NEW.matches(&["svc_print", "svc_serverdata", "svc_deltatable", "svc_deltamovevars", "svc_stufftext"]));
        assert!(!Shape::NEW.matches(&["svc_serverdata", "svc_deltamovevars", "svc_stufftext"]));
        assert!(Shape::RESOURCES.matches(&["svc_resourcerequest", "svc_resourcelist"]));
        assert!(Shape::SPAWN.matches(&["svc_voiceinit", "svc_spawnbaseline", "user:x", "svc_setview", "svc_signonnum"]));
        assert!(Shape::SPAWN.matches(&["svc_stufftext", "svc_spawnbaseline", "svc_setview", "svc_signonnum"]));
        assert!(!Shape::SPAWN.matches(&["svc_spawnbaseline", "svc_signonnum", "svc_setview"]));
        assert!(!Shape::SPAWN.matches(&["svc_voiceinit", "svc_setview", "svc_signonnum"]));
        assert!(!Shape::SPAWN.matches(&["svc_spawnbaseline", "svc_spawnbaseline", "svc_setview", "svc_signonnum"]));
    }
}
