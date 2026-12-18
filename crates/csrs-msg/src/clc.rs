// SPDX-License-Identifier: GPL-3.0-or-later
//! Client-to-server messages, protocol 49: the types, their writers, and the `clc_move` checksum.
//!
//! Ids: `engine/common/protocol.h:85-95`. Layouts: the server's readers
//! (`SV_ExecuteClientMessage` and the functions it calls, `engine/server/sv_client.c:3341-3752`,
//! `sv_custom.c:83-189`), checked against the client's writers. The reader is in
//! [`crate::server`].

use csrs_bitio::BitWriter;
use csrs_delta::codec::{self, Sent};
use csrs_delta::table::{TableId, Tables};

use crate::Text;

pub const BAD: u8 = 0;
pub const NOP: u8 = 1;
pub const MOVE: u8 = 2;
pub const STRINGCMD: u8 = 3;
pub const DELTA: u8 = 4;
pub const RESOURCELIST: u8 = 5;
pub const FILECONSISTENCY: u8 = 7;
pub const VOICEDATA: u8 = 8;
pub const REQUESTCVARVALUE: u8 = 9;
pub const REQUESTCVARVALUE2: u8 = 10;

/// `CMD_MASK` (`netchan.h:77-78`): the server drops a client sending this many commands or more.
pub const CMD_MASK: u32 = 63;

/// `clc_move` (`CL_WritePacket`, `cl_main.c:960-1002`; `SV_ParseClientMove`, `sv_client.c:3341`):
/// a checksum byte, packet loss, the number of backup and new commands, then all the commands,
/// each a delta from the one before, the first from zeros.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub checksum: u8,
    pub packet_loss: u8,
    pub numbackup: u8,
    pub newcmds: u8,
    /// Oldest first; the last `newcmds` are new.
    pub cmds: Vec<Vec<Sent>>,
    /// The decoded commands (`usercmd_t` bytes), as the server holds them before its own changes
    /// (splitting long commands, zeroing a frozen player's: `sv_pmove.c:911-920`,
    /// `sv_client.c:3398-3406`).
    pub decoded: Vec<Vec<u8>>,
}

/// One entry of `clc_resourcelist` (`CL_SendResourceList`, `cl_parse.c:758-780`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClcResource {
    pub name: Text,
    pub kind: u8,
    pub index: i16,
    pub download_size: i32,
    pub flags: u8,
    pub md5: Option<[u8; 16]>,
}

/// One reply of `clc_fileconsistency` (`CL_SendConsistencyInfo`, `cl_parse.c:1581-1692`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The first 4 bytes of the file's MD5, for a resource with all-zero `rguc_reserved`.
    Hash { index: u32, value: u32 },
    /// The model's mins and maxs as 12 + 12 bytes, otherwise.
    Bounds { index: u32, bounds: [u8; 24] },
}

/// One client-to-server message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clc {
    Nop,
    Move(Move),
    StringCmd(Text),
    Delta(u8),
    /// A short count and the resources. **Kept engine behaviour:** the server stops at a resource
    /// with a type above `t_world` or a size over 1 GiB (`sv_client.c:3494-3499`) and reads the rest
    /// as commands; `stopped` marks that.
    ResourceList { count: i16, resources: Vec<ClcResource>, stopped: bool },
    /// The replies, then either the 0 bit or, **kept engine behaviour**, the index of a reply the
    /// server could not place (out of range, or not a `RES_CHECKFILE` resource), after which it
    /// stops reading this message part and reads the rest as commands (`sv_custom.c:95-106`).
    FileConsistency { replies: Vec<Reply>, unplaced: Option<u32> },
    /// Loopback byte, frames, size, and the bytes; `None` when the size is negative or over 4096
    /// and the server read no bytes (`sv_client.c:3607-3625`, the same kind of defect as on the
    /// client side).
    VoiceData { loopback: u8, frames: u8, size: i16, data: Option<Vec<u8>> },
    CvarValue(Text),
    CvarValue2 { request_id: i32, name: Text, value: Text },
}

impl Clc {
    pub fn id(&self) -> u8 {
        match self {
            Clc::Nop => NOP,
            Clc::Move(_) => MOVE,
            Clc::StringCmd(_) => STRINGCMD,
            Clc::Delta(_) => DELTA,
            Clc::ResourceList { .. } => RESOURCELIST,
            Clc::FileConsistency { .. } => FILECONSISTENCY,
            Clc::VoiceData { .. } => VOICEDATA,
            Clc::CvarValue(_) => REQUESTCVARVALUE,
            Clc::CvarValue2 { .. } => REQUESTCVARVALUE2,
        }
    }
    pub fn name(&self) -> &'static str {
        name(self.id())
    }
}

pub fn name(id: u8) -> &'static str {
    match id {
        NOP => "clc_nop",
        MOVE => "clc_move",
        STRINGCMD => "clc_stringcmd",
        DELTA => "clc_delta",
        RESOURCELIST => "clc_resourcelist",
        FILECONSISTENCY => "clc_fileconsistency",
        VOICEDATA => "clc_voicedata",
        REQUESTCVARVALUE => "clc_requestcvarvalue",
        REQUESTCVARVALUE2 => "clc_requestcvarvalue2",
        _ => "clc_bad",
    }
}

/// Writes a message, command byte included, bit for bit as read. `t`: the server's tables.
pub fn write(w: &mut BitWriter, t: &Tables, m: &Clc) {
    w.write_byte(m.id() as i32);
    match m {
        Clc::Nop => {}
        Clc::Move(mv) => {
            for b in [mv.checksum, mv.packet_loss, mv.numbackup, mv.newcmds] {
                w.write_byte(b as i32);
            }
            for c in &mv.cmds {
                codec::write_sent(w, &t[TableId::UserCmd], c);
            }
        }
        Clc::StringCmd(s) | Clc::CvarValue(s) => s.write(w),
        Clc::Delta(d) => w.write_byte(*d as i32),
        Clc::ResourceList { count, resources, .. } => {
            w.write_short(*count as i32);
            for r in resources {
                r.name.write(w);
                w.write_byte(r.kind as i32);
                w.write_short(r.index as i32);
                w.write_long(r.download_size);
                w.write_byte(r.flags as i32);
                if let Some(h) = &r.md5 {
                    w.write_bytes(h);
                }
            }
        }
        Clc::FileConsistency { replies, unplaced } => {
            for r in replies {
                w.write_bit(true);
                match r {
                    Reply::Hash { index, value } => {
                        w.write_ubits(*index, 12);
                        w.write_ubits(*value, 32);
                    }
                    Reply::Bounds { index, bounds } => {
                        w.write_ubits(*index, 12);
                        w.write_bytes(bounds);
                    }
                }
            }
            match unplaced {
                Some(i) => {
                    w.write_bit(true);
                    w.write_ubits(*i, 12);
                }
                None => w.write_bit(false),
            }
        }
        Clc::VoiceData { loopback, frames, size, data } => {
            w.write_byte(*loopback as i32);
            w.write_byte(*frames as i32);
            w.write_short(*size as i32);
            if let Some(d) = data {
                w.write_bytes(d);
            }
        }
        Clc::CvarValue2 { request_id, name, value } => {
            w.write_long(*request_id);
            name.write(w);
            value.write(w);
        }
    }
}

fn crc32_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (i, e) in t.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *e = c;
    }
    t
}

/// CRC-32 (reflected, polynomial 0xEDB88320, initial and final XOR 0xFFFFFFFF): the engine's
/// `CRC32_Init`/`CRC32_ProcessBuffer`/`CRC32_Final` (`public/crclib.c`, `crclib.h:30-40`).
pub fn crc32(data: &[u8]) -> u32 {
    let t = crc32_table();
    !data.iter().fold(!0u32, |c, &b| t[((c as u8) ^ b) as usize] ^ (c >> 8))
}

/// `CRC32_BlockSequence` (`public/crclib.c:152-175`), the `clc_move` checksum: at most 60 bytes,
/// then 4 bytes of the CRC table itself picked by the sequence, CRC-32, low byte.
pub fn block_sequence_crc(base: &[u8], sequence: i32) -> u8 {
    let t = crc32_table();
    let seq = sequence.unsigned_abs() as usize;
    let mut buf: Vec<u8> = base[..base.len().min(60)].to_vec();
    let off = seq % 0x3FC;
    let mut le = [0u8; 8];
    le[..4].copy_from_slice(&t[off / 4].to_le_bytes());
    le[4..].copy_from_slice(&t[off / 4 + 1].to_le_bytes());
    buf.extend_from_slice(&le[off & 3..(off & 3) + 4]);
    crc32(&buf) as u8
}
