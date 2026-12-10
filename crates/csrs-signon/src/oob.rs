// SPDX-License-Identifier: GPL-3.0-or-later
//! Connectionless ("out-of-band") datagrams of the protocol 49 handshake: four `0xff` bytes, then
//! text (`Netchan_OutOfBandPrint`, `engine/common/net_chan.c:469-488`, which sends the formatted
//! text without its NUL).
//!
//! The receiver reads one line (`MSG_ReadStringLine`: up to a NUL, a newline or the end, with `%`
//! turned into `.`, `net_buffer.c:802-835`) and tokenizes it like a console command
//! ([`crate::cmd::tokenize`]). Parsing here follows that, so a datagram means what it means to the
//! engine. Each type also has the exact format its sender uses, so a parsed datagram can be
//! written back byte for byte; [`Other`](ClientOob::Other) keeps anything this module does not
//! type, so nothing is dropped silently.

use crate::cmd::tokenize;
use csrs_netchan::info::q_atoi;

pub const HEADER: [u8; 4] = [0xff; 4];
/// `PROTOCOL_VERSION` (`engine/common/protocol.h`).
pub const PROTOCOL_VERSION: i32 = 49;

/// Client to server (`engine/client/cl_main.c`), in the order of the handshake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientOob {
    /// A server-browser query, `info 49` (`cl_main.c:1880`).
    Info { protocol: i32 },
    /// `getchallenge steam\n`: always with `steam`, so a GoldSrc server also answers
    /// (`CL_SendGetChallenge`, `cl_main.c:1362-1368`). The Xash3D server ignores the argument.
    GetChallenge,
    /// `bandwidth <protocol> <size> <challenge>\n` (`CL_SendBandwidthTest`, `cl_main.c:1345-1360`).
    /// `challenge` is `None` when the third argument is empty: an older client, which the server
    /// answers with a challenge instead (`sv_client.c:874-880`).
    Bandwidth { protocol: i32, size: i32, challenge: Option<i32> },
    Connect(Connect),
    /// `connect` with fewer than four arguments, which the server refuses with "insufficient
    /// connection info" (`sv_client.c:334-338`). Kept whole.
    ConnectIncomplete(Vec<u8>),
    /// Anything else, kept whole (the bytes after the header).
    Other(Vec<u8>),
}

/// `connect <protocol> <challenge> "<protinfo>" "<userinfo>"\n` (`CL_SendConnectPacket`,
/// `cl_main.c:1238-1328`). The info strings are kept as sent; the keys the handshake uses are
/// read with [`csrs_netchan::info::value_for_key`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connect {
    pub protocol: i32,
    pub challenge: i32,
    pub protinfo: String,
    pub userinfo: String,
}

/// Server to client (`engine/server/sv_client.c`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerOob {
    /// `info\n<info string>`, or `info\n<host>: wrong version\n` (`SV_Info`, `sv_client.c:926-974`).
    Info(String),
    /// `challenge <n> <1|0>`: the second number asks for a bandwidth test (`SV_SendChallenge`,
    /// `sv_client.c:149-159`).
    Challenge { challenge: i32, bandwidth_test: bool },
    TestPacket(TestPacket),
    /// `client_connect <protinfo>` (`sv_client.c:502-511`); see [`csrs_netchan::cookie`].
    ClientConnect(String),
    /// `errormsg\n<text>` (`SV_RejectConnection`, `SV_KickPlayer`).
    ErrorMsg(String),
    /// `print\n<text>`.
    Print(String),
    /// `disconnect\n`: the end of a rejection (`S2C_REJECT`, `sv_client.c:223`).
    Reject,
    Other(Vec<u8>),
}

/// The bandwidth test datagram (`SV_GenerateTestPacket`, `sv_init.c:855-915`; `SV_TestBandWidth`,
/// `sv_client.c:861-905`): `testpacket\0`, a little-endian CRC, then the first bytes of the
/// server's `gfx.wad`, cut so the whole datagram has the size the client asked for.
///
/// The payload is game data: callers report its size and whether its CRC checks, never its bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct TestPacket {
    pub crc: u32,
    pub payload: Vec<u8>,
}

impl std::fmt::Debug for TestPacket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TestPacket {{ crc: {:#010x}, payload: {} bytes }}", self.crc, self.payload.len())
    }
}

/// The CRC the test uses: CRC-32 table updates from 0, **without** the usual initial and final
/// inversion ("intentional omit of CRC32_Init because of the client", `sv_init.c:903-905`; the
/// client the same, `cl_main.c:2575-2576`).
pub fn test_crc(bytes: &[u8]) -> u32 {
    crc32_update(0, bytes)
}

/// The table-driven CRC-32 update (`CRC32_ProcessBuffer`, `public/crclib.c`), reflected, polynomial
/// 0xEDB88320, with no inversion of its own.
pub fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { 0xEDB8_8320 ^ (crc >> 1) } else { crc >> 1 };
        }
    }
    crc
}

impl TestPacket {
    /// Size of the datagram: header, `testpacket\0`, the CRC and the payload.
    pub fn datagram_len(&self) -> usize {
        4 + b"testpacket\0".len() + 4 + self.payload.len()
    }
    /// Whether the client accepts it (`CL_HandleTestPacket`, `cl_main.c:2539-2600`): the datagram
    /// has the size it asked for, and the CRC matches the payload.
    pub fn passes(&self, asked: usize) -> bool {
        self.datagram_len() == asked && test_crc(&self.payload) == self.crc
    }
}

/// The text line of a datagram as the receiver reads it, `None` if it is not out-of-band.
pub fn line(datagram: &[u8]) -> Option<Vec<u8>> {
    let body = datagram.strip_prefix(&HEADER)?;
    let end = body.iter().position(|&c| c == 0 || c == b'\n').unwrap_or(body.len()).min(4095);
    Some(body[..end].iter().map(|&c| if c == b'%' { b'.' } else { c }).collect())
}

fn text(t: &[u8]) -> String {
    String::from_utf8_lossy(t).into_owned()
}

fn arg(toks: &[Vec<u8>], i: usize) -> String {
    toks.get(i).map(|t| text(t)).unwrap_or_default()
}

impl ClientOob {
    /// The server's reading (`SV_ConnectionlessPacket`, `sv_client.c:3205-3313`).
    pub fn parse(datagram: &[u8]) -> Option<ClientOob> {
        let l = line(datagram)?;
        let toks = tokenize(&l);
        let n = |i| q_atoi(&arg(&toks, i));
        let other = || ClientOob::Other(datagram[4..].to_vec());
        Some(match toks.first().map(Vec::as_slice) {
            Some(b"info") => ClientOob::Info { protocol: n(1) },
            Some(b"getchallenge") => ClientOob::GetChallenge,
            Some(b"bandwidth") => ClientOob::Bandwidth {
                protocol: n(1),
                size: n(2),
                challenge: toks.get(3).filter(|t| !t.is_empty()).map(|_| n(3)),
            },
            Some(b"connect") if toks.len() >= 5 => {
                ClientOob::Connect(Connect { protocol: n(1), challenge: n(2), protinfo: arg(&toks, 3), userinfo: arg(&toks, 4) })
            }
            Some(b"connect") => ClientOob::ConnectIncomplete(datagram[4..].to_vec()),
            _ => other(),
        })
    }

    /// The datagram the client's engine sends for this message.
    pub fn encode(&self) -> Vec<u8> {
        let body = match self {
            ClientOob::Info { protocol } => format!("info {protocol}").into_bytes(),
            ClientOob::GetChallenge => b"getchallenge steam\n".to_vec(),
            ClientOob::Bandwidth { protocol, size, challenge: Some(c) } => format!("bandwidth {protocol} {size} {c}\n").into_bytes(),
            ClientOob::Bandwidth { protocol, size, challenge: None } => format!("bandwidth {protocol} {size}\n").into_bytes(),
            ClientOob::Connect(c) => {
                format!("connect {} {} \"{}\" \"{}\"\n", c.protocol, c.challenge, c.protinfo, c.userinfo).into_bytes()
            }
            ClientOob::ConnectIncomplete(b) | ClientOob::Other(b) => b.clone(),
        };
        [&HEADER[..], &body].concat()
    }
}

impl ServerOob {
    /// The client's reading (`CL_ConnectionlessPacket`, `cl_main.c:2896-2990`).
    pub fn parse(datagram: &[u8]) -> Option<ServerOob> {
        let l = line(datagram)?;
        let toks = tokenize(&l);
        let rest = |skip: usize| text(&datagram[4 + skip..]);
        Some(match toks.first().map(Vec::as_slice) {
            Some(b"testpacket") => {
                let after = &datagram[4 + b"testpacket\0".len()..];
                if datagram.get(4 + 10) != Some(&0) || after.len() < 4 {
                    return Some(ServerOob::Other(datagram[4..].to_vec()));
                }
                ServerOob::TestPacket(TestPacket {
                    crc: u32::from_le_bytes(after[..4].try_into().unwrap()),
                    payload: after[4..].to_vec(),
                })
            }
            Some(b"challenge") => {
                ServerOob::Challenge { challenge: q_atoi(&arg(&toks, 1)), bandwidth_test: q_atoi(&arg(&toks, 2)) != 0 }
            }
            Some(b"client_connect") => ServerOob::ClientConnect(arg(&toks, 1)),
            // These three carry their text after the command line.
            Some(b"info") if datagram.get(8) == Some(&b'\n') => ServerOob::Info(rest(5)),
            Some(b"errormsg") if datagram.get(12) == Some(&b'\n') => ServerOob::ErrorMsg(rest(9)),
            Some(b"print") if datagram.get(9) == Some(&b'\n') => ServerOob::Print(rest(6)),
            Some(b"disconnect") if &datagram[4..] == b"disconnect\n" => ServerOob::Reject,
            _ => ServerOob::Other(datagram[4..].to_vec()),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let body = match self {
            ServerOob::Info(s) => format!("info\n{s}").into_bytes(),
            ServerOob::Challenge { challenge, bandwidth_test } => {
                format!("challenge {challenge} {}", *bandwidth_test as i32).into_bytes()
            }
            ServerOob::TestPacket(t) => [&b"testpacket\0"[..], &t.crc.to_le_bytes(), &t.payload].concat(),
            ServerOob::ClientConnect(p) => format!("client_connect {p}").into_bytes(),
            ServerOob::ErrorMsg(s) => format!("errormsg\n{s}").into_bytes(),
            ServerOob::Print(s) => format!("print\n{s}").into_bytes(),
            ServerOob::Reject => b"disconnect\n".to_vec(),
            ServerOob::Other(b) => b.clone(),
        };
        [&HEADER[..], &body].concat()
    }

    /// The datagrams of a refused connection, in order (`SV_RejectConnection`,
    /// `sv_client.c:211-224`).
    pub fn rejection(reason: &str) -> [ServerOob; 3] {
        let t = format!("^1Server was reject the connection:^7 {reason}");
        [ServerOob::ErrorMsg(t.clone()), ServerOob::Print(t), ServerOob::Reject]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for m in [
            ClientOob::Info { protocol: 49 },
            ClientOob::GetChallenge,
            ClientOob::Bandwidth { protocol: 49, size: 1400, challenge: Some(-7) },
            ClientOob::Bandwidth { protocol: 49, size: 1400, challenge: None },
            ClientOob::Connect(Connect { protocol: 49, challenge: 12, protinfo: "\\qport\\5".into(), userinfo: "\\name\\a b".into() }),
        ] {
            assert_eq!(ClientOob::parse(&m.encode()), Some(m));
        }
        let tp = TestPacket { crc: test_crc(&[1, 2, 3]), payload: vec![1, 2, 3] };
        assert!(tp.passes(4 + 11 + 4 + 3));
        assert!(!tp.passes(1400));
        for m in [
            ServerOob::Info("\\p\\49\\map\\x".into()),
            ServerOob::Challenge { challenge: -126, bandwidth_test: true },
            ServerOob::TestPacket(tp),
            ServerOob::ClientConnect("\\ext\\3\\cheats\\0\\challenge\\5".into()),
            ServerOob::ErrorMsg("Kicked with message:\nidle\n".into()),
            ServerOob::Print("hello".into()),
            ServerOob::Reject,
        ] {
            assert_eq!(ServerOob::parse(&m.encode()), Some(m));
        }
        let [e, p, r] = ServerOob::rejection("server is full\n");
        assert_eq!(e.encode()[4..], b"errormsg\n^1Server was reject the connection:^7 server is full\n"[..]);
        assert_eq!(p.encode()[4..12], b"print\n^1"[..]);
        assert_eq!(r, ServerOob::Reject);
    }

    #[test]
    fn read_like_the_engine() {
        // A percent sign is read as a dot; the line stops at a newline.
        assert_eq!(line(b"\xff\xff\xff\xffa%b\nc").unwrap(), b"a.b");
        // Unknown commands are kept, not dropped.
        assert_eq!(ClientOob::parse(b"\xff\xff\xff\xffrcon x"), Some(ClientOob::Other(b"rcon x".to_vec())));
        // `connect` with too few arguments is the server's "insufficient connection info".
        assert!(matches!(ClientOob::parse(b"\xff\xff\xff\xffconnect 49 1 \"\""), Some(ClientOob::ConnectIncomplete(_))));
        assert_eq!(ClientOob::parse(b"\x00\x00\x00\x00x"), None);
        // The standard CRC-32 check value is the inverted register: 0xCBF43926.
        assert_eq!(!crc32_update(!0, b"123456789"), 0xCBF4_3926);
    }
}
