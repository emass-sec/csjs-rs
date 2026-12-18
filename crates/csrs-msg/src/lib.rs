// SPDX-License-Identifier: GPL-3.0-or-later
//! Stage S3 task 5: the messages inside a netchan message, protocol 49.
//!
//! A netchan message (reliable data first, then unreliable, with no length between them) is a
//! sequence of commands: a command byte and a body whose layout depends on the command and, for
//! some commands, on what came before. This crate reads them **in order**, the way the receiving
//! engine does, and writes them back bit for bit.
//!
//! - [`client::ClientState`] reads server-to-client messages like `CL_ParseServerMessage`
//!   (`engine/client/parse/cl_parse.c:2611-2753`). Its context: the delta tables built from
//!   `svc_deltatable`, the user messages registered by `svc_usermessage`, `svc_serverdata`
//!   (`maxclients`, `max_edicts`), the last `svc_time`, the HLTV spectator flag and the frame
//!   state of [`csrs_delta::snapshot::Client`].
//! - [`server::ServerState`] reads client-to-server messages like `SV_ExecuteClientMessage`
//!   (`engine/server/sv_client.c:3674-3752`). Its context: the server's delta tables (from `delta.lst`) and
//!   the resource list it sent, which decides the layout of `clc_fileconsistency`.
//! - [`svc`] and [`clc`] hold the message types and their writers; [`user`] the user-message
//!   registry.
//!
//! **Separation from the netchan.** Nothing here reads packet headers or keeps sequence numbers.
//! The caller passes the bits of one message and, for the frame ring, the netchan's incoming
//! sequence ([`client::ClientState::begin`]).
//!
//! **Reported, not skipped.** A command the receiver would not accept (an unregistered user
//! message, `svc_bad`, an unknown `clc` id, a body that runs past the end) ends the read with a
//! [`Failed`] that names the command and the bit where it started. Where the engine itself reads
//! fewer bits than were sent (the quirks listed in each type's docs), the message records that and
//! reading goes on where the engine would.
//!
//! **Wire state, not game state.** Messages keep raw wire values (16-bit angles, coordinates as the
//! 16-bit integers sent, delta fields as raw bits). The client's reconstructed, quantized state is
//! the frame state in [`csrs_delta::snapshot::Client`]; the server's authoritative full-precision
//! state is not visible on the wire at all (S4).

#![forbid(unsafe_code)]
pub mod clc;
pub mod client;
pub mod md5;
pub mod server;
pub mod svc;
pub mod user;

use csrs_bitio::{BitReader, BitWriter, Overflow, MAX_STRING};

/// A string as `MSG_ReadString` reads it: up to 4,095 bytes, then the NUL. A longer string stops
/// at 4,095 bytes without consuming its NUL (`net_buffer.c:802-823`), and the rest is read as
/// whatever comes next; `terminated` records which happened, so the bits can be written back.
/// The engine's `%` to `.` translation is done in the C copy only and is not applied here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub bytes: Vec<u8>,
    pub terminated: bool,
}

impl Text {
    pub fn new(s: &[u8]) -> Self {
        Text { bytes: s.to_vec(), terminated: true }
    }
    pub fn read(r: &mut BitReader) -> Result<Text, Overflow> {
        let mut bytes = Vec::new();
        while bytes.len() < MAX_STRING {
            match r.byte()? {
                0 => return Ok(Text { bytes, terminated: true }),
                c => bytes.push(c),
            }
        }
        Ok(Text { bytes, terminated: false })
    }
    pub fn write(&self, w: &mut BitWriter) {
        w.write_bytes(&self.bytes);
        if self.terminated {
            w.write_byte(0);
        }
    }
    pub fn lossy(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

/// Why a read stopped before the end of the message.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The body ran past the end of the message (the engine: overflow, `Host_Error` on the client,
    /// a dropped client on the server).
    Truncated,
    /// `svc_bad` (`Host_Error`), `clc_bad` or an unknown `clc` id (the server drops the client).
    Bad,
    /// A server command id above `svc_lastmsg` (59) that no `svc_usermessage` registered
    /// (`CL_ParseUserMessage`: "illegible server message", `Host_Error`).
    UnregisteredUserMessage,
    /// The message needs context this reader does not have yet (for example `svc_clientdata`
    /// before `svc_serverdata`). The engine would read it against its own leftover state; this
    /// reader cannot know that state and stops.
    NoContext(&'static str),
    /// The engine refuses the message (`Host_Error` or a dropped client); the text says why.
    Rejected(String),
    /// The delta codec refused (for example a table that was never sent).
    Delta(csrs_delta::Error),
}

impl From<Overflow> for Error {
    fn from(_: Overflow) -> Self {
        Error::Truncated
    }
}
impl From<csrs_delta::Error> for Error {
    fn from(e: csrs_delta::Error) -> Self {
        match e {
            csrs_delta::Error::Overflow(_) => Error::Truncated,
            e => Error::Delta(e),
        }
    }
}

/// A read that stopped: the command byte (`None` if not even that), where it started, the error.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub id: Option<u8>,
    pub start: usize,
    pub error: Error,
}

/// A message and its bit range in the buffer (`start` is the command byte).
#[derive(Clone, Debug, PartialEq)]
pub struct Located<T> {
    pub start: usize,
    pub end: usize,
    pub msg: T,
}

/// One step of an in-order read.
#[derive(Clone, Debug, PartialEq)]
pub enum Step<T> {
    Msg(Located<T>),
    /// Fewer than 8 bits are left (the engine's loop condition), or the engine stops here
    /// (after `svc_disconnect`, or a second `clc_move`). `ignored` counts the bits left unread
    /// beyond the final byte's padding.
    End { ignored: usize },
    Err(Failed),
}

/// Reads exactly `n` bytes into an array.
pub(crate) fn arr<const N: usize>(r: &mut BitReader) -> Result<[u8; N], Overflow> {
    let v = r.bytes(N)?;
    Ok(v.try_into().expect("length"))
}
