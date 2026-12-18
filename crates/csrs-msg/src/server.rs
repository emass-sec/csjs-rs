// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading client messages in order, as the server does (`SV_ExecuteClientMessage`,
//! `engine/server/sv_client.c:3674-3752`).
//!
//! The loop: while at least 8 bits are left, read a command byte and its body. Context:
//! - usercmds are read with the server's own delta tables (from its `delta.lst`);
//! - `clc_fileconsistency` replies are laid out by the server's resource list: a resource with
//!   all-zero `rguc_reserved` answers with a 32-bit hash, others with 24 bytes of bounds, and only
//!   `RES_CHECKFILE` resources may answer (`SV_ParseConsistencyResponse`, `sv_custom.c:83-189`).
//!   Both facts reach the client in `svc_resourcelist` (the reserved bytes are sent when not zero,
//!   and the consistency list names exactly the `RES_CHECKFILE` resources, `sv_custom.c:243-279`),
//!   so [`ServerState::learn_resources`] takes them from there.
//!
//! The server stops at a second `clc_move` in one message (`sv_client.c:3722`, "someone is trying
//! to cheat") and so does this reader. It also stops when a `clc_stringcmd` disconnects the client;
//! that depends on the command's effect and is not modelled.

use csrs_bitio::BitReader;
use csrs_delta::codec;
use csrs_delta::{layout, StructId, Tables};

use crate::clc::*;
use crate::svc::ResourceList;
use crate::{arr, Error, Failed, Located, Step, Text};

/// The server's view of one resource, as far as consistency replies need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResInfo {
    /// `RES_CHECKFILE`.
    pub check: bool,
    /// `rguc_reserved` is not all zero.
    pub reserved: bool,
}

#[derive(Clone, Debug)]
pub struct ServerState {
    pub tables: Tables,
    pub resources: Option<Vec<ResInfo>>,
    move_issued: bool,
    stopped: bool,
}

impl ServerState {
    pub fn new(tables: Tables) -> Self {
        ServerState { tables, resources: None, move_issued: false, stopped: false }
    }

    /// The resource list the server sent this client.
    pub fn learn_resources(&mut self, l: &ResourceList) {
        let checked = l.checked();
        self.resources = Some(
            l.resources
                .iter()
                .enumerate()
                .map(|(i, r)| ResInfo { check: checked.contains(&(i as u32)), reserved: r.reserved.is_some() })
                .collect(),
        );
    }

    /// Before each message from the client.
    pub fn begin(&mut self) {
        self.move_issued = false;
        self.stopped = false;
    }

    pub fn read(&mut self, r: &mut BitReader) -> Step<Clc> {
        if self.stopped || r.bits_left() < 8 {
            let left = r.bits_left();
            return Step::End { ignored: if self.stopped { left } else { 0 } };
        }
        let start = r.pos();
        let Ok(id) = r.byte() else { return Step::End { ignored: 0 } };
        if id == MOVE && self.move_issued {
            self.stopped = true;
            r.seek(start).expect("in range");
            return Step::End { ignored: r.bits_left() };
        }
        match self.body(r, id) {
            Ok(msg) => Step::Msg(Located { start, end: r.pos(), msg }),
            Err(error) => {
                self.stopped = true;
                Step::Err(Failed { id: Some(id), start, error })
            }
        }
    }

    pub fn read_all(&mut self, r: &mut BitReader) -> (Vec<Located<Clc>>, Option<Failed>, usize) {
        let mut out = Vec::new();
        loop {
            match self.read(r) {
                Step::Msg(m) => out.push(m),
                Step::End { ignored } => return (out, None, ignored),
                Step::Err(f) => return (out, Some(f), r.bits_left()),
            }
        }
    }

    fn body(&mut self, r: &mut BitReader, id: u8) -> Result<Clc, Error> {
        Ok(match id {
            NOP => Clc::Nop,
            DELTA => Clc::Delta(r.byte()?),
            MOVE => {
                self.move_issued = true;
                let (checksum, packet_loss, numbackup, newcmds) = (r.byte()?, r.byte()?, r.byte()?, r.byte()?);
                let total = numbackup as u32 + newcmds as u32;
                if total >= CMD_MASK {
                    return Err(Error::Rejected(format!("SV_ParseClientMove: too many commands ({total})")));
                }
                let mut from = vec![0; layout(StructId::UserCmd).size];
                let (mut cmds, mut decoded) = (Vec::new(), Vec::new());
                for _ in 0..total {
                    let mut to = Vec::new();
                    cmds.push(codec::read_usercmd(r, &self.tables, &from, &mut to)?);
                    decoded.push(to.clone());
                    from = to;
                }
                Clc::Move(Move { checksum, packet_loss, numbackup, newcmds, cmds, decoded })
            }
            STRINGCMD => Clc::StringCmd(Text::read(r)?),
            RESOURCELIST => {
                let count = r.short()?;
                let mut resources = Vec::new();
                let mut stopped = false;
                for _ in 0..count.max(0) {
                    let name = Text::read(r)?;
                    let kind = r.byte()?;
                    let index = r.short()?;
                    let download_size = r.long()?;
                    let flags = r.byte()?;
                    let md5 = if flags & crate::svc::RES_CUSTOM != 0 { Some(arr::<16>(r)?) } else { None };
                    resources.push(ClcResource { name, kind, index, download_size, flags, md5 });
                    // t_world is 6 (custom.h:34).
                    if kind > 6 || download_size > 1024 * 1024 * 1024 {
                        stopped = true;
                        break;
                    }
                }
                Clc::ResourceList { count, resources, stopped }
            }
            FILECONSISTENCY => {
                let res = self.resources.as_ref().ok_or(Error::NoContext("svc_resourcelist (the server's resources)"))?;
                let mut replies = Vec::new();
                let mut unplaced = None;
                while r.bit()? {
                    let index = r.ubits(12)?;
                    let Some(info) = res.get(index as usize).filter(|i| i.check) else {
                        unplaced = Some(index);
                        break;
                    };
                    replies.push(if info.reserved { Reply::Bounds { index, bounds: arr::<24>(r)? } } else { Reply::Hash { index, value: r.ubits(32)? } });
                }
                Clc::FileConsistency { replies, unplaced }
            }
            VOICEDATA => {
                let (loopback, frames, size) = (r.byte()?, r.byte()?, r.short()?);
                // `const uint size = MSG_ReadShort( msg )`: a negative size is huge.
                let data = if (0..=4096).contains(&size) { Some(r.bytes(size as usize)?) } else { None };
                Clc::VoiceData { loopback, frames, size, data }
            }
            REQUESTCVARVALUE => Clc::CvarValue(Text::read(r)?),
            REQUESTCVARVALUE2 => Clc::CvarValue2 { request_id: r.long()?, name: Text::read(r)?, value: Text::read(r)? },
            _ => return Err(Error::Bad),
        })
    }
}
