// SPDX-License-Identifier: GPL-3.0-or-later
//! `NET_EXT_NETCHAN_COOKIE`: who generates the cookie, how it is negotiated and how it is written.
//!
//! **The client generates the cookie** (`engine/client/cl_main.c:1305-1315`):
//! - it draws four `COM_RandomLong(0, 0xFFFF)` values and packs them big-endian into a `u64`;
//! - it sends the value in the `connect` protinfo as `\cookie\` + 16 lowercase hex digits, next to
//!   `\ext\` with the extension bits.
//!
//! **The server** (`engine/server/sv_client.c:377-391`, `:482-508`):
//! - if the client's `ext` has the cookie bit, it requires a 16-character `cookie` value. Otherwise
//!   it rejects the connection;
//! - it parses the value with `COM_HexConvert` (see [`crate::info::hex16_to_u64`] for its quirk);
//! - it keeps `ext & (SPLITSIZE | COOKIE)`;
//! - it echoes `\ext\..\cheats\..\challenge\..\cookie\..` in `client_connect`.
//!
//! **The client** ignores a `client_connect` whose echo is missing or different
//! (`cl_main.c:2657-2688`). It then sets up its channel with the cookie if the reply's `ext` has the
//! bit (`:1714-1730`).
//!
//! **On the wire,** every sequenced packet in both directions starts with the cookie: the low 32
//! bits, then the high 32, each written with `MSG_WriteLong`, so little-endian
//! (`net_chan.c:1719-1725`). The receiver drops packets shorter than 16 bytes or with another
//! cookie before reading anything else (`net_chan.c:1852-1871`).

use crate::info::{hex16_to_u64, q_atoi, value_for_key};
use crate::random::RandomLong;

pub const NET_EXT_SPLITSIZE: i32 = 1 << 0;
pub const NET_EXT_NETCHAN_COOKIE: i32 = 1 << 1;
/// `S2C_CONNECTION`.
pub const S2C_CONNECTION: &str = "client_connect";

/// What the server takes from the client's protinfo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Negotiated {
    pub qport: i32,
    /// The extensions the server accepts: the client's, masked to SPLITSIZE | COOKIE.
    pub extensions: i32,
    /// `Some` when the cookie extension is in use (the value may be 0).
    pub cookie: Option<u64>,
}

/// The server's rejection, with the engine's message text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reject(pub &'static str);

/// The cookie part of `SV_ConnectClient`.
pub fn server_negotiate(protinfo: &str) -> Result<Negotiated, Reject> {
    let qport = q_atoi(value_for_key(protinfo, "qport"));
    let ext = q_atoi(value_for_key(protinfo, "ext"));
    let mut cookie = None;
    if ext & NET_EXT_NETCHAN_COOKIE != 0 {
        let s = value_for_key(protinfo, "cookie").as_bytes();
        let hex: &[u8; 16] = s
            .try_into()
            .map_err(|_| Reject("client advertised NET_EXT_NETCHAN_COOKIE but did not supply a cookie\n"))?;
        cookie = Some(hex16_to_u64(hex));
    }
    Ok(Negotiated { qport, extensions: ext & (NET_EXT_SPLITSIZE | NET_EXT_NETCHAN_COOKIE), cookie })
}

/// The `client_connect` text after the out-of-band header (`sv_client.c:502-511`).
pub fn server_reply(n: &Negotiated, cheats: bool, challenge: i32) -> String {
    let mut s = format!(
        "{S2C_CONNECTION} \\ext\\{}\\cheats\\{}\\challenge\\{}",
        n.extensions,
        if cheats { 1 } else { 0 },
        challenge
    );
    if n.extensions & NET_EXT_NETCHAN_COOKIE != 0 {
        s += &format!("\\cookie\\{:016x}", n.cookie.unwrap_or(0));
    }
    s
}

/// The client's draw (`cl_main.c:1309-1313`).
pub fn client_cookie(rng: &mut impl RandomLong) -> u64 {
    let mut v = 0u64;
    for _ in 0..4 {
        v = (v << 16) | rng.random_long(0, 0xffff) as u16 as u64;
    }
    v
}

/// The client's `cookie` protinfo value.
pub fn format_cookie(cookie: u64) -> String {
    format!("{cookie:016x}")
}

/// How the client treats a `client_connect` protinfo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientEcho {
    /// Accepted; the channel is set up with the cookie when `use_cookie`.
    Accept { use_cookie: bool, cookie: u64 },
    /// Ignored as a possible spoof, with the engine's reason.
    Ignore(&'static str),
}

/// The cookie part of the client's `client_connect` handling (`cl_main.c:2657-2688` and
/// `:1714-1730`). `pending` is the cookie the client sent, 0 if none.
pub fn client_check_reply(pending: u64, reply_protinfo: &str) -> ClientEcho {
    let server_ext = q_atoi(value_for_key(reply_protinfo, "ext"));
    let mut pending = pending;
    if pending != 0 {
        if server_ext & NET_EXT_NETCHAN_COOKIE != 0 {
            let s = value_for_key(reply_protinfo, "cookie").as_bytes();
            let Ok(hex) = <&[u8; 16]>::try_from(s) else {
                return ClientEcho::Ignore("missing cookie echo");
            };
            if hex16_to_u64(hex) != pending {
                return ClientEcho::Ignore("invalid cookie echo");
            }
        } else {
            pending = 0;
        }
    }
    ClientEcho::Accept { use_cookie: server_ext & NET_EXT_NETCHAN_COOKIE != 0, cookie: pending }
}

/// The cookie's 8 bytes as they appear at the start of a sequenced packet.
pub fn wire_bytes(cookie: u64) -> [u8; 8] {
    let mut b = [0; 8];
    b[..4].copy_from_slice(&(cookie as u32).to_le_bytes());
    b[4..].copy_from_slice(&((cookie >> 32) as u32).to_le_bytes());
    b
}
