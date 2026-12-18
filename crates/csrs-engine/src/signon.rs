// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's side of a client's sign-on (S4 task 5c): its network state, its userinfo, and the three payloads
//! the transport sends as fragmented reliable buffers.
//!
//! | Command   | C handler     | Payload |
//! |-----------|---------------|---------|
//! | `connect` | `SV_ConnectClient` (`sv_client.c:440-536`) | none here; the slot is set up and the userinfo applied |
//! | `new`     | `SV_New_f` (`:1550-1600`) | `SV_SendServerdata` (`:1478-1530`), then the game's `ClientConnect`, the server info, the other players' userinfo |
//! | `sendres` | `SV_SendRes_f` (`:2021-2040`) | `SV_SendResources` (`sv_custom.c:544-566`): request, location, list, consistency |
//! | `spawn`   | `SV_Spawn_f`, `SV_PutClientInServer` (`:1300-1410`) | the sign-on buffer, `svc_setview`, `svc_signonnum 1` |
//! | `begin`   | `SV_Begin_f` (`:2175-2193`) | none; the client is spawned |
//!
//! **A fidelity fix over task 5c part 6:** the game's `ClientConnect` runs at `new`, after the server data is
//! written (`sv_client.c:1576`), not at `connect`.

use csrs_bitio::BitWriter;
use csrs_delta::codec;
use csrs_game::{ClientId, EntityStore, Game, Record};
use csrs_msg::svc::{self, Resource, ResourceList, ServerData, Svc};
use csrs_msg::Text;

use crate::info::{self, q_atoi, value_for_key};
use crate::msg::{self, buffer, NetState, MAX_DATAGRAM, MAX_INIT_MSG};
use crate::snapshot::Frame;
use crate::{Cx, Engine};

/// `DEFAULT_RATE`, `MIN_RATE`, `MAX_RATE` (`common/netchan.h`).
pub const DEFAULT_RATE: f64 = 9999.0;
pub const MIN_RATE: f64 = 1000.0;
pub const MAX_RATE: f64 = 100_000.0;
/// `VOICE_DEFAULT_CODEC` (`client/voice.h:42-45`).
pub const VOICE_CODEC: &str = "opus_custom_44k_512";
/// Resource types (`resourcetype_t`) and flags.
pub const T_SOUND: u32 = 0;
pub const T_MODEL: u32 = 2;
pub const T_DECAL: u32 = 3;
pub const T_GENERIC: u32 = 4;
pub const T_EVENTSCRIPT: u32 = 5;
pub const RES_FATALIFMISSING: u32 = 1;
/// `MAX_MODELS` (`protocol.h:109-110`): what `svc_serverdata` announces.
pub const MAX_MODELS: u16 = 1 << 12;

/// One client's network state on the engine side (the transport keeps the netchan and the sign-on machine).
#[derive(Clone, Debug)]
pub struct ClientNet {
    pub state: NetState,
    pub userinfo: String,
    /// `NET_AdrToString(cl->netchan.remote_address)`, for the game's `ClientConnect`; empty with no transport.
    pub address: String,
    /// `cl->listeners`: bit `r` set when client slot `r` hears this client's voice (`Voice_SetClientListening`).
    pub listeners: u32,
    /// `cl->userid`: unique per connection, from 1, never reused while the server runs.
    pub userid: i32,
    /// `cl->hashedcdkey`: the client's `uuid` protinfo key, 32 bytes and a NUL in a 34-byte buffer.
    pub hashedcdkey: [u8; 34],
    /// `netchan.rate`, bytes per second, from the `rate` userinfo key.
    pub rate: f64,
    /// `cl->next_messageinterval`: `1 / cl_updaterate`, bounded by `sv_minupdaterate`/`sv_maxupdaterate`.
    pub next_messageinterval: f64,
    pub next_messagetime: f64,
    /// `FCL_LOCAL_WEAPONS` (`cl_lw`), `FCL_PREDICT_MOVEMENT` (not `cl_nopred`), `FCL_LAG_COMPENSATION` (`cl_lc`).
    pub local_weapons: bool,
    pub predict_movement: bool,
    pub lag_compensation: bool,
    /// `FCL_RESEND_USERINFO`, `FCL_RESEND_MOVEVARS`, `FCL_SEND_NET_MESSAGE`.
    pub resend_userinfo: bool,
    pub resend_movevars: bool,
    pub send_net_message: bool,
    pub next_sendinfotime: f64,
    pub chokecount: i32,
    /// The netchan's `incoming_acknowledged` at the client's last message (for the ping average).
    pub incoming_acknowledged: u32,
    /// `cl->delta_sequence`: the frame the client acknowledged with `clc_delta` in its last message, -1 for none.
    pub delta_sequence: i32,
    pub frames: Vec<Frame>,
    /// What the engine wrote for the client's reliable stream, in order, not yet moved into the netchan.
    pub reliable: BitWriter,
    /// `cl->datagram`: unreliable messages for the next snapshot.
    pub datagram: BitWriter,
    /// `cl->pViewEntity`: `None` is the player itself.
    pub view_entity: Option<usize>,
    /// `FCL_FORCE_UNMODIFIED`: a consistency list was sent and the answer is still due.
    pub force_unmodified: bool,
    pub next_checkpingtime: f64,
    pub last_ping: i32,
    pub last_loss: i32,
    /// `cl->latency` (`SV_CalcClientTime`, at each client message), for lag compensation (S4-R R3).
    pub latency: f32,
    /// The netchan's `outgoing_sequence` when the client's message is read: the next frame to send (S4-R R3: the
    /// rewind looks back from it).
    pub outgoing_sequence: u32,
    /// `cl->connection_started`, host time.
    pub connection_started: f64,
    /// `cl->ignored_ents`: entities that did not fit the last snapshot.
    pub ignored_ents: usize,
    /// `cl->events`: the events for this client's next frame (`crate::event`).
    pub events: crate::event::EventQueue,
    /// The userinfo change penalty (`SV_ShouldUpdateUserinfo`, `sv_client.c:1665-1710`).
    pub userinfo_penalty: f32,
    pub userinfo_next_changetime: f64,
    pub userinfo_change_attempts: i32,
    /// `FCL_SKIP_NET_MESSAGE` (`SV_SkipUpdates`, `sv_frame.c:905-920`): set on spawned clients when a level change
    /// is queued; the next client message is not sent, and the flag cleared (`sv_frame.c:829-833`).
    pub skip_message: bool,
}

impl Default for ClientNet {
    fn default() -> Self {
        ClientNet {
            state: NetState::Free,
            userinfo: String::new(),
            address: String::new(),
            listeners: 0,
            userid: 0,
            hashedcdkey: [0; 34],
            rate: DEFAULT_RATE,
            next_messageinterval: 0.05,
            next_messagetime: 0.0,
            local_weapons: false,
            predict_movement: false,
            lag_compensation: false,
            resend_userinfo: false,
            resend_movevars: false,
            send_net_message: false,
            next_sendinfotime: 0.0,
            chokecount: 0,
            incoming_acknowledged: 0,
            delta_sequence: -1,
            frames: Vec::new(),
            reliable: buffer(csrs_netchan::chan::NET_MAX_MESSAGE),
            datagram: buffer(MAX_DATAGRAM),
            view_entity: None,
            force_unmodified: false,
            next_checkpingtime: 0.0,
            last_ping: 0,
            latency: 0.0,
            outgoing_sequence: 0,
            last_loss: 0,
            connection_started: 0.0,
            ignored_ents: 0,
            events: Vec::new(),
            userinfo_penalty: 0.0,
            userinfo_next_changetime: 0.0,
            userinfo_change_attempts: 0,
            skip_message: false,
        }
    }
}

/// `COM_IsSafeFileToDownload` (`common/common.c:737-800`).
pub fn safe_to_download(name: &str) -> bool {
    const BANNED: &[&str] = &["cfg", "lst", "ini", "log", "exe", "vbs", "com", "bat", "dll", "sys", "ps1", "lnk", "scr", "cpl", "msi", "url", "jar", "so", "sh", "dylib", "apk", "ipa"];
    if name.is_empty() {
        return false;
    }
    let ext = |s: &str| s.rsplit_once('.').filter(|(_, e)| !e.contains('/')).map_or(String::new(), |(_, e)| e.to_owned());
    if let Some(rest) = name.strip_prefix("!MD5") {
        return ext(name).is_empty() && name.len() == 36 && rest.bytes().all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c));
    }
    if !name.bytes().all(|c| (0x20..0x7f).contains(&c)) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains(['\\', ':', '~']) || lower.contains("..") || lower.starts_with('/') {
        return false;
    }
    let Some(dot) = lower.rfind('.') else { return false };
    if lower.len() - dot != 4 {
        return false;
    }
    let e = ext(&lower);
    !BANNED.iter().any(|b| *b == e)
}

impl<S: EntityStore> Engine<S> {
    /// `SV_CreateDecal( &sv.signon, … FDECAL_PERMANENT, 1.0 )` (`sv_game.c:492-513`): only while loading; dropped and
    /// counted when fewer than 20 bytes are left; `svc_bspdecal` with the origin as coordinates, the model only for
    /// an entity above 0, flags `FDECAL_PERMANENT` (1) and the scale 1.0 as `1.0 * 4096`.
    pub(crate) fn static_decal(&mut self, origin: csrs_game::Vec3, decal: u16, entity: i32, model: u16) {
        if self.state != crate::State::Loading {
            return;
        }
        if msg::bytes_left(&self.signon) < 20 {
            self.ignored_world_decals += 1;
            return;
        }
        let Some(t) = self.tables.clone() else { return };
        let coord = |v: f32| (v * 8.0f32) as i32 as i16;
        let d = svc::BspDecal {
            origin: [coord(origin[0]), coord(origin[1]), coord(origin[2])],
            decal,
            entity: entity as i16,
            model: (entity > 0).then_some(model),
            flags: 1,
            scale: 4096,
        };
        svc::write(&mut self.signon, &t, &Svc::BspDecal(d));
    }

    // ---- connect ----

    /// `SV_ConnectClient`'s engine part, after the transport admitted the client: the slot connected, a new user
    /// id, the CD key hash from `protinfo`, the default update interval, no delta, then the userinfo applied (which
    /// calls the game's `ClientUserInfoChanged`). The game's `ClientConnect` comes later, at `new`.
    pub fn net_connect<G>(&mut self, game: &mut G, c: ClientId, userinfo: &str, protinfo: &str, address: &str)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        if ci >= self.clients.len() {
            return;
        }
        let userid = self.next_userid;
        self.next_userid += 1;
        let backup = self.update_backup();
        let realtime = self.realtime;
        let frametime = self.frametime;
        let cl = &mut self.clients[ci];
        cl.net = ClientNet { state: NetState::Connected, userinfo: userinfo.to_owned(), userid, connection_started: realtime, address: address.to_owned(), ..ClientNet::default() };
        cl.net.frames = vec![Frame::default(); backup];
        let uuid = value_for_key(protinfo, "uuid").as_bytes();
        let n = uuid.len().min(32);
        cl.net.hashedcdkey[..n].copy_from_slice(&uuid[..n]);
        cl.name.clear();
        cl.physinfo.clear();
        self.userinfo_changed(game, ci);
        let cl = &mut self.clients[ci].net;
        cl.next_messagetime = realtime + frametime + cl.next_messageinterval;
    }

    /// `SV_UPDATE_BACKUP`: 64 frames in multiplayer, 16 in single player (`sv_init.c:820`).
    pub(crate) fn update_backup(&self) -> usize {
        if self.settings.max_clients <= 1 {
            16
        } else {
            64
        }
    }

    /// `SV_ShouldUpdateUserinfo`: a client changing its userinfo faster than the penalty window is ignored, and
    /// the window grows while it keeps trying. Single player is exempt.
    fn should_update_userinfo(&mut self, ci: usize) -> bool {
        if self.cvars.float("sv_userinfo_enable_penalty") == 0.0 || self.settings.max_clients <= 1 {
            return true;
        }
        let mult = self.cvars.float("sv_userinfo_penalty_multiplier");
        let attempts_max = self.cvars.float("sv_userinfo_penalty_attempts") as i32;
        let initial = self.cvars.float("sv_userinfo_penalty_time");
        let realtime = self.realtime;
        let n = &mut self.clients[ci].net;
        let mut allow = true;
        if n.userinfo_penalty == 0.0 {
            n.userinfo_penalty = initial;
        }
        if realtime < n.userinfo_next_changetime + f64::from(n.userinfo_penalty * mult) {
            if realtime < n.userinfo_next_changetime && n.userinfo_change_attempts > 0 {
                allow = false;
            }
            n.userinfo_change_attempts += 1;
        }
        if n.userinfo_change_attempts >= attempts_max {
            n.userinfo_penalty *= mult;
            n.userinfo_change_attempts = 0;
        }
        n.userinfo_next_changetime = realtime + f64::from(n.userinfo_penalty * mult);
        allow
    }

    /// `SV_UserinfoChanged` (`sv_client.c:1754-1857`): the name trimmed, `console` and empty names replaced, a
    /// duplicate of a spawned player's name numbered; the rate, prediction, lag compensation and weapon prediction
    /// flags and the update interval read; then the game's `ClientUserInfoChanged`, and the name copied to the
    /// slot and to `netname`.
    pub(crate) fn userinfo_changed<G>(&mut self, game: &mut G, ci: usize)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        if self.clients[ci].net.userinfo.is_empty() || !self.should_update_userinfo(ci) {
            return;
        }
        if !csrs_signon::server::info_valid(&self.clients[ci].net.userinfo) {
            return;
        }
        let set = |s: &str, k: &str, v: &str| info::set_value_for_key(s, k, v, info::MAX_INFO_STRING).unwrap_or_else(|| s.to_owned());
        let mut ui = self.clients[ci].net.userinfo.clone();
        let raw = value_for_key(&ui, "name").to_owned();
        let mut name1 = raw.trim_matches(|c: char| c.is_ascii_whitespace() || c.is_ascii_control()).to_owned();
        if name1.eq_ignore_ascii_case("console") {
            ui = set(&ui, "name", "unnamed");
        } else if name1 != raw {
            ui = set(&ui, "name", &name1);
        }
        if name1.is_empty() {
            ui = set(&ui, "name", "unnamed");
            name1 = "unnamed".to_owned();
        }
        let mut dupc = 1u32;
        let mut cl_name = name1.clone();
        loop {
            let val = value_for_key(&ui, "name").to_owned();
            let dup = (0..self.clients.len()).any(|j| j != ci && self.clients[j].spawned() && self.clients[j].name.eq_ignore_ascii_case(&val));
            if !dup {
                break;
            }
            let name2 = format!("{name1} ({dupc})");
            let Some(next) = info::set_value_for_key(&ui, "name", &name2, info::MAX_INFO_STRING) else {
                // Departure from C (docs/s4r-remediation.md, D1): C retries the refused name for ever, so two
                // players named `noob..` hang the server. The base is made storable once, and numbering goes on.
                let fit = storable_name(&name1);
                if fit == name1 {
                    debug_assert!(false, "a storable base name was refused: {name1:?}");
                    break;
                }
                name1 = fit;
                continue;
            };
            dupc += 1;
            ui = next;
            cl_name = name2;
        }
        let n = &mut self.clients[ci].net;
        let rate = q_atoi(value_for_key(&ui, "rate"));
        n.rate = if rate <= 0 { DEFAULT_RATE } else { f64::from(rate) }.clamp(MIN_RATE, MAX_RATE);
        n.predict_movement = q_atoi(value_for_key(&ui, "cl_nopred")) == 0;
        n.lag_compensation = q_atoi(value_for_key(&ui, "cl_lc")) != 0;
        n.local_weapons = q_atoi(value_for_key(&ui, "cl_lw")) != 0;
        let ival = match q_atoi(value_for_key(&ui, "cl_updaterate")) {
            v if v <= 0 => 20,
            v => v,
        };
        // `SV_CheckUpdateRate`, in the C's mix of float and double.
        let mut interval = 1.0 / f64::from(ival);
        let maxr = self.cvars.float("sv_maxupdaterate");
        let minr = self.cvars.float("sv_minupdaterate");
        if maxr != 0.0 && interval < f64::from(1.0f32 / maxr) {
            interval = f64::from(1.0f32 / maxr);
        }
        if minr != 0.0 && interval > f64::from(1.0f32 / minr) {
            interval = f64::from(1.0f32 / minr);
        }
        // `SV_CheckRate` returns the rate unchanged on every path (`sv_client.c:1729-1745`): kept.
        let n = &mut self.clients[ci].net;
        n.next_messageinterval = interval;
        n.userinfo = ui.clone();
        self.clients[ci].name = cl_name;
        let c = ClientId(ci as u8);
        let i = c.entity_index() as usize;
        if self.in_use(i) {
            self.event(game, "dll.ClientUserInfoChanged", Some(i), |g, cx| g.userinfo_changed(cx, c, &ui));
            self.deliver_freed(game);
        }
        let name = value_for_key(&self.clients[ci].net.userinfo, "name").to_owned();
        self.clients[ci].name = name.clone();
        if self.in_use(i) {
            let s = self.store.alloc_string(&name);
            self.rec_mut(i).set_netname(s);
        }
    }

    /// `SV_FullClientUpdate` (`sv_client.c:1192-1224`): the userinfo applied again, then `svc_updateuserinfo` with
    /// the slot, the user id and, for a named client, the userinfo without `_` keys and the MD5 of the CD key hash.
    pub(crate) fn full_client_update<G>(&mut self, game: &mut G, ci: usize, w: &mut BitWriter)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.userinfo_changed(game, ci);
        let cl = &self.clients[ci];
        let info = (!cl.name.is_empty()).then(|| (Text::new(info::remove_prefixed_keys(&cl.net.userinfo, '_').as_bytes()), crate::net::md5(&cl.net.hashedcdkey)));
        let m = Svc::UpdateUserInfo { slot: ci as u8, userid: cl.net.userid, info };
        if let Some(t) = self.tables.as_ref() {
            svc::write(w, t, &m);
        }
    }

    // ---- new ----

    /// `SV_New_f`: the sign-on data, or the game's refusal (the transport then rejects and drops the client).
    pub fn net_new<G>(&mut self, game: &mut G, c: ClientId) -> Result<BitWriter, String>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        let mut msg = buffer(MAX_INIT_MSG);
        self.write_serverdata(&mut msg, ci);
        let name = self.clients[ci].name.clone();
        self.client_connect(game, c, &name)?;
        let t = self.tables.as_ref().ok_or("no delta tables")?;
        svc::write(&mut msg, t, &Svc::StuffText(Text::new(format!("fullserverinfo \"{}\"\n", self.cvars.serverinfo()).as_bytes())));
        for j in 0..self.clients.len() {
            if self.clients[j].spawned() && self.in_use(j + 1) {
                self.full_client_update(game, j, &mut msg);
            }
        }
        self.clients[ci].lastcmd = csrs_game::UserCmd::default();
        Ok(msg)
    }

    /// `SV_SendServerdata` (`sv_client.c:1478-1530`).
    fn write_serverdata(&mut self, w: &mut BitWriter, ci: usize) {
        self.refresh_movevars();
        let Some(t) = self.tables.as_ref() else { return };
        if self.settings.max_clients > 1 {
            let banner = format!("\n^3BUILD {} SERVER (0 CRC)\nServer #{}\n", self.settings.build_number, self.spawncount);
            svc::write(w, t, &Svc::Print(Text::new(banner.as_bytes())));
        }
        // The map title as the world's bytes (D24: lossless; the client gets them as C sends them).
        let title = self.store.string_bytes(self.rec(0).message()).into_owned();
        let d = ServerData {
            protocol: csrs_signon::oob::PROTOCOL_VERSION,
            spawncount: self.spawncount,
            map_crc: self.map_crc as i32,
            playernum: ci as u8,
            maxclients: self.settings.max_clients,
            max_edicts: self.settings.max_edicts as u16,
            // `MAX_MODELS` (`protocol.h:109-110`, 12 bits), the protocol's limit, not the precache table's size.
            max_models: MAX_MODELS,
            map: Text::new(self.map_name.as_bytes()),
            title: Text::new(&title),
            background: false,
            gamefolder: Text::new(self.settings.game_folder.as_bytes()),
            features: self.settings.host_features,
            hulls: hull_bytes(&self.hulls),
        };
        svc::write(w, t, &Svc::ServerData(d));
        t.write_description(w);
        let zeros = vec![0u8; self.movevars_wire.len()];
        let _ = codec::write_movevars(w, t, self.encoder.as_mut(), &zeros, &self.movevars_wire);
        for m in &self.user_msgs {
            msg::write_user_reg(w, m);
        }
        for (i, ls) in self.light_styles.iter().enumerate() {
            if !ls.pattern.is_empty() {
                svc::write(w, t, &Svc::LightStyle { style: i as u8, pattern: Text::new(ls.pattern.as_bytes()), time: ls.time });
            }
        }
    }

    // ---- sendres ----

    /// `SV_SendResources`: `svc_resourcerequest`, `svc_resourcelocation` when `sv_downloadurl` is set, then the
    /// resource list and the consistency list ([`Engine::consistency_checks`]).
    pub fn net_resources(&mut self, c: ClientId) -> BitWriter {
        let mut msg = buffer(MAX_INIT_MSG);
        let consistency = self.consistency_checks(c);
        let Some(t) = self.tables.as_ref() else { return msg };
        svc::write(&mut msg, t, &Svc::ResourceRequest { spawncount: self.spawncount, start: 0 });
        let url = self.cvars.string("sv_downloadurl");
        if !url.is_empty() && url.len() < 256 {
            svc::write(&mut msg, t, &Svc::ResourceLocation(Text::new(url.as_bytes())));
        }
        svc::write(&mut msg, t, &Svc::ResourceList(ResourceList { resources: self.resource_list.clone(), consistency }));
        msg
    }

    // ---- spawn ----

    /// `SV_PutClientInServer` for a transport client: the game part ([`Engine::put_in_server`]), the map's CD track
    /// if the game named one (`cd loop %3d`, `sv_client.c:1366-1371`), then the sign-on buffer, `svc_setview` and
    /// `svc_signonnum 1`.
    pub fn net_spawn<G>(&mut self, game: &mut G, c: ClientId) -> BitWriter
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        let track = self.put_in_server(game, c);
        let mut msg = buffer(MAX_INIT_MSG + 0x200);
        if let (true, Some(t)) = (track != 0, self.tables.as_ref()) {
            svc::write(&mut msg, t, &Svc::StuffText(Text::new(format!("cd loop {track:3}\n").as_bytes())));
        }
        msg::append(&mut msg, &self.signon);
        let view = self.clients[ci].net.view_entity.unwrap_or(c.entity_index() as usize);
        if let Some(t) = self.tables.as_ref() {
            svc::write(&mut msg, t, &Svc::SetView(view as u16));
            svc::write(&mut msg, t, &Svc::SignonNum(1));
        }
        msg
    }

    /// `SV_Begin_f`: the client is spawned, its command clock starts, and `PlayerPreThink` runs once.
    pub fn net_begin<G>(&mut self, game: &mut G, c: ClientId)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        if let Some(cl) = self.clients.get_mut(usize::from(c.0)) {
            cl.net.state = NetState::Spawned;
        }
        self.begin(game, c);
    }

    /// The transport says what state a client is in (`cl->state`), for routing.
    pub fn set_net_state(&mut self, c: ClientId, state: NetState) {
        if let Some(cl) = self.clients.get_mut(usize::from(c.0)) {
            cl.net.state = state;
        }
    }

    /// `SV_DropClient`'s engine part for a transport client: `ClientDisconnect` if it was spawned (C calls it only
    /// then), the slot a zombie, its userinfo and frames gone, and every other client told the slot is empty.
    pub fn net_drop<G>(&mut self, game: &mut G, c: ClientId)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let ci = usize::from(c.0);
        let Some(cl) = self.clients.get(ci) else { return };
        if matches!(cl.net.state, NetState::Zombie | NetState::Free) {
            return;
        }
        let spawned = cl.net.state == NetState::Spawned;
        if spawned {
            self.drop_client(game, c);
        }
        let cl = &mut self.clients[ci];
        cl.active = false;
        cl.cmd_clock = crate::client::CmdClock::default();
        cl.name.clear();
        cl.physinfo.clear();
        let userid = cl.net.userid;
        let hash = cl.net.hashedcdkey;
        cl.net = ClientNet { state: NetState::Zombie, userid, hashedcdkey: hash, ..ClientNet::default() };
        let mut w = std::mem::replace(&mut self.reliable_datagram, BitWriter::new(0));
        self.full_client_update(game, ci, &mut w);
        self.reliable_datagram = w;
    }

    /// The engine's pending reliable bits for a client, taken (the transport writes them into the netchan).
    pub fn take_reliable(&mut self, c: ClientId) -> Option<BitWriter> {
        let cl = self.clients.get_mut(usize::from(c.0))?;
        if cl.net.reliable.pos() == 0 {
            return None;
        }
        let fresh = buffer(cl.net.reliable.capacity_bits() / 8);
        Some(std::mem::replace(&mut cl.net.reliable, fresh))
    }

    /// `SV_SetInfo_f` (`sv_client.c:1864-1875`): one userinfo key changed by the client (`*` keys refused, as
    /// `Info_SetValueForKey` refuses them); the userinfo goes out again at the next frame.
    pub fn net_setinfo(&mut self, c: ClientId, key: &str, value: &str) {
        let Some(cl) = self.clients.get_mut(usize::from(c.0)) else { return };
        if key == "*hltv" || key.starts_with('*') {
            return;
        }
        if let Some(ui) = info::set_value_for_key(&cl.net.userinfo, key, value, info::MAX_INFO_STRING) {
            cl.net.userinfo = ui;
        }
        if matches!(cl.net.state, NetState::Connected | NetState::Spawned) {
            cl.net.resend_userinfo = true;
        }
    }

    /// `SV_UpdateToReliableMessages` (`sv_frame.c:736-806`): spawned clients whose userinfo changed (at most once a
    /// second each) are announced to everyone, and those just put in the server get the movevars whole; then the
    /// shared reliable buffer goes to every client from connected up and the shared unreliable buffer to each
    /// client's own, and both are cleared.
    pub(crate) fn update_to_reliable_messages<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let realtime = self.realtime;
        for ci in 0..self.clients.len() {
            if !self.clients[ci].spawned() || !self.in_use(ci + 1) {
                continue;
            }
            let n = &self.clients[ci].net;
            if n.resend_userinfo && n.next_sendinfotime <= realtime && msg::bytes_left(&self.reliable_datagram) >= n.userinfo.len() + 6 {
                let mut w = std::mem::replace(&mut self.reliable_datagram, BitWriter::new(0));
                self.full_client_update(game, ci, &mut w);
                self.reliable_datagram = w;
                let n = &mut self.clients[ci].net;
                n.resend_userinfo = false;
                n.next_sendinfotime = realtime + 1.0;
            }
            if self.clients[ci].net.resend_movevars {
                // `SV_FullUpdateMovevars`: the delta from zeros, whatever changed.
                if let Some(t) = self.tables.as_ref() {
                    let zeros = vec![0u8; self.movevars_wire.len()];
                    let _ = codec::write_movevars(&mut self.clients[ci].net.reliable, t, self.encoder.as_mut(), &zeros, &self.movevars_wire);
                }
                self.clients[ci].net.resend_movevars = false;
            }
        }
        if self.datagram.overflowed() {
            self.messages.push("sv.datagram overflowed!".into());
            self.datagram.clear();
        }
        for ci in 0..self.clients.len() {
            if !matches!(self.clients[ci].net.state, NetState::Connected | NetState::Spawned) {
                continue;
            }
            let n = &mut self.clients[ci].net;
            msg::append(&mut n.reliable, &self.reliable_datagram);
            if self.datagram.bytes_written() < msg::bytes_left(&n.datagram) {
                msg::append(&mut n.datagram, &self.datagram);
            } else {
                let name = self.clients[ci].name.clone();
                self.messages.push(format!("Ignoring unreliable datagram for {name}, would overflow"));
            }
        }
        self.reliable_datagram.clear();
        self.datagram.clear();
    }

    /// After a client message: `svgame.globals->frametime` and `->time` are the server's again
    /// (`sv_main.c:430-431`).
    pub(crate) fn restore_globals(&mut self) {
        self.globals_time = self.time;
        self.globals_frametime = self.frametime;
    }

    // ---- activation: baselines and the resource list ----

    /// `SV_CreateGenericResources` (`sv_init.c:350-366`): `maps/<map>.res` and `reslist.txt`, then the WADs the
    /// map's textures come from. On a dedicated server no sound format is loadable, so every listed file, sounds
    /// included, is a generic resource (`Sound_SupportedFileFormat` has no formats under `XASH_DEDICATED`,
    /// `snd_utils.c:28-35`).
    pub(crate) fn create_generic_resources(&mut self) {
        let res = format!("maps/{}.res", self.map_name);
        for file in [res.as_str(), "reslist.txt"] {
            let Some(text) = self.resources.load(file) else { continue };
            for tok in csrs_text::parse::tokens(&text, 256, csrs_text::parse::Flags::NONE) {
                let name = String::from_utf8_lossy(&tok.text).into_owned();
                if safe_to_download(&name) {
                    self.generic_index(&name.replace('\\', "/"));
                }
            }
        }
        for (wad, usage) in self.wad_usage.clone() {
            if usage > 0 {
                self.generic_index(&wad);
            }
        }
    }

    /// `SV_GenericIndex`: the file's index in the generic table, added if new (case-insensitive).
    pub(crate) fn generic_index(&mut self, name: &str) -> u16 {
        if name.is_empty() {
            return 0;
        }
        if let Some(i) = self.generic.iter().position(|g| g.eq_ignore_ascii_case(name)).filter(|&i| i > 0) {
            return i as u16;
        }
        if self.generic.len() >= 512 {
            self.messages.push("MAX_CUSTOM limit exceeded".into());
            return 0;
        }
        self.generic.push(name.to_owned());
        (self.generic.len() - 1) as u16
    }

    /// `SV_CreateBaseline` (`sv_init.c:458-540`): the voice codec into the sign-on buffer (multiplayer), then a
    /// baseline for each slot in use that is a player slot or has a model, from the game's `CreateBaseline`, then
    /// `svc_spawnbaseline` with each one delta-coded from zeros. No instanced baselines (no game here makes any).
    pub(crate) fn create_baseline<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        self.baselines = vec![None; self.settings.max_edicts];
        self.instanced.clear();
        self.last_valid_baseline = 0;
        let Some(t) = self.tables.clone() else { return };
        if self.settings.max_clients > 1 || self.cvars.float("sv_voice_singleplayer") != 0.0 {
            let q = self.cvars.float("sv_voicequality") as i32 as u8;
            svc::write(&mut self.signon, &t, &Svc::VoiceInit { codec: Text::new(VOICE_CODEC.as_bytes()), quality: q });
        }
        let player_model = self.models.iter().position(|m| m.eq_ignore_ascii_case("models/player.mdl")).map_or(csrs_game::ModelIndex::NONE, |i| csrs_game::ModelIndex(i as u16));
        let hull = (self.hulls.mins[0], self.hulls.maxs[0]);
        let maxc = usize::from(self.settings.max_clients);
        let mut list = Vec::new();
        for i in 0..self.num_entities {
            if !self.in_use(i) {
                continue;
            }
            let player = i != 0 && i <= maxc;
            if !player && self.rec(i).modelindex() == csrs_game::ModelIndex::NONE {
                continue;
            }
            let id = self.id_of(i);
            let beam = msg::is_beam(self.rec(i));
            let mut s = game.baseline(&mut crate::cx::NetCx::new(self), id, player, player_model, hull);
            if s.entity_type == 0 {
                s.entity_type = if beam { csrs_game::net::ENTITY_BEAM } else { csrs_game::net::ENTITY_NORMAL };
            }
            let img = crate::wire::entity_image(i as u16, &s);
            self.baselines[i] = Some(img.clone());
            self.last_valid_baseline = i as i32;
            list.push((if player { codec::DeltaType::Player } else { codec::DeltaType::Entity }, img));
        }
        let max_edicts = self.settings.max_edicts as i32;
        if let Err(e) = csrs_delta::snapshot::write_spawnbaseline(&mut self.signon, &t, self.encoder.as_mut(), &list, &[], max_edicts) {
            self.messages.push(format!("spawnbaseline: {e:?}"));
        }
    }

    /// `SV_CreateResourceList` (`sv_init.c:376-430`): generic files, sounds (sentences once, as `!`), models (with
    /// their precache flags; inline models have no size), decals (none: the loop at `sv_init.c:422` starts at index 0
    /// and stops at the first empty name, and decal names are kept from index 1, `host.c:555-568`, so it never adds
    /// one, although the list holds the `decals.wad` names), events. Sizes are the files' sizes, -1 when missing
    /// (`FS_FileSize`).
    pub(crate) fn create_resource_list(&mut self) {
        let mut out = Vec::new();
        let size = |e: &Self, p: &str| e.resources.size(p).map_or(-1, |n| n as i32);
        let push = |out: &mut Vec<Resource>, kind: u32, name: &str, sz: i32, flags: u32, index: usize| {
            out.push(Resource { kind, name: Text::new(name.as_bytes()), index: index as u32, download_size: sz, flags: flags & 3, md5: None, reserved: None });
        };
        for (i, g) in self.generic.iter().enumerate().skip(1) {
            push(&mut out, T_GENERIC, g, size(self, g), RES_FATALIFMISSING, i);
        }
        let mut sentence_sent = false;
        for (i, s) in self.sounds.iter().enumerate().skip(1) {
            if s.starts_with('!') {
                if !sentence_sent {
                    push(&mut out, T_SOUND, "!", 0, RES_FATALIFMISSING, i);
                    sentence_sent = true;
                }
            } else {
                push(&mut out, T_SOUND, s, size(self, &format!("sound/{s}")), 0, i);
            }
        }
        for (i, m) in self.models.iter().enumerate().skip(1) {
            let sz = if m.starts_with('*') { 0 } else { size(self, m) };
            push(&mut out, T_MODEL, m, sz, u32::from(self.model_flags.get(i).copied().unwrap_or(0)), i);
        }
        for (i, ev) in self.events.iter().enumerate().skip(1) {
            push(&mut out, T_EVENTSCRIPT, ev, size(self, ev), RES_FATALIFMISSING, i);
        }
        let _ = T_DECAL;
        self.resource_list = out;
    }
}

/// `svc_serverdata`'s hull bytes (`sv_client.c:1505-1509`): for each hull and axis, the minimum then the maximum,
/// each as a signed char.
pub(crate) fn hull_bytes(h: &csrs_world::pm::PlayerHulls) -> [u8; 24] {
    let mut out = [0u8; 24];
    for i in 0..12 {
        out[2 * i] = h.mins[i / 3][i % 3] as i32 as i8 as u8;
        out[2 * i + 1] = h.maxs[i / 3][i % 3] as i32 as i8 as u8;
    }
    out
}

/// A name base that `Info_SetValueForKey` accepts with a ` (NNN)` suffix: no `\\`, `"` or `..`, and short enough
/// (127 bytes with the suffix, cut on a character boundary); `unnamed` if nothing is left.
fn storable_name(name: &str) -> String {
    let mut s: String = name.chars().filter(|&c| c != '\\' && c != '"').collect();
    while s.contains("..") {
        s = s.replace("..", ".");
    }
    let mut end = s.len().min(120);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    if s.is_empty() {
        "unnamed".to_owned()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storable_names_are_accepted_with_any_suffix() {
        for raw in ["noob..", "a...b", "\"q\"", "..", &"x".repeat(127), &"é".repeat(63)] {
            let base = storable_name(raw);
            assert!(info::set_value_for_key("", "name", &format!("{base} (999)"), info::MAX_INFO_STRING).is_some(), "{raw:?} -> {base:?}");
            assert_eq!(storable_name(&base), base, "idempotent");
        }
        assert_eq!(storable_name("noob.."), "noob.");
        assert_eq!(storable_name(".."), ".");
        assert_eq!(storable_name("\"\""), "unnamed");
    }

    #[test]
    fn download_safety() {
        assert!(safe_to_download("maps/de_dust2.txt"));
        assert!(safe_to_download("sound/ambience/wind.wav"));
        assert!(!safe_to_download("server.cfg"));
        assert!(!safe_to_download("../x.wav"));
        assert!(!safe_to_download("a\\b.wav"));
        assert!(!safe_to_download("noext"));
        assert!(!safe_to_download("x.jpeg"));
        assert!(safe_to_download("!MD50123456789ABCDEF0123456789ABCDEF"));
    }

    #[test]
    fn hulls_interleave_min_and_max() {
        let h = csrs_world::pm::PlayerHulls { mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0; 3]], maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 18.0], [0.0; 3], [32.0; 3]] };
        let b = hull_bytes(&h);
        assert_eq!(&b[..6], &[0xF0, 0x10, 0xF0, 0x10, 0xDC, 0x24]);
    }
}
