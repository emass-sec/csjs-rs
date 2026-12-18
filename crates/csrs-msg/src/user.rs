// SPDX-License-Identifier: GPL-3.0-or-later
//! User messages: the game library's own messages (`REG_USER_MSG`), registered at run time.
//!
//! - **Server** (`pfnRegUserMsg`, `engine/server/sv_game.c:3460-3509`): a name of at most 15
//!   characters and a size from -1 (variable) to 2048 get id `svc_lastmsg + i` (60 and up) in
//!   registration order; a known name keeps its id. Each registration reaches the client as
//!   `svc_usermessage`: byte id, word size (65535 for -1), string name (`SV_SendUserReg`, `:3446`).
//! - **Client** (`CL_LinkUserMessage`, `engine/client/dll_int/cl_game.c:956-990`): an empty name
//!   or an id of 59 or less is a `Host_Error`. A name already known (compared without case) takes
//!   the new id and size; otherwise the message is added, up to 197.
//! - **Body** (`CL_ParseUserMessage`, `cl_parse.c:2295-2374`): `ScreenShake` and `ScreenFade` are
//!   read by the engine itself, as 6 and 10 bytes, whatever size was registered; for the rest a
//!   variable size is a word before the body. **Kept engine behaviour, a defect:** a size of 2048
//!   or more is reported and the body is *not read*, so the bytes that follow are read as the next
//!   commands. The server allows fixed sizes up to 2048 (`pfnRegUserMsg`) and variable bodies up
//!   to 2048 bytes (`pfnMessageEnd`, `sv_game.c:2672-2684`), so a body of exactly 2048 bytes
//!   reaches it.
//!
//! The bodies are the game's business (the client DLL's `pfnHookUserMsg` handlers), so they are
//! kept as bytes.

use crate::Text;

pub const SVC_LASTMSG: u8 = 59;
pub const MAX_USER_MESSAGES: usize = 197;
pub const MAX_USERMSG_LENGTH: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    pub name: Vec<u8>,
    pub id: u8,
    /// -1: variable.
    pub size: i32,
}

/// The client's registry (`clgame.msg`).
#[derive(Clone, Debug, Default)]
pub struct UserMessages {
    pub list: Vec<Registration>,
}

impl UserMessages {
    /// `CL_LinkUserMessage`. The wire size is a word; 65535 means variable.
    pub fn link(&mut self, name: &Text, id: u8, wire_size: u16) -> Result<(), String> {
        if name.bytes.is_empty() {
            return Err("CL_LinkUserMessage: bad message name".into());
        }
        if id <= SVC_LASTMSG {
            return Err(format!("CL_LinkUserMessage: tried to hook a system message (id {id})"));
        }
        let size = if wire_size == u16::MAX { -1 } else { wire_size as i32 };
        // The engine keeps the name in a 32-byte field (`Q_strncpy`).
        let name: Vec<u8> = name.bytes.iter().copied().take(31).collect();
        if let Some(r) = self.list.iter_mut().find(|r| r.name.eq_ignore_ascii_case(&name)) {
            r.id = id;
            r.size = size;
            return Ok(());
        }
        if self.list.len() == MAX_USER_MESSAGES {
            return Err("CL_LinkUserMessage: MAX_USER_MESSAGES hit".into());
        }
        self.list.push(Registration { name, id, size });
        Ok(())
    }
    /// The first registration with this id, as `CL_ParseUserMessage` searches.
    pub fn by_id(&self, id: u8) -> Option<&Registration> {
        self.list.iter().find(|r| r.id == id)
    }
}
