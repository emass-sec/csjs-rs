// SPDX-License-Identifier: GPL-3.0-or-later
//! Messages from the game and the engine to clients (S4 task 5c): user messages, light styles, sounds, and the
//! routing every one of them goes through (`SV_Multicast`, `sv_game.c:350-460`).
//!
//! **Where a message goes.** Each client has two engine-side buffers: `reliable` (what C writes straight into
//! `netchan.message`) and `datagram` (`cl->datagram`, appended to the client's next snapshot). The server has three
//! shared ones: `signon` (`MSG_INIT` while loading; sent to every client at `spawn`), `reliable_datagram` and
//! `datagram` (copied to every connected client at the start of the send phase, `SV_UpdateToReliableMessages`). The
//! transport layer ([`crate::net::NetServer`]) moves a client's `reliable` bits into its netchan, in order, before it
//! writes anything of its own, so reliable ordering is the order the engine wrote in.
//!
//! **Who receives.** Free and zombie slots never; a slot that is connected but not yet spawned only reliable
//! engine messages (never user messages, never unreliable ones); fake clients (no transport) nothing. `PVS` and
//! `PAS` destinations test the receiver's view origin (its entity's origin, not the eye) against the plain PVS of
//! the message's point or its fat PAS.

use csrs_bitio::BitWriter;
use csrs_game::{ClientId, Dest, EngineError, EntFlags, EntityId, EntityStore, MsgArg, MsgSize, Record, SetKind, UserMsgId, Vec3};
use csrs_world::vis::VisSet;

use crate::{Engine, SoundEvent, State};

/// `svc_lastmsg`: user messages are numbered from 60 (`svc_lastmsg + 1`).
pub const SVC_LASTMSG: u8 = 59;
/// `MAX_USER_MESSAGES`.
pub const MAX_USER_MESSAGES: usize = 197;
/// `MAX_LIGHTSTYLES`.
pub const MAX_LIGHTSTYLES: usize = 256;
/// `MAX_MULTICAST`, `MAX_DATAGRAM`, `MAX_INIT_MSG` (`common/net_ws.h:34-41`).
pub const MAX_MULTICAST: usize = 8192;
pub const MAX_DATAGRAM: usize = 16384;
pub const MAX_INIT_MSG: usize = 0x30000;
/// `svc_temp_entity`: the one engine message a game sends through `MessageBegin` with a size word.
pub const SVC_TEMP_ENTITY: u8 = 23;
/// `svc_finale` and `svc_cutscene`: an empty one gets a null string (`sv_game.c:2690-2694`).
const SVC_FINALE: u8 = 31;
const SVC_CUTSCENE: u8 = 34;

/// One registered user message (`sv_user_message_t`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMsg {
    pub name: String,
    pub number: u8,
    /// -1: variable.
    pub size: i32,
}

/// A light style (`sv.lightstyles[i]`): an empty pattern is unused.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightStyle {
    pub pattern: String,
    pub time: f32,
}

/// The engine's destinations (`MSG_*` with the reliable `_R` variants); a client by slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum To {
    Init,
    All,
    Broadcast,
    Pas { reliable: bool },
    Pvs { reliable: bool },
    One { client: usize, reliable: bool },
}

/// The connection state the router needs (`cl->state`), kept by the transport layer through
/// [`Engine::set_net_state`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetState {
    /// No transport client: a free slot, or a fake client.
    #[default]
    Free,
    Zombie,
    /// `cs_connected`: sign-on in progress (`new` through `spawn`).
    Connected,
    /// `cs_spawned`: after `begin`.
    Spawned,
}

/// A fresh buffer of `bytes` capacity.
pub(crate) fn buffer(bytes: usize) -> BitWriter {
    BitWriter::new(bytes)
}

/// Appends the meaningful bits of `src` to `dst` (`MSG_WriteBits( dst, MSG_GetData( src ), MSG_GetNumBitsWritten( src ))`).
pub(crate) fn append(dst: &mut BitWriter, src: &BitWriter) {
    let bits = src.pos();
    if bits > 0 {
        dst.write_bits(&src.data()[..bits.div_ceil(8)], bits);
    }
}

/// `MSG_GetNumBytesLeft`.
pub(crate) fn bytes_left(w: &BitWriter) -> usize {
    (w.capacity_bits() / 8).saturating_sub(w.bytes_written())
}

/// The bytes a game's `Write*` calls produce, and their count as `msg_realsize` counts them. `None` when a
/// `WriteEntity` names an entity outside the map (the C engine stops the server: `Host_Error`).
pub(crate) fn encode_args(args: &[MsgArg], num_entities: usize) -> Option<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    for a in args {
        match a {
            MsgArg::Byte(v) => out.push(if *v == -1 { 0xFF } else { *v as u8 }),
            MsgArg::Char(v) => out.push(*v as i8 as u8),
            MsgArg::Short(v) => out.extend_from_slice(&(*v as i16).to_le_bytes()),
            MsgArg::Long(v) => out.extend_from_slice(&v.to_le_bytes()),
            // `(int)(v * 256 / 360) & 255`, in float as the C expression is (a float times an int).
            MsgArg::Angle(v) => out.push((((*v * 256.0) / 360.0) as i32 & 255) as u8),
            // `MSG_WriteCoord` without `ENGINE_WRITE_LARGE_COORD`: a short of `(int)(v * 8)`.
            MsgArg::Coord(v) => out.extend_from_slice(&(((*v * 8.0) as i32) as i16).to_le_bytes()),
            MsgArg::String(s) => {
                let n = s.iter().position(|&b| b == 0).unwrap_or(s.len());
                out.extend_from_slice(&s[..n]);
                out.push(0);
            }
            MsgArg::Entity(e) => {
                if usize::from(*e) >= num_entities {
                    return None;
                }
                out.extend_from_slice(&(*e as i16).to_le_bytes());
            }
        }
    }
    let n = out.len();
    Some((out, n))
}

impl<S: EntityStore> Engine<S> {
    /// `pfnRegUserMsg` (`sv_game.c:3460-3510`).
    pub(crate) fn register_user_msg(&mut self, name: &str, size: MsgSize) -> Result<UserMsgId, EngineError> {
        if name.is_empty() || name.len() >= 32 {
            return Err(EngineError::BadMessage);
        }
        let size = match size {
            MsgSize::Variable => -1,
            MsgSize::Fixed(n) if usize::from(n) > csrs_game::net::MAX_USERMSG_LENGTH => return Err(EngineError::BadMessage),
            MsgSize::Fixed(n) => i32::from(n),
        };
        if let Some(m) = self.user_msgs.iter().find(|m| m.name == name) {
            return Ok(UserMsgId(m.number));
        }
        if self.user_msgs.len() + 1 >= MAX_USER_MESSAGES {
            return Err(EngineError::BadMessage);
        }
        let number = SVC_LASTMSG + 1 + self.user_msgs.len() as u8;
        let m = UserMsg { name: name.to_owned(), number, size };
        if self.state == State::Active {
            // `SV_SendUserReg` to everyone.
            let mut w = buffer(MAX_MULTICAST);
            write_user_reg(&mut w, &m);
            self.multicast(To::All, None, &w, false, None);
        }
        self.user_msgs.push(m);
        Ok(UserMsgId(number))
    }

    /// `pfnMessageBegin` … `pfnMessageEnd` (`sv_game.c:2509-2706`) for one message.
    pub(crate) fn user_message(&mut self, dest: Dest, id: UserMsgId, args: &[MsgArg]) {
        // The message's registration. Any engine message number (up to `svc_lastmsg`) is a system message, sent as
        // the game wrote it with no size check, `svc_temp_entity` with a size word (`sv_game.c:2523-2541`); C's
        // rewrite of `svc_goldsrc_spawnstaticsound` needs `-bugcomp`, which the C server is not started with. Else
        // a registered user message. (`None`: a system message with no size word.)
        let system = id.0 <= SVC_LASTMSG;
        let (name, size) = if id.0 == SVC_TEMP_ENTITY {
            ("svc_temp_entity".to_owned(), -1)
        } else if system {
            (format!("svc {}", id.0), 0)
        } else if let Some(m) = self.user_msgs.iter().find(|m| m.number == id.0) {
            (m.name.clone(), m.size)
        } else {
            self.messages.push(format!("MessageBegin: tried to send unregistered message {}", id.0));
            return;
        };
        let Some((body, realsize)) = encode_args(args, self.num_entities) else {
            self.messages.push(format!("MessageEnd: {name} names an entity outside the map"));
            return;
        };
        if size == -1 && realsize > csrs_game::net::MAX_USERMSG_LENGTH {
            self.messages.push(format!("MessageEnd: {name} too long (more than 2048 bytes)"));
            return;
        }
        if !system && size != -1 && size as usize != realsize {
            self.messages.push(format!("MessageEnd: {name} expected {size} bytes, it written {realsize}. Ignored."));
            return;
        }
        let mut w = buffer(MAX_MULTICAST);
        w.write_byte(i32::from(id.0));
        if size == -1 {
            w.write_word(realsize as i32);
        }
        w.write_bytes(&body);
        if (id.0 == SVC_FINALE || id.0 == SVC_CUTSCENE) && realsize == 0 {
            w.write_byte(0);
        }
        if w.overflowed() {
            self.messages.push(format!("MessageEnd: {name} has overflow multicast buffer"));
            return;
        }
        // A null origin vector is no origin (`VectorIsNull`), and a PVS/PAS message without one goes nowhere.
        let point = |o: Vec3| (o != [0.0; 3]).then_some(o);
        let (to, origin) = match dest {
            Dest::Broadcast => (To::Broadcast, None),
            Dest::All => (To::All, None),
            Dest::Init => (To::Init, None),
            Dest::One(c) => (To::One { client: usize::from(c.0), reliable: true }, None),
            Dest::OneUnreliable(c) => (To::One { client: usize::from(c.0), reliable: false }, None),
            Dest::Pvs { origin, reliable } => (To::Pvs { reliable }, point(origin)),
            Dest::Pas { origin, reliable } => (To::Pas { reliable }, point(origin)),
        };
        if matches!(to, To::Pvs { .. } | To::Pas { .. }) && origin.is_none() {
            return;
        }
        self.multicast(to, origin, &w, true, None);
    }

    /// `SV_Multicast`. `filter`: the client whose movement made the message (`SND_FILTER_CLIENT`), skipped when it
    /// predicts movement.
    pub(crate) fn multicast(&mut self, to: To, origin: Option<Vec3>, msg: &BitWriter, usermessage: bool, filter: Option<usize>) {
        if self.state == State::Dead {
            return;
        }
        let (reliable, mask, range): (bool, Option<VisSet>, core::ops::Range<usize>) = match to {
            To::Init if self.state == State::Loading => {
                append(&mut self.signon, msg);
                return;
            }
            To::Init | To::All => (true, None, 0..self.clients.len()),
            To::Broadcast => (false, None, 0..self.clients.len()),
            To::Pas { reliable } => {
                let Some(o) = origin else { return };
                // The fat PAS around the point; full in single player ("GoldSource not using PHS for singleplayer").
                let set = match self.world.as_ref() {
                    Some(w) => w.fat_set(o, SetKind::Pas, self.settings.novis || self.settings.max_clients == 1).ok(),
                    None => None,
                };
                (reliable, set, 0..self.clients.len())
            }
            To::Pvs { reliable } => {
                let Some(o) = origin else { return };
                let set = self.world.as_ref().and_then(|w| w.pvs_for_point(o).ok().flatten());
                (reliable, set, 0..self.clients.len())
            }
            To::One { client, reliable } => {
                if client >= self.clients.len() || !self.in_use(client + 1) {
                    return;
                }
                (reliable, None, client..client + 1)
            }
        };
        for ci in range {
            let st = self.clients[ci].net.state;
            if matches!(st, NetState::Free | NetState::Zombie) {
                continue;
            }
            if st != NetState::Spawned && (!reliable || usermessage) {
                continue;
            }
            if !self.in_use(ci + 1) {
                continue;
            }
            if filter == Some(ci) && self.clients[ci].net.predict_movement {
                continue;
            }
            if let Some(m) = &mask {
                if !self.client_sees(ci, m) {
                    continue;
                }
            }
            let net = &mut self.clients[ci].net;
            if reliable {
                append(&mut net.reliable, msg);
            } else {
                append(&mut net.datagram, msg);
            }
        }
    }

    /// `SV_CheckClientVisiblity` (`sv_game.c:300-333`): the leaf of the client's view entity's (or its own) origin
    /// is in the set. (Portal cameras are not offered.)
    pub(crate) fn client_sees(&self, ci: usize, mask: &VisSet) -> bool {
        let i = self.clients[ci].net.view_entity.filter(|&v| self.in_use(v)).unwrap_or(ci + 1);
        let org = self.rec(i).origin();
        match self.world.as_ref().map(|w| w.point_cluster(org)) {
            Some(Ok(cluster)) => mask.contains(cluster),
            _ => true,
        }
    }

    /// `pfnLightStyle` → `SV_SetLightStyle(style, pattern, 0.0)` (`sv_world.c:1585-1603`).
    pub(crate) fn set_light_style(&mut self, style: u8, pattern: &str) {
        let style = usize::from(style);
        if style >= MAX_LIGHTSTYLES {
            return;
        }
        let mut p = pattern.to_owned();
        p.truncate(255);
        self.light_styles[style] = LightStyle { pattern: p, time: 0.0 };
        if self.state != State::Active {
            return;
        }
        let ls = &self.light_styles[style];
        let m = csrs_msg::svc::Svc::LightStyle { style: style as u8, pattern: csrs_msg::Text::new(ls.pattern.as_bytes()), time: ls.time };
        if let Some(t) = self.tables.as_ref() {
            csrs_msg::svc::write(&mut self.reliable_datagram, t, &m);
        }
    }

    /// `SV_StartSound` (`sv_game.c:2034-2068`) with `SV_BuildSoundMsg` (`:1927-2025`): the sound is queued for
    /// observers ([`Engine::sound_events`]) and multicast — reliably to the clients that can hear the entity's
    /// centre (`MSG_PAS_R`; `MSG_ALL` for `CHAN_STATIC`, `SND_STOP` or a single-player server; the sign-on for
    /// `SND_SPAWNING`).
    pub(crate) fn start_sound(&mut self, ev: SoundEvent, filter: Option<ClientId>) {
        let Some(i) = self.resolve(ev.ent) else { return };
        let r = self.rec(i);
        let (mins, maxs, o) = (r.mins(), r.maxs(), r.origin());
        let origin = [o[0] + (mins[0] + maxs[0]) * 0.5, o[1] + (mins[1] + maxs[1]) * 0.5, o[2] + (mins[2] + maxs[2]) * 0.5];
        let mut flags = ev.flags as u32;
        if filter.is_some() {
            flags |= snd::FILTER_CLIENT;
        }
        let to = if flags & snd::SPAWNING != 0 {
            To::Init
        } else if ev.channel == snd::CHAN_STATIC || self.settings.max_clients <= 1 || flags & snd::STOP != 0 {
            To::All
        } else {
            To::Pas { reliable: true }
        };
        let filter_ci = (flags & snd::FILTER_CLIENT != 0).then_some(filter).flatten().map(|c| usize::from(c.0));
        let built = self.sound_msg(i as u32, ev.channel, &ev.sample, ev.volume, ev.attenuation, flags, ev.pitch, origin);
        self.sound_out.push(ev);
        if let Some(w) = built {
            self.multicast(to, Some(origin), &w, false, filter_ci);
        }
    }

    /// `pfnEmitAmbientSound` (`sv_game.c:2072-2089`): `SND_SPAWNING` while loading, which sends it in the sign-on,
    /// else to everyone (always for `SND_STOP`); `CHAN_STATIC` at `pos`, on the entity's slot, or the world's (0) for
    /// an invalid one. Not queued for observers: it belongs to no entity's sound channel.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ambient_sound(&mut self, ent: Option<EntityId>, pos: Vec3, sample: &str, volume: f32, attenuation: f32, flags: i32, pitch: i32) {
        let mut flags = flags as u32;
        if self.state == State::Loading {
            flags |= snd::SPAWNING;
        }
        let to = if flags & snd::SPAWNING != 0 && flags & snd::STOP == 0 { To::Init } else { To::All };
        let index = ent.and_then(|e| self.resolve(e)).map_or(0, |i| i as u32);
        if let Some(w) = self.sound_msg(index, snd::CHAN_STATIC, sample, volume, attenuation, flags, pitch, pos) {
            self.multicast(to, Some(pos), &w, false, None);
        }
    }

    /// `SV_BuildSoundMsg` (`sv_game.c:1927-2025`): clamps, the sample's index (or a sentence number), the optional
    /// bytes, the entity and the position; `None` when it writes nothing (no sample, not precached) or the message is
    /// `svc_restoresound`, which carries a playing position only a saved game has.
    #[allow(clippy::too_many_arguments)]
    fn sound_msg(&mut self, entity: u32, channel: i32, sample: &str, volume: f32, attenuation: f32, mut flags: u32, pitch: i32, origin: Vec3) -> Option<BitWriter> {
        const MAX_SOUNDS_NONSENTENCE: i32 = 2048;
        let vol = ((volume * 255.0) as i32).clamp(0, 255);
        let attn = attenuation.clamp(0.0, 4.0);
        let mut chan = channel.clamp(0, 7);
        let pitch = pitch.clamp(0, 255);
        if sample.is_empty() {
            self.messages.push("SV_BuildSoundMsg: passed NULL sample".into());
            return None;
        }
        let digits = |s: &str| s.as_bytes().first().is_some_and(u8::is_ascii_digit);
        let index = if let Some(n) = sample.strip_prefix('!').filter(|s| digits(s)) {
            let n = csrs_netchan::info::q_atoi(n);
            if n >= MAX_SOUNDS_NONSENTENCE {
                flags |= snd::SENTENCE | snd::SEQUENCE;
                n - MAX_SOUNDS_NONSENTENCE
            } else {
                flags |= snd::SENTENCE;
                n
            }
        } else if let Some(n) = sample.strip_prefix('#').filter(|s| digits(s)) {
            flags |= snd::SENTENCE | snd::SEQUENCE;
            csrs_netchan::info::q_atoi(n)
        } else {
            if sample.starts_with('*') {
                chan = snd::CHAN_STREAM;
            }
            match self.sounds.iter().position(|s| s.eq_ignore_ascii_case(sample)).filter(|&k| k > 0) {
                Some(k) => k as i32,
                None => {
                    self.messages.push(format!("SV_StartSound: {sample} not precached"));
                    return None;
                }
            }
        };
        let restore = flags & snd::RESTORE_POSITION != 0;
        if vol != 255 {
            flags |= snd::VOLUME;
        }
        if attn != 0.0 {
            flags |= snd::ATTENUATION;
        }
        if pitch != 100 {
            flags |= snd::PITCH;
        }
        flags &= !(snd::RESTORE_POSITION | snd::FILTER_CLIENT | snd::SPAWNING);
        if restore {
            return None;
        }
        let coord = |v: f32| ((v * 8.0) as i32) as i16;
        let snd = csrs_msg::svc::Sound {
            flags,
            sound: index as u32,
            channel: chan as u32,
            volume: (flags & snd::VOLUME != 0).then_some(vol as u8),
            attenuation: (flags & snd::ATTENUATION != 0).then_some((attn * 64.0).min(255.0) as u8),
            pitch: (flags & snd::PITCH != 0).then_some(pitch as u8),
            entity,
            origin: [coord(origin[0]), coord(origin[1]), coord(origin[2])],
            restore: None,
        };
        let t = self.tables.as_ref()?;
        let mut w = buffer(MAX_MULTICAST);
        csrs_msg::svc::write(&mut w, t, &csrs_msg::svc::Svc::Sound(snd));
        Some(w)
    }
}

/// The sound flags and channels (`common/const.h`).
pub(crate) mod snd {
    pub const VOLUME: u32 = 1 << 0;
    pub const ATTENUATION: u32 = 1 << 1;
    pub const SEQUENCE: u32 = 1 << 2;
    pub const PITCH: u32 = 1 << 3;
    pub const SENTENCE: u32 = 1 << 4;
    pub const STOP: u32 = 1 << 5;
    pub const SPAWNING: u32 = 1 << 8;
    pub const FILTER_CLIENT: u32 = 1 << 11;
    pub const RESTORE_POSITION: u32 = 1 << 12;
    pub const CHAN_STREAM: i32 = 5;
    pub const CHAN_STATIC: i32 = 6;
}

/// `SV_SendUserReg` (`sv_game.c:3446-3452`): number, size as a word (-1 is 0xFFFF), name.
pub(crate) fn write_user_reg(w: &mut BitWriter, m: &UserMsg) {
    w.write_byte(i32::from(csrs_msg::svc::USERMESSAGE));
    w.write_byte(i32::from(m.number));
    w.write_word(m.size & 0xFFFF);
    w.write_string(m.name.as_bytes());
}

/// `FL_CUSTOMENTITY` on a record: a beam.
pub(crate) fn is_beam<R: Record + ?Sized>(r: &R) -> bool {
    r.flags().contains(EntFlags::CUSTOMENTITY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writers_encode_as_the_engine_does() {
        let (b, n) = encode_args(&[MsgArg::Byte(-1), MsgArg::Char(-2), MsgArg::Short(70000), MsgArg::Angle(90.0), MsgArg::Coord(-1.3), MsgArg::String(b"hi\0x".to_vec())], 10).unwrap();
        assert_eq!(b, [0xFF, 0xFE, 0x70, 0x11, 64, 0xF6, 0xFF, b'h', b'i', 0]);
        assert_eq!(n, 10);
        assert!(encode_args(&[MsgArg::Entity(10)], 10).is_none());
        assert_eq!(encode_args(&[MsgArg::Angle(-90.0)], 1).unwrap().0, [192]);
    }
}
