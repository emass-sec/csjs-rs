// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading server messages in order, as the client does (`CL_ParseServerMessage`,
//! `engine/client/parse/cl_parse.c:2611-2753`).
//!
//! The loop: while at least 8 bits are left, read a command byte and its body. The body layouts
//! that need context:
//! - `svc_deltatable` changes the tables later messages are read with (a table sent after the
//!   tables were finalized starts a new set: `Delta_ParseTableField`, `net_encode.c:617-660`).
//! - `svc_deltamovevars` and `svc_spawnbaseline` finalize the tables first (`Delta_InitClient`,
//!   `cl_parse.c:240`, `:1225`).
//! - `svc_serverdata` gives `maxclients` and `max_edicts` (which entities are players, the frame
//!   ring), and resets the frame state (`CL_ClearState`).
//! - `svc_clientdata` and the packet entities are deltas against earlier frames
//!   ([`csrs_delta::snapshot::Client`]); their time base is the last `svc_time`.
//! - `svc_clientdata` has no body for a spectator (after `svc_hltv` `HLTV_ACTIVE`).
//! - `svc_voicedata` depends on `maxclients` (see [`crate::svc::VoiceData`]).
//! - User message ids and sizes come from `svc_usermessage` ([`crate::user`]).
//!
//! After `svc_disconnect` the client stops (`Host_AbortCurrentFrame`), and so does this reader.

use csrs_bitio::BitReader;
use csrs_delta::codec::{self, DeltaType, MAX_ENTITY_BITS};
use csrs_delta::snapshot::Client;
use csrs_delta::table::{read_table_field, ClientTables, TableError};
use csrs_delta::{layout, StructId};

use crate::svc::{self, *};
use crate::user::{UserMessages, MAX_USERMSG_LENGTH, SVC_LASTMSG};
use crate::{arr, Error, Failed, Located, Step, Text};

/// What the client knows while reading server messages.
#[derive(Clone, Debug)]
pub struct ClientState {
    pub tables: ClientTables,
    pub user: UserMessages,
    pub serverdata: Option<ServerData>,
    /// Frames, baselines, statics; created by `svc_serverdata`.
    pub frames: Option<Client>,
    /// The movevars as decoded from the wire (`clgame.oldmovevars` before the client's own
    /// adjustments of `wateralpha` and `features`, which depend on the map and the engine and do
    /// not change any later layout).
    pub movevars: Vec<u8>,
    /// The last `svc_time` (`cl.mtime[0]`), the time base of clientdata and entity deltas.
    pub time: f32,
    /// Set by `svc_hltv` `HLTV_ACTIVE` (`cls.spectator`).
    pub spectator: bool,
    stopped: bool,
}

impl Default for ClientState {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientState {
    pub fn new() -> Self {
        ClientState {
            tables: ClientTables::default(),
            user: UserMessages::default(),
            serverdata: None,
            frames: None,
            movevars: vec![0; layout(StructId::MoveVars).size],
            time: 0.0,
            spectator: false,
            stopped: false,
        }
    }

    /// Before each message the netchan hands over (a packet's message, then each reassembled
    /// fragment buffer, in the engine's order): the netchan's incoming sequence, which names the
    /// frame slot.
    pub fn begin(&mut self, incoming_sequence: u32) {
        self.stopped = false;
        if let Some(f) = &mut self.frames {
            f.incoming_sequence = incoming_sequence as i32;
        }
    }

    /// Reads the next message.
    pub fn read(&mut self, r: &mut BitReader) -> Step<Svc> {
        if self.stopped || r.bits_left() < 8 {
            let left = r.bits_left();
            return Step::End { ignored: if self.stopped { left } else { 0 } };
        }
        let start = r.pos();
        let id = match r.byte() {
            Ok(b) => b,
            Err(_) => return Step::End { ignored: 0 },
        };
        match self.body(r, id) {
            Ok(msg) => {
                if matches!(msg, Svc::Disconnect) {
                    self.stopped = true;
                }
                Step::Msg(Located { start, end: r.pos(), msg })
            }
            Err(error) => {
                self.stopped = true;
                Step::Err(Failed { id: Some(id), start, error })
            }
        }
    }

    /// Reads every message to the end; the messages read and, if it stopped early, why.
    pub fn read_all(&mut self, r: &mut BitReader) -> (Vec<Located<Svc>>, Option<Failed>, usize) {
        let mut out = Vec::new();
        loop {
            match self.read(r) {
                Step::Msg(m) => out.push(m),
                Step::End { ignored } => return (out, None, ignored),
                Step::Err(f) => return (out, Some(f), r.bits_left()),
            }
        }
    }

    fn maxclients(&self) -> Result<u8, Error> {
        self.serverdata.as_ref().map(|s| s.maxclients).ok_or(Error::NoContext("svc_serverdata (maxclients)"))
    }

    fn body(&mut self, r: &mut BitReader, id: u8) -> Result<Svc, Error> {
        Ok(match id {
            BAD => return Err(Error::Bad),
            NOP => Svc::Nop,
            DISCONNECT => Svc::Disconnect,
            EVENT => {
                let n = r.ubits(5)?;
                let mut evs = Vec::new();
                for _ in 0..n {
                    let index = r.ubits(MAX_EVENT_BITS)?;
                    let packet = if r.bit()? {
                        let pi = r.ubits(MAX_ENTITY_BITS)?;
                        let args = if r.bit()? { Some(self.event_args(r)?) } else { None };
                        Some((pi, args))
                    } else {
                        None
                    };
                    let delay = if r.bit()? { Some(r.word()?) } else { None };
                    evs.push(QueuedEvent { index, packet, delay });
                }
                Svc::Event(evs)
            }
            CHANGING => Svc::Changing(r.bit()?),
            SETVIEW => Svc::SetView(r.word()?),
            SOUND | RESTORESOUND => Svc::Sound(read_sound(r, id == RESTORESOUND)?),
            TIME => {
                let t = r.float()?;
                self.time = t;
                Svc::Time(t)
            }
            PRINT => Svc::Print(Text::read(r)?),
            STUFFTEXT => Svc::StuffText(Text::read(r)?),
            SETANGLE => Svc::SetAngle([r.ubits(16)? as u16, r.ubits(16)? as u16, r.ubits(16)? as u16]),
            SERVERDATA => {
                let sd = read_serverdata(r)?;
                // CL_ClearState and the edict arrays: a new frame state for the new server.
                self.frames = Some(Client::new(sd.maxclients as i32, sd.max_edicts as i32));
                self.spectator = false;
                self.serverdata = Some(sd.clone());
                Svc::ServerData(sd)
            }
            LIGHTSTYLE => Svc::LightStyle { style: r.byte()?, pattern: Text::read(r)?, time: r.float()? },
            UPDATEUSERINFO => {
                let slot = r.ubits(MAX_CLIENT_BITS)? as u8;
                let userid = r.long()?;
                let info = if r.bit()? { Some((Text::read(r)?, arr::<16>(r)?)) } else { None };
                Svc::UpdateUserInfo { slot, userid, info }
            }
            DELTATABLE => {
                let f = read_table_field(r).map_err(|e| match e {
                    TableError::Truncated => Error::Truncated,
                    e => Error::Rejected(format!("Delta_ParseTableField: {e:?}")),
                })?;
                self.tables.apply(&f);
                Svc::DeltaTable(f)
            }
            CLIENTDATA => {
                if self.spectator {
                    Svc::ClientData(None)
                } else {
                    let tb = self.time as f64;
                    let t = &self.tables.tables;
                    let f = self.frames.as_mut().ok_or(Error::NoContext("svc_serverdata (frame state)"))?;
                    Svc::ClientData(Some(f.read_clientdata(r, t, tb)?))
                }
            }
            RESOURCE => Svc::Resource(read_resource(r)?),
            PINGS => {
                let mut p = Vec::new();
                while r.bit()? {
                    p.push((r.ubits(MAX_CLIENT_BITS)? as u8, r.ubits(12)? as u16, r.ubits(7)? as u8));
                }
                Svc::Pings(p)
            }
            PARTICLE => Svc::Particle {
                origin: read_coords(r)?,
                dir: [r.char()?, r.char()?, r.char()?],
                count: r.byte()?,
                color: r.byte()?,
                life: r.byte()?,
            },
            SPAWNSTATIC => {
                let number = r.ubits(MAX_ENTITY_BITS)? as u16;
                let t = &self.tables.tables;
                let f = self.frames.as_mut().ok_or(Error::NoContext("svc_serverdata (frame state)"))?;
                let null = vec![0; layout(StructId::EntityState).size];
                let mut to = Vec::new();
                let statics = &f.statics;
                // MSG_ReadDeltaEntity's `from` for a static with a baseline offset: static
                // `max( 0, numStatics - |offset| )` (net_encode.c:1981-1984); a slot never filled
                // is zeros (Mem_Calloc), the same as `null`.
                let mut resolve = |off: i32| statics.get((statics.len() as i32 - off.abs()).max(0) as usize).cloned();
                let (update, _) = codec::read_entity(r, t, &null, &mut to, 0, DeltaType::Static, self.time as f64, f.max_entities, &mut resolve)?;
                // Past MAX_STATIC_ENTITIES (3096 without XASH_LOW_MEMORY, common.h:121-123) the
                // client reads the entity and drops it.
                if f.statics.len() < 3096 {
                    f.statics.push(to);
                }
                Svc::SpawnStatic { number, update }
            }
            EVENT_RELIABLE => {
                let index = r.ubits(MAX_EVENT_BITS)?;
                let delay = if r.bit()? { Some(r.word()?) } else { None };
                Svc::EventReliable { index, delay, args: self.event_args(r)? }
            }
            SPAWNBASELINE => {
                self.tables.init_client();
                let t = &self.tables.tables;
                let f = self.frames.as_mut().ok_or(Error::NoContext("svc_serverdata (frame state)"))?;
                Svc::SpawnBaseline(f.read_baselines(r, t)?)
            }
            TEMP_ENTITY => {
                let n = r.word()? as usize;
                Svc::TempEntity(r.bytes(n)?)
            }
            SETPAUSE => Svc::SetPause(r.bit()?),
            SIGNONNUM => Svc::SignonNum(r.byte()?),
            CENTERPRINT => Svc::CenterPrint(Text::read(r)?),
            INTERMISSION => Svc::Intermission,
            FINALE => Svc::Finale(Text::read(r)?),
            CDTRACK => Svc::CdTrack(r.byte()?, r.byte()?),
            RESTORE => {
                let name = Text::read(r)?;
                let n = r.byte()?;
                let mut maps = Vec::new();
                for _ in 0..n {
                    maps.push(Text::read(r)?);
                }
                Svc::Restore { name, maps }
            }
            CUTSCENE => Svc::Cutscene(Text::read(r)?),
            WEAPONANIM => Svc::WeaponAnim(r.byte()?, r.byte()?),
            BSPDECAL => {
                let origin = read_coords(r)?;
                let decal = r.word()?;
                let entity = r.short()?;
                let model = if entity > 0 { Some(r.word()?) } else { None };
                Svc::BspDecal(BspDecal { origin, decal, entity, model, flags: r.byte()?, scale: r.word()? })
            }
            ROOMTYPE => Svc::RoomType(r.short()?),
            ADDANGLE => Svc::AddAngle(r.ubits(16)? as u16),
            USERMESSAGE => {
                let (uid, size, name) = (r.byte()?, r.word()?, Text::read(r)?);
                self.user.link(&name, uid, size).map_err(Error::Rejected)?;
                Svc::RegisterUserMessage { id: uid, size, name }
            }
            PACKETENTITIES | DELTAPACKETENTITIES => {
                let tb = self.time as f64;
                let t = &self.tables.tables;
                let f = self.frames.as_mut().ok_or(Error::NoContext("svc_serverdata (frame state)"))?;
                Svc::PacketEntities(f.read_packet_entities(r, t, id == DELTAPACKETENTITIES, tb)?)
            }
            CHOKE => Svc::Choke,
            RESOURCELIST => {
                let n = r.ubits(MAX_RESOURCE_BITS)?;
                let mut resources = Vec::new();
                for _ in 0..n {
                    resources.push(read_resource(r)?);
                }
                // CL_ParseConsistencyInfo, cl_parse.c:1816-1888. Its Host_Errors for a list that
                // walks past the resources are not modelled: they cannot change the layout.
                let consistency = if r.bit()? {
                    let mut list = Vec::new();
                    while r.bit()? {
                        list.push(if r.bit()? { Check::Delta(r.ubits(5)?) } else { Check::Absolute(r.ubits(MAX_MODEL_BITS)?) });
                    }
                    Some(list)
                } else {
                    None
                };
                Svc::ResourceList(ResourceList { resources, consistency })
            }
            DELTAMOVEVARS => {
                self.tables.init_client();
                let mut to = Vec::new();
                let sent = codec::read_movevars(r, &self.tables.tables, &self.movevars, &mut to)?;
                self.movevars = to;
                Svc::DeltaMoveVars(sent)
            }
            RESOURCEREQUEST => Svc::ResourceRequest { spawncount: r.long()?, start: r.long()? },
            CUSTOMIZATION => {
                let player = r.byte()?;
                if player >= MAX_CLIENTS {
                    return Err(Error::Rejected("CL_ParseCustomization: bogus player index".into()));
                }
                let kind = r.byte()?;
                let name = Text::read(r)?;
                let index = r.short()?;
                let download_size = r.long()?;
                let flags = r.byte()?;
                let md5 = if flags & RES_CUSTOM != 0 { Some(arr::<16>(r)?) } else { None };
                Svc::Customization(Customization { player, kind, name, index, download_size, flags, md5 })
            }
            CROSSHAIRANGLE => Svc::CrosshairAngle(r.char()?, r.char()?),
            SOUNDFADE => Svc::SoundFade(arr::<4>(r)?),
            FILETXFERFAILED => Svc::FileTxferFailed(Text::read(r)?),
            svc::HLTV => {
                let h = match r.byte()? {
                    0 => {
                        self.spectator = true;
                        Hltv::Active
                    }
                    1 => Hltv::Status(arr::<18>(r)?),
                    2 => Hltv::Listen(Text::read(r)?),
                    b => Hltv::Other(b),
                };
                Svc::Hltv(h)
            }
            DIRECTOR => {
                let n = r.byte()? as usize;
                Svc::Director(r.bytes(n)?)
            }
            VOICEINIT => Svc::VoiceInit { codec: Text::read(r)?, quality: r.byte()? },
            VOICEDATA => {
                let player = r.byte()?;
                let rest = if player as i32 + 1 > self.maxclients()? as i32 {
                    None
                } else {
                    let frames = r.byte()?;
                    let size = r.short()?;
                    let data = if size as i32 > VOICE_MAX_DATA_SIZE {
                        None
                    } else {
                        // Q_min( size, sizeof( received )) compares as unsigned (cl_parse.c:1978).
                        let n = if size < 0 { VOICE_MAX_DATA_SIZE } else { size as i32 };
                        Some(if n == 0 { Vec::new() } else { r.bytes(n as usize)? })
                    };
                    Some((frames, size, data))
                };
                Svc::VoiceData(VoiceData { player, rest })
            }
            RESOURCELOCATION => Svc::ResourceLocation(Text::read(r)?),
            QUERYCVARVALUE => Svc::QueryCvarValue(Text::read(r)?),
            QUERYCVARVALUE2 => Svc::QueryCvarValue2 { request_id: r.long()?, name: Text::read(r)? },
            EXEC => {
                let is_class = r.byte()?;
                let class = if is_class != 0 { Some(r.byte()?) } else { None };
                Svc::Exec { is_class, class }
            }
            27..=29 | 54 | 55 => return Err(Error::UnregisteredUserMessage),
            _ => {
                debug_assert!(id > SVC_LASTMSG);
                let reg = self.user.by_id(id).ok_or(Error::UnregisteredUserMessage)?.clone();
                let (size, n) = match &reg.name[..] {
                    b"ScreenShake" => (None, 6),
                    b"ScreenFade" => (None, 10),
                    _ if reg.size == -1 => {
                        let s = r.word()?;
                        (Some(s), s as usize)
                    }
                    _ => (None, reg.size as usize),
                };
                let body = if n >= MAX_USERMSG_LENGTH { None } else { Some(r.bytes(n)?) };
                Svc::User(UserMessage { id, name: reg.name, size, body })
            }
        })
    }

    fn event_args(&self, r: &mut BitReader) -> Result<Vec<csrs_delta::Sent>, Error> {
        let null = vec![0; layout(StructId::Event).size];
        let mut to = Vec::new();
        Ok(codec::read_event(r, &self.tables.tables, &null, &mut to)?)
    }
}

fn read_coords(r: &mut BitReader) -> Result<[i16; 3], Error> {
    Ok([r.short()?, r.short()?, r.short()?])
}

fn read_sound(r: &mut BitReader, restore: bool) -> Result<Sound, Error> {
    let flags = r.ubits(MAX_SND_FLAGS_BITS)?;
    let sound = r.ubits(MAX_SOUND_BITS)?;
    let channel = r.ubits(MAX_SND_CHAN_BITS)?;
    let opt = |r: &mut BitReader, bit| -> Result<Option<u8>, Error> { Ok(if flags & bit != 0 { Some(r.byte()?) } else { None }) };
    let volume = opt(r, SND_VOLUME)?;
    let attenuation = opt(r, SND_ATTENUATION)?;
    let pitch = opt(r, SND_PITCH)?;
    let entity = r.ubits(MAX_ENTITY_BITS)?;
    let origin = read_coords(r)?;
    let restore = if restore { Some((r.byte()?, arr::<16>(r)?)) } else { None };
    Ok(Sound { flags, sound, channel, volume, attenuation, pitch, entity, origin, restore })
}

fn read_resource(r: &mut BitReader) -> Result<Resource, Error> {
    let kind = r.ubits(4)?;
    let name = Text::read(r)?;
    let index = r.ubits(MAX_MODEL_BITS)?;
    let download_size = r.sbits(24)?;
    let flags = r.ubits(3)?;
    let md5 = if flags & RES_CUSTOM as u32 != 0 { Some(arr::<16>(r)?) } else { None };
    let reserved = if r.bit()? { Some(arr::<32>(r)?) } else { None };
    Ok(Resource { kind, name, index, download_size, flags, md5, reserved })
}

fn read_serverdata(r: &mut BitReader) -> Result<ServerData, Error> {
    let protocol = r.long()?;
    if protocol != PROTOCOL_VERSION {
        return Err(Error::Rejected(format!("svc_serverdata: protocol {protocol}, not {PROTOCOL_VERSION}")));
    }
    Ok(ServerData {
        protocol,
        spawncount: r.long()?,
        map_crc: r.long()?,
        playernum: r.byte()?,
        maxclients: r.byte()?,
        max_edicts: r.word()?,
        max_models: r.word()?,
        map: Text::read(r)?,
        title: Text::read(r)?,
        background: r.bit()?,
        gamefolder: Text::read(r)?,
        features: r.dword()?,
        hulls: arr::<24>(r)?,
    })
}
