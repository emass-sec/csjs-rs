// SPDX-License-Identifier: GPL-3.0-or-later
//! Server-to-client messages, protocol 49: the types and their writers.
//!
//! Ids: `engine/common/protocol.h:22-79`. Layouts: the client's readers in
//! `engine/client/parse/cl_parse.c`, `cl_events.c` (events) and `cl_tent.c` (temp entities),
//! checked against the server's writers named on each variant. The reader is in
//! [`crate::client`]. Every value is kept as sent, so [`write`] gives the same bits back.

use csrs_bitio::BitWriter;
use csrs_delta::codec::{self, EntityUpdate, Sent, MAX_ENTITY_BITS};
use csrs_delta::snapshot::{self, Baselines, ClientDataMsg, PacketEntitiesMsg};
use csrs_delta::table::{write_wire_field, TableId, Tables, WireField};

use crate::Text;

pub const BAD: u8 = 0;
pub const NOP: u8 = 1;
pub const DISCONNECT: u8 = 2;
pub const EVENT: u8 = 3;
pub const CHANGING: u8 = 4;
pub const SETVIEW: u8 = 5;
pub const SOUND: u8 = 6;
pub const TIME: u8 = 7;
pub const PRINT: u8 = 8;
pub const STUFFTEXT: u8 = 9;
pub const SETANGLE: u8 = 10;
pub const SERVERDATA: u8 = 11;
pub const LIGHTSTYLE: u8 = 12;
pub const UPDATEUSERINFO: u8 = 13;
pub const DELTATABLE: u8 = 14;
pub const CLIENTDATA: u8 = 15;
pub const RESOURCE: u8 = 16;
pub const PINGS: u8 = 17;
pub const PARTICLE: u8 = 18;
pub const RESTORESOUND: u8 = 19;
pub const SPAWNSTATIC: u8 = 20;
pub const EVENT_RELIABLE: u8 = 21;
pub const SPAWNBASELINE: u8 = 22;
pub const TEMP_ENTITY: u8 = 23;
pub const SETPAUSE: u8 = 24;
pub const SIGNONNUM: u8 = 25;
pub const CENTERPRINT: u8 = 26;
pub const INTERMISSION: u8 = 30;
pub const FINALE: u8 = 31;
pub const CDTRACK: u8 = 32;
pub const RESTORE: u8 = 33;
pub const CUTSCENE: u8 = 34;
pub const WEAPONANIM: u8 = 35;
pub const BSPDECAL: u8 = 36;
pub const ROOMTYPE: u8 = 37;
pub const ADDANGLE: u8 = 38;
pub const USERMESSAGE: u8 = 39;
pub const PACKETENTITIES: u8 = 40;
pub const DELTAPACKETENTITIES: u8 = 41;
pub const CHOKE: u8 = 42;
pub const RESOURCELIST: u8 = 43;
pub const DELTAMOVEVARS: u8 = 44;
pub const RESOURCEREQUEST: u8 = 45;
pub const CUSTOMIZATION: u8 = 46;
pub const CROSSHAIRANGLE: u8 = 47;
pub const SOUNDFADE: u8 = 48;
pub const FILETXFERFAILED: u8 = 49;
pub const HLTV: u8 = 50;
pub const DIRECTOR: u8 = 51;
pub const VOICEINIT: u8 = 52;
pub const VOICEDATA: u8 = 53;
pub const RESOURCELOCATION: u8 = 56;
pub const QUERYCVARVALUE: u8 = 57;
pub const QUERYCVARVALUE2: u8 = 58;
pub const EXEC: u8 = 59;

pub const PROTOCOL_VERSION: i32 = 49;
pub const MAX_EVENT_BITS: u32 = 10;
pub const MAX_SOUND_BITS: u32 = 11;
pub const MAX_SND_FLAGS_BITS: u32 = 14;
pub const MAX_SND_CHAN_BITS: u32 = 4;
pub const MAX_CLIENT_BITS: u32 = 5;
pub const MAX_MODEL_BITS: u32 = 12;
pub const MAX_RESOURCE_BITS: u32 = 13;
pub const SND_VOLUME: u32 = 1 << 0;
pub const SND_ATTENUATION: u32 = 1 << 1;
pub const SND_PITCH: u32 = 1 << 3;
pub const RES_CUSTOM: u8 = 1 << 2;
pub const MAX_CLIENTS: u8 = 32;
pub const VOICE_MAX_DATA_SIZE: i32 = 8192;

/// `svc_serverdata` (`SV_SendServerdata`, `sv_client.c:1492-1512`; `CL_ParseServerData`,
/// `cl_parse.c:844-1049`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerData {
    pub protocol: i32,
    pub spawncount: i32,
    pub map_crc: i32,
    pub playernum: u8,
    pub maxclients: u8,
    pub max_edicts: u16,
    pub max_models: u16,
    pub map: Text,
    pub title: Text,
    pub background: bool,
    pub gamefolder: Text,
    pub features: u32,
    /// Player hull mins and maxs, 4 hulls × (3 mins, 3 maxs) chars, interleaved as sent.
    pub hulls: [u8; 24],
}

/// `svc_sound` and `svc_restoresound` (`SV_BuildSoundMsg`, `sv_game.c:1927-2027`;
/// `CL_ParseSoundPacket`, `cl_parse.c:115-180`). The optional bytes follow the flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    pub flags: u32,
    pub sound: u32,
    pub channel: u32,
    pub volume: Option<u8>,
    pub attenuation: Option<u8>,
    pub pitch: Option<u8>,
    pub entity: u32,
    /// Coordinates as the 16-bit values sent (`MSG_ReadCoord`).
    pub origin: [i16; 3],
    /// `svc_restoresound` only: the word index and two doubles (sample position, forced end),
    /// written by `sv_save.c:1160-1165`.
    pub restore: Option<(u8, [u8; 16])>,
}

/// One event of `svc_event` (`SV_EmitEvents`, `sv_frame.c:365-470`; `CL_ParseEvent`,
/// `cl_events.c`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedEvent {
    pub index: u32,
    /// The entity's index in the packet, and the event arguments if any differ from zeros.
    pub packet: Option<(u32, Option<Vec<Sent>>)>,
    /// `fire_time * 100` if set.
    pub delay: Option<u16>,
}

/// `svc_resource`, and each entry of `svc_resourcelist` (`SV_SendResource`,
/// `sv_custom.c:523-542`; `CL_ParseResource`, `cl_parse.c:1485`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub kind: u32,
    pub name: Text,
    pub index: u32,
    /// 24 bits, signed.
    pub download_size: i32,
    /// 3 bits; the server sends only `RES_FATALIFMISSING | RES_WASMISSING`.
    pub flags: u32,
    /// Present when `flags & RES_CUSTOM` (which the server never sets here).
    pub md5: Option<[u8; 16]>,
    /// `rguc_reserved`, sent when not all zero.
    pub reserved: Option<[u8; 32]>,
}

/// One entry of the consistency list after `svc_resourcelist` (`SV_SendConsistencyList`,
/// `sv_custom.c:243-279`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// 5 bits: the distance from the previous entry.
    Delta(u32),
    /// 12 bits: the resource index.
    Absolute(u32),
}

/// `svc_resourcelist`: a 13-bit count, the resources, then the consistency list (`None`: the
/// single 0 bit "no consistency check").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceList {
    pub resources: Vec<Resource>,
    pub consistency: Option<Vec<Check>>,
}

impl ResourceList {
    /// The resource indices the consistency list names (the server's `RES_CHECKFILE` resources).
    pub fn checked(&self) -> Vec<u32> {
        let mut last = 0;
        let mut out = Vec::new();
        for c in self.consistency.iter().flatten() {
            last = match *c {
                Check::Delta(d) => last + d,
                Check::Absolute(i) => i,
            };
            out.push(last);
        }
        out
    }
}

/// `svc_bspdecal` (`sv_game.c:500-512`; `CL_ParseStaticDecal`, `cl_parse.c:387`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BspDecal {
    pub origin: [i16; 3],
    pub decal: u16,
    pub entity: i16,
    /// Present when `entity > 0`.
    pub model: Option<u16>,
    pub flags: u8,
    /// `scale * 4096`.
    pub scale: u16,
}

/// `svc_customization` (`sv_custom.c:333`; `CL_ParseCustomization`, `cl_parse.c:676`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Customization {
    pub player: u8,
    pub kind: u8,
    pub name: Text,
    pub index: i16,
    pub download_size: i32,
    pub flags: u8,
    pub md5: Option<[u8; 16]>,
}

/// `svc_hltv` (`CL_ParseHLTV`, `cl_parse.c:2023`). The game library writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hltv {
    /// 0: the client becomes a spectator (its `svc_clientdata` has no body from now on).
    Active,
    /// 1: long, short, word, long, long, word, read and ignored.
    Status([u8; 18]),
    /// 2: a string.
    Listen(Text),
    /// Any other byte: nothing more is read.
    Other(u8),
}

/// `svc_voicedata` as the client reads it (`CL_ParseVoiceData`, `cl_parse.c:1944-1986`).
///
/// **Kept engine behaviour, a defect:** the client stops reading after the player byte when
/// `byte + 1 > maxclients`, and after the size when the size is over 8192, so the rest of the
/// message is read as the next commands. The server only sends valid players and sizes up to 4096
/// (`SV_ParseVoiceData`), so this needs a broken or hostile server. A negative size compares as
/// unsigned in `Q_min( size, sizeof( received ))` (`cl_parse.c:1978`, `xash3d_mathlib.h:82`: the
/// `int` converts to `size_t`) and reads 8192 bytes; never seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceData {
    pub player: u8,
    /// Frames, size and the bytes read (`None` where the client stopped).
    pub rest: Option<(u8, i16, Option<Vec<u8>>)>,
}

/// A user message (ids 60 and up, see [`crate::user`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserMessage {
    pub id: u8,
    pub name: Vec<u8>,
    /// The size word of a variable-size message.
    pub size: Option<u16>,
    /// The body; `None` when its size was 2048 or more and the client did not read it.
    pub body: Option<Vec<u8>>,
}

/// One server-to-client message.
#[derive(Clone, Debug, PartialEq)]
pub enum Svc {
    Nop,
    /// The client drops the connection and stops parsing (`CL_Drop`, `Host_AbortCurrentFrame`).
    Disconnect,
    /// A 5-bit count, then the events.
    Event(Vec<QueuedEvent>),
    /// One bit: whether this is a level change with a saved game (`sv_main.c:1118-1125`).
    Changing(bool),
    SetView(u16),
    /// `svc_sound` or, with `restore`, `svc_restoresound`.
    Sound(Sound),
    Time(f32),
    Print(Text),
    StuffText(Text),
    /// Three 16-bit angles (`MSG_ReadBitAngle( 16 )`), raw.
    SetAngle([u16; 3]),
    ServerData(ServerData),
    LightStyle { style: u8, pattern: Text, time: f32 },
    /// A 5-bit slot, the user id, then (if the slot is in use) the info string and an MD5 of the
    /// CD key hash (`SV_FullClientUpdate`, `sv_client.c:1192-1222`).
    UpdateUserInfo { slot: u8, userid: i32, info: Option<(Text, [u8; 16])> },
    DeltaTable(WireField),
    /// `None`: a spectator's clientdata, which has no body (`CL_ParseClientData`).
    ClientData(Option<ClientDataMsg>),
    Resource(Resource),
    /// Per player: 5-bit slot, 12-bit ping, 7-bit loss (`SV_EmitPings`, `sv_frame.c:486-510`).
    Pings(Vec<(u8, u16, u8)>),
    /// Origin, direction chars (`/16`), count, color and life (`*8`); the life byte is the
    /// protocol 49 extra (`sv_game.c:2390`, `sv_pmove.c:330`).
    Particle { origin: [i16; 3], dir: [i8; 3], count: u8, color: u8, life: u8 },
    /// The 13-bit entity number the client ignores, and the static entity as a delta from zeros
    /// (`sv_game.c:558`; `CL_ParseStaticEntity`, `cl_parse.c:306`).
    SpawnStatic { number: u16, update: EntityUpdate },
    EventReliable { index: u32, delay: Option<u16>, args: Vec<Sent> },
    SpawnBaseline(Baselines),
    /// A word size and that many bytes (the engine adds the size: `pfnMessageBegin`,
    /// `sv_game.c:2571-2576`); the first byte is the `TE_` type.
    TempEntity(Vec<u8>),
    SetPause(bool),
    SignonNum(u8),
    CenterPrint(Text),
    Intermission,
    Finale(Text),
    CdTrack(u8, u8),
    Restore { name: Text, maps: Vec<Text> },
    Cutscene(Text),
    WeaponAnim(u8, u8),
    BspDecal(BspDecal),
    RoomType(i16),
    AddAngle(u16),
    RegisterUserMessage { id: u8, size: u16, name: Text },
    /// `svc_packetentities`, or `svc_deltapacketentities` when `delta_from` is set.
    PacketEntities(PacketEntitiesMsg),
    Choke,
    ResourceList(ResourceList),
    DeltaMoveVars(Vec<Sent>),
    ResourceRequest { spawncount: i32, start: i32 },
    Customization(Customization),
    /// Two chars (`*0.2` degrees).
    CrosshairAngle(i8, i8),
    SoundFade([u8; 4]),
    FileTxferFailed(Text),
    Hltv(Hltv),
    /// A byte size and that many bytes.
    Director(Vec<u8>),
    VoiceInit { codec: Text, quality: u8 },
    VoiceData(VoiceData),
    ResourceLocation(Text),
    QueryCvarValue(Text),
    QueryCvarValue2 { request_id: i32, name: Text },
    /// A byte; if not 0, a class byte follows (`CL_ParseExec`, `cl_parse.c:2211`).
    Exec { is_class: u8, class: Option<u8> },
    User(UserMessage),
}

impl Svc {
    /// The command byte.
    pub fn id(&self) -> u8 {
        match self {
            Svc::Nop => NOP,
            Svc::Disconnect => DISCONNECT,
            Svc::Event(_) => EVENT,
            Svc::Changing(_) => CHANGING,
            Svc::SetView(_) => SETVIEW,
            Svc::Sound(s) => {
                if s.restore.is_some() {
                    RESTORESOUND
                } else {
                    SOUND
                }
            }
            Svc::Time(_) => TIME,
            Svc::Print(_) => PRINT,
            Svc::StuffText(_) => STUFFTEXT,
            Svc::SetAngle(_) => SETANGLE,
            Svc::ServerData(_) => SERVERDATA,
            Svc::LightStyle { .. } => LIGHTSTYLE,
            Svc::UpdateUserInfo { .. } => UPDATEUSERINFO,
            Svc::DeltaTable(_) => DELTATABLE,
            Svc::ClientData(_) => CLIENTDATA,
            Svc::Resource(_) => RESOURCE,
            Svc::Pings(_) => PINGS,
            Svc::Particle { .. } => PARTICLE,
            Svc::SpawnStatic { .. } => SPAWNSTATIC,
            Svc::EventReliable { .. } => EVENT_RELIABLE,
            Svc::SpawnBaseline(_) => SPAWNBASELINE,
            Svc::TempEntity(_) => TEMP_ENTITY,
            Svc::SetPause(_) => SETPAUSE,
            Svc::SignonNum(_) => SIGNONNUM,
            Svc::CenterPrint(_) => CENTERPRINT,
            Svc::Intermission => INTERMISSION,
            Svc::Finale(_) => FINALE,
            Svc::CdTrack(..) => CDTRACK,
            Svc::Restore { .. } => RESTORE,
            Svc::Cutscene(_) => CUTSCENE,
            Svc::WeaponAnim(..) => WEAPONANIM,
            Svc::BspDecal(_) => BSPDECAL,
            Svc::RoomType(_) => ROOMTYPE,
            Svc::AddAngle(_) => ADDANGLE,
            Svc::RegisterUserMessage { .. } => USERMESSAGE,
            Svc::PacketEntities(p) => {
                if p.delta_from.is_some() {
                    DELTAPACKETENTITIES
                } else {
                    PACKETENTITIES
                }
            }
            Svc::Choke => CHOKE,
            Svc::ResourceList(_) => RESOURCELIST,
            Svc::DeltaMoveVars(_) => DELTAMOVEVARS,
            Svc::ResourceRequest { .. } => RESOURCEREQUEST,
            Svc::Customization(_) => CUSTOMIZATION,
            Svc::CrosshairAngle(..) => CROSSHAIRANGLE,
            Svc::SoundFade(_) => SOUNDFADE,
            Svc::FileTxferFailed(_) => FILETXFERFAILED,
            Svc::Hltv(_) => HLTV,
            Svc::Director(_) => DIRECTOR,
            Svc::VoiceInit { .. } => VOICEINIT,
            Svc::VoiceData(_) => VOICEDATA,
            Svc::ResourceLocation(_) => RESOURCELOCATION,
            Svc::QueryCvarValue(_) => QUERYCVARVALUE,
            Svc::QueryCvarValue2 { .. } => QUERYCVARVALUE2,
            Svc::Exec { .. } => EXEC,
            Svc::User(u) => u.id,
        }
    }

    /// A short name for reports (`svc_strings`); user messages by their registered name.
    pub fn name(&self) -> String {
        if let Svc::User(u) = self {
            return format!("user:{}", String::from_utf8_lossy(&u.name));
        }
        name(self.id()).to_string()
    }
}

/// The engine's name for a command id.
pub fn name(id: u8) -> &'static str {
    const N: [&str; 60] = [
        "svc_bad", "svc_nop", "svc_disconnect", "svc_event", "svc_changing", "svc_setview", "svc_sound", "svc_time", "svc_print", "svc_stufftext",
        "svc_setangle", "svc_serverdata", "svc_lightstyle", "svc_updateuserinfo", "svc_deltatable", "svc_clientdata", "svc_resource", "svc_pings",
        "svc_particle", "svc_restoresound", "svc_spawnstatic", "svc_event_reliable", "svc_spawnbaseline", "svc_temp_entity", "svc_setpause",
        "svc_signonnum", "svc_centerprint", "svc_unused27", "svc_unused28", "svc_unused29", "svc_intermission", "svc_finale", "svc_cdtrack",
        "svc_restore", "svc_cutscene", "svc_weaponanim", "svc_bspdecal", "svc_roomtype", "svc_addangle", "svc_usermessage", "svc_packetentities",
        "svc_deltapacketentities", "svc_choke", "svc_resourcelist", "svc_deltamovevars", "svc_resourcerequest", "svc_customization",
        "svc_crosshairangle", "svc_soundfade", "svc_filetxferfailed", "svc_hltv", "svc_director", "svc_voiceinit", "svc_voicedata", "svc_unused54",
        "svc_unused55", "svc_resourcelocation", "svc_querycvarvalue", "svc_querycvarvalue2", "svc_exec",
    ];
    N.get(id as usize).copied().unwrap_or("user message")
}

fn coords(w: &mut BitWriter, v: &[i16; 3]) {
    for &c in v {
        w.write_short(c as i32);
    }
}

fn write_resource(w: &mut BitWriter, r: &Resource) {
    w.write_ubits(r.kind, 4);
    r.name.write(w);
    w.write_ubits(r.index, MAX_MODEL_BITS);
    w.write_sbits(r.download_size, 24);
    w.write_ubits(r.flags, 3);
    if let Some(h) = &r.md5 {
        w.write_bytes(h);
    }
    match &r.reserved {
        Some(b) => {
            w.write_bit(true);
            w.write_bytes(b);
        }
        None => w.write_bit(false),
    }
}

/// Writes a message, command byte included, bit for bit as it was read. `t` is the client's
/// delta tables at the time the message was read (delta-coded messages need them).
pub fn write(w: &mut BitWriter, t: &Tables, m: &Svc) {
    w.write_byte(m.id() as i32);
    match m {
        Svc::Nop | Svc::Disconnect | Svc::Intermission | Svc::Choke => {}
        Svc::Event(evs) => {
            w.write_ubits(evs.len() as u32, 5);
            for e in evs {
                w.write_ubits(e.index, MAX_EVENT_BITS);
                match &e.packet {
                    Some((pi, args)) => {
                        w.write_bit(true);
                        w.write_ubits(*pi, MAX_ENTITY_BITS);
                        match args {
                            Some(a) => {
                                w.write_bit(true);
                                codec::write_sent(w, &t[TableId::Event], a);
                            }
                            None => w.write_bit(false),
                        }
                    }
                    None => w.write_bit(false),
                }
                match e.delay {
                    Some(d) => {
                        w.write_bit(true);
                        w.write_word(d as i32);
                    }
                    None => w.write_bit(false),
                }
            }
        }
        Svc::Changing(b) | Svc::SetPause(b) => w.write_bit(*b),
        Svc::SetView(v) => w.write_word(*v as i32),
        Svc::Sound(s) => {
            w.write_ubits(s.flags, MAX_SND_FLAGS_BITS);
            w.write_ubits(s.sound, MAX_SOUND_BITS);
            w.write_ubits(s.channel, MAX_SND_CHAN_BITS);
            for v in [s.volume, s.attenuation, s.pitch].into_iter().flatten() {
                w.write_byte(v as i32);
            }
            w.write_ubits(s.entity, MAX_ENTITY_BITS);
            coords(w, &s.origin);
            if let Some((word, tail)) = &s.restore {
                w.write_byte(*word as i32);
                w.write_bytes(tail);
            }
        }
        Svc::Time(f) => w.write_float(*f),
        Svc::Print(s)
        | Svc::StuffText(s)
        | Svc::CenterPrint(s)
        | Svc::Finale(s)
        | Svc::Cutscene(s)
        | Svc::FileTxferFailed(s)
        | Svc::ResourceLocation(s)
        | Svc::QueryCvarValue(s) => s.write(w),
        Svc::SetAngle(a) => {
            for &x in a {
                w.write_ubits(x as u32, 16);
            }
        }
        Svc::AddAngle(a) => w.write_ubits(*a as u32, 16),
        Svc::ServerData(sd) => {
            w.write_long(sd.protocol);
            w.write_long(sd.spawncount);
            w.write_long(sd.map_crc);
            w.write_byte(sd.playernum as i32);
            w.write_byte(sd.maxclients as i32);
            w.write_word(sd.max_edicts as i32);
            w.write_word(sd.max_models as i32);
            sd.map.write(w);
            sd.title.write(w);
            w.write_bit(sd.background);
            sd.gamefolder.write(w);
            w.write_dword(sd.features);
            w.write_bytes(&sd.hulls);
        }
        Svc::LightStyle { style, pattern, time } => {
            w.write_byte(*style as i32);
            pattern.write(w);
            w.write_float(*time);
        }
        Svc::UpdateUserInfo { slot, userid, info } => {
            w.write_ubits(*slot as u32, MAX_CLIENT_BITS);
            w.write_long(*userid);
            match info {
                Some((s, hash)) => {
                    w.write_bit(true);
                    s.write(w);
                    w.write_bytes(hash);
                }
                None => w.write_bit(false),
            }
        }
        Svc::DeltaTable(f) => write_wire_field(w, f),
        Svc::ClientData(cd) => {
            if let Some(cd) = cd {
                snapshot::write_clientdata_msg(w, t, cd);
            }
        }
        Svc::Resource(r) => write_resource(w, r),
        Svc::Pings(p) => {
            for &(slot, ping, loss) in p {
                w.write_bit(true);
                w.write_ubits(slot as u32, MAX_CLIENT_BITS);
                w.write_ubits(ping as u32, 12);
                w.write_ubits(loss as u32, 7);
            }
            w.write_bit(false);
        }
        Svc::Particle { origin, dir, count, color, life } => {
            coords(w, origin);
            for &d in dir {
                w.write_char(d as i32);
            }
            w.write_byte(*count as i32);
            w.write_byte(*color as i32);
            w.write_byte(*life as i32);
        }
        Svc::SpawnStatic { number, update } => {
            // write_entity_update writes the number itself; it is the 13 bits the client skips.
            codec::write_entity_update(w, t, *number as i32, update);
        }
        Svc::EventReliable { index, delay, args } => {
            w.write_ubits(*index, MAX_EVENT_BITS);
            match delay {
                Some(d) => {
                    w.write_bit(true);
                    w.write_word(*d as i32);
                }
                None => w.write_bit(false),
            }
            codec::write_sent(w, &t[TableId::Event], args);
        }
        Svc::SpawnBaseline(b) => snapshot::write_baselines_msg(w, t, b),
        Svc::TempEntity(b) => {
            w.write_word(b.len() as i32);
            w.write_bytes(b);
        }
        Svc::SignonNum(n) => w.write_byte(*n as i32),
        Svc::CdTrack(a, b) | Svc::WeaponAnim(a, b) => {
            w.write_byte(*a as i32);
            w.write_byte(*b as i32);
        }
        Svc::Restore { name, maps } => {
            name.write(w);
            w.write_byte(maps.len() as i32);
            for m in maps {
                m.write(w);
            }
        }
        Svc::BspDecal(d) => {
            coords(w, &d.origin);
            w.write_word(d.decal as i32);
            w.write_short(d.entity as i32);
            if let Some(m) = d.model {
                w.write_word(m as i32);
            }
            w.write_byte(d.flags as i32);
            w.write_word(d.scale as i32);
        }
        Svc::RoomType(v) => w.write_short(*v as i32),
        Svc::RegisterUserMessage { id, size, name } => {
            w.write_byte(*id as i32);
            w.write_word(*size as i32);
            name.write(w);
        }
        Svc::PacketEntities(p) => snapshot::write_packet_entities_msg(w, t, p),
        Svc::ResourceList(l) => {
            w.write_ubits(l.resources.len() as u32, MAX_RESOURCE_BITS);
            for r in &l.resources {
                write_resource(w, r);
            }
            match &l.consistency {
                Some(list) => {
                    w.write_bit(true);
                    for c in list {
                        w.write_bit(true);
                        match *c {
                            Check::Delta(d) => {
                                w.write_bit(true);
                                w.write_ubits(d, 5);
                            }
                            Check::Absolute(i) => {
                                w.write_bit(false);
                                w.write_ubits(i, MAX_MODEL_BITS);
                            }
                        }
                    }
                    w.write_bit(false);
                }
                None => w.write_bit(false),
            }
        }
        Svc::DeltaMoveVars(sent) => codec::write_sent(w, &t[TableId::MoveVars], sent),
        Svc::ResourceRequest { spawncount, start } => {
            w.write_long(*spawncount);
            w.write_long(*start);
        }
        Svc::Customization(c) => {
            w.write_byte(c.player as i32);
            w.write_byte(c.kind as i32);
            c.name.write(w);
            w.write_short(c.index as i32);
            w.write_long(c.download_size);
            w.write_byte(c.flags as i32);
            if let Some(h) = &c.md5 {
                w.write_bytes(h);
            }
        }
        Svc::CrosshairAngle(a, b) => {
            w.write_char(*a as i32);
            w.write_char(*b as i32);
        }
        Svc::SoundFade(b) => w.write_bytes(b),
        Svc::Hltv(h) => match h {
            Hltv::Active => w.write_byte(0),
            Hltv::Status(b) => {
                w.write_byte(1);
                w.write_bytes(b);
            }
            Hltv::Listen(s) => {
                w.write_byte(2);
                s.write(w);
            }
            Hltv::Other(b) => w.write_byte(*b as i32),
        },
        Svc::Director(b) => {
            w.write_byte(b.len() as i32);
            w.write_bytes(b);
        }
        Svc::VoiceInit { codec, quality } => {
            codec.write(w);
            w.write_byte(*quality as i32);
        }
        Svc::VoiceData(v) => {
            w.write_byte(v.player as i32);
            if let Some((frames, size, data)) = &v.rest {
                w.write_byte(*frames as i32);
                w.write_short(*size as i32);
                if let Some(d) = data {
                    w.write_bytes(d);
                }
            }
        }
        Svc::QueryCvarValue2 { request_id, name } => {
            w.write_long(*request_id);
            name.write(w);
        }
        Svc::Exec { is_class, class } => {
            w.write_byte(*is_class as i32);
            if let Some(c) = class {
                w.write_byte(*c as i32);
            }
        }
        Svc::User(u) => {
            if let Some(s) = u.size {
                w.write_word(s as i32);
            }
            if let Some(b) = &u.body {
                w.write_bytes(b);
            }
        }
    }
}
