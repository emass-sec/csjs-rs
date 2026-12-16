// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-client snapshots (S4 task 5c): `SV_SendClientDatagram` and what it calls (`engine/server/sv_frame.c`).
//!
//! **The frame ring.** Each client keeps `SV_UPDATE_BACKUP` frames (64 in multiplayer), indexed by the outgoing
//! netchan sequence the frame was sent with. A frame holds what the client was sent: its client data, its weapon
//! data and its entity states, as protocol byte images. When the client acknowledges a frame (`clc_delta`, a
//! sequence byte, in each of its messages), the next snapshot is delta-coded against that frame; with no
//! acknowledgment, or one whose entities are too old (`first_entity` fell out of the shared window,
//! `sv_frame.c:244-252`), it is sent whole.
//!
//! **One snapshot** (`SV_SendClientDatagram`, `:675-715`):
//! 1. `svc_time` (the simulation time, a float);
//! 2. `SV_WriteClientdataToMessage` (`:516-590`): `svc_choke` if packets were choked, `svc_setangle`/`svc_addangle`
//!    for a `fixangle` the game set (then reset), `svc_clientdata` from the game's `UpdateClientData`, weapon data
//!    from `GetWeaponData` for a client that predicts weapons;
//! 3. `SV_WriteEntitiesToClient` (`:605-660`): the game's `SetupVisibility` once, `AddToFullPack` for every slot in
//!    use (player slots only when spawned), at most 2047 entities, sorted by number; `svc_packetentities` or
//!    `svc_deltapacketentities`; pings when the client holds the score key (`IN_SCORE`);
//! 4. the client's own unreliable buffer, if it fits; otherwise it is dropped (and always cleared).
//!
//! The game's network events get a [`crate::cx::NetCx`]: queries only.

use csrs_bitio::BitWriter;
use csrs_delta::layout::{layout, StructId};
use csrs_delta::snapshot::{emit_packet_entities, write_clientdata, ServerCtx};
use csrs_game::{ClientId, EntFlags, EntityStore, Game, PackCandidate, Record};
use csrs_msg::svc::{self, Svc};

use crate::cx::NetCx;
use crate::msg::{self, buffer, MAX_DATAGRAM};
use crate::{Cx, Engine};

/// `MAX_VISIBLE_PACKET` (`protocol.h:98-99`): at most this many entities minus one per snapshot.
pub const MAX_VISIBLE_PACKET: usize = 2048;
/// `EF_REQUEST_PHS`: the entity is tested against the viewer's PAS instead of its PVS.
const EF_REQUEST_PHS: i32 = 1 << 23;
/// `IN_SCORE`: the client is looking at the score board.
const IN_SCORE: u16 = 1 << 15;
/// `NUM_PACKET_ENTITIES` (`netchan.h:79`), for the shared window size.
const NUM_PACKET_ENTITIES: u64 = 256;

/// One sent frame (`client_frame_t`).
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// Host time it was sent; `ping_time` is filled when the client acknowledges it (-1 until then).
    pub senttime: f64,
    pub ping_time: f32,
    /// `clientdata_t` image (empty: never sent, read as zeros).
    pub clientdata: Vec<u8>,
    /// 64 `weapon_data_t` images, kept from older frames when the game sends none (as the C leaves the array).
    pub weapondata: Vec<Vec<u8>>,
    /// The entity states sent, sorted by number.
    pub entities: Vec<Vec<u8>>,
    /// Where these entities began in the server-wide count (`svs.next_client_entities`).
    pub first_entity: u64,
}

pub(crate) fn zero(id: StructId) -> Vec<u8> {
    vec![0; layout(id).size]
}

impl<S: EntityStore> Engine<S> {
    /// The window of entity states the C server keeps (`svs.num_client_entities`, `sv_init.c:824`).
    fn num_client_entities(&self) -> u64 {
        u64::from(self.settings.max_clients) * self.update_backup() as u64 * NUM_PACKET_ENTITIES
    }

    /// `SV_SendClientDatagram`'s message for a spawned client, as the frame for `outgoing_sequence`. `None` when the
    /// engine has no delta tables (no network).
    pub fn client_datagram<G>(&mut self, game: &mut G, c: ClientId, outgoing_sequence: u32) -> Option<BitWriter>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        // `SV_SendClientMessages` (`sv_frame.c:822-895`) makes each client `sv.current_client` while its message is
        // built: the game's encoders (`pfnGetCurrentPlayer`) and `SND_FILTER_CLIENT` see it.
        let old = self.current_client.replace(c);
        self.encoder.set_current_player(i32::from(c.0));
        let w = self.client_datagram_as_current(game, c, outgoing_sequence);
        self.encoder.set_current_player(old.map_or(-1, |o| i32::from(o.0)));
        self.current_client = old;
        w
    }

    fn client_datagram_as_current<G>(&mut self, game: &mut G, c: ClientId, outgoing_sequence: u32) -> Option<BitWriter>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let t = self.tables.clone()?;
        let ci = usize::from(c.0);
        let mut w = buffer(MAX_DATAGRAM);
        svc::write(&mut w, &t, &Svc::Time(self.time as f32));
        self.write_clientdata_to_message(game, &t, ci, outgoing_sequence, &mut w);
        self.write_entities_to_client(game, &t, ci, outgoing_sequence, &mut w);
        let net = &mut self.clients[ci].net;
        if !net.datagram.overflowed() && net.datagram.bytes_written() < msg::bytes_left(&w) {
            let d = std::mem::replace(&mut net.datagram, buffer(MAX_DATAGRAM));
            msg::append(&mut w, &d);
        }
        self.clients[ci].net.datagram.clear();
        if w.overflowed() {
            self.messages.push(format!("datagram overflowed for {}", self.clients[ci].name));
            w.clear();
        }
        Some(w)
    }

    fn frame_slot(&self, seq: u32) -> usize {
        seq as usize & (self.update_backup() - 1)
    }

    /// `SV_WriteClientdataToMessage`.
    fn write_clientdata_to_message<G>(&mut self, game: &mut G, t: &csrs_delta::table::Tables, ci: usize, seq: u32, w: &mut BitWriter)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let c = ClientId(ci as u8);
        let i = c.entity_index() as usize;
        let slot = self.frame_slot(seq);
        let realtime = self.realtime;
        {
            let f = &mut self.clients[ci].net.frames[slot];
            f.senttime = realtime;
            f.ping_time = -1.0;
        }
        if self.clients[ci].net.chokecount != 0 {
            svc::write(w, t, &Svc::Choke);
            self.clients[ci].net.chokecount = 0;
        }
        if self.in_use(i) {
            let r = self.rec(i);
            match r.fixangle() {
                1 => {
                    let a = r.angles();
                    w.write_ubits(u32::from(svc::SETANGLE), 8);
                    for x in a {
                        w.write_bit_angle(x, 16);
                    }
                }
                2 => {
                    let yaw = r.avelocity()[1];
                    w.write_ubits(u32::from(svc::ADDANGLE), 8);
                    w.write_bit_angle(yaw, 16);
                    let mut av = r.avelocity();
                    av[1] = 0.0;
                    self.rec_mut(i).set_avelocity(av);
                }
                _ => {}
            }
            self.rec_mut(i).set_fixangle(0);
        }
        let local_weapons = self.clients[ci].net.local_weapons;
        let cd = game.client_data(&mut NetCx::new(self), c, local_weapons);
        let image = crate::wire::clientdata_image(&cd, &self.clients[ci].physinfo);
        let weapons = if local_weapons { game.weapon_data(&mut NetCx::new(self), c) } else { None };
        let ds = self.clients[ci].net.delta_sequence;
        let backup = self.update_backup();
        let net = &mut self.clients[ci].net;
        net.frames[slot].clientdata = image;
        let has_weapons = weapons.is_some();
        if let Some(wd) = weapons {
            net.frames[slot].weapondata = wd.iter().map(crate::wire::weapon_image).collect();
        }
        let (from_cd, from_wd) = if ds == -1 {
            (zero(StructId::ClientData), Vec::new())
        } else {
            let f = &net.frames[ds as usize & (backup - 1)];
            let cd = if f.clientdata.is_empty() { zero(StructId::ClientData) } else { f.clientdata.clone() };
            (cd, f.weapondata.clone())
        };
        let to = &net.frames[slot];
        let full = |v: &Vec<Vec<u8>>| -> Vec<Vec<u8>> { (0..csrs_delta::snapshot::MAX_LOCAL_WEAPONS).map(|k| v.get(k).cloned().unwrap_or_else(|| zero(StructId::WeaponData))).collect() };
        let (wf, wt) = (full(&from_wd), full(&to.weapondata));
        let weapons_arg = has_weapons.then_some((wf.as_slice(), wt.as_slice()));
        let delta = (ds != -1).then_some(ds as u8);
        let timebase = self.time;
        if let Err(e) = write_clientdata(w, t, self.encoder.as_mut(), delta, &from_cd, &to.clientdata, weapons_arg, timebase) {
            self.messages.push(format!("clientdata: {e:?}"));
        }
    }

    /// `SV_WriteEntitiesToClient` with `SV_AddEntitiesToPacket` and `SV_EmitPacketEntities`.
    fn write_entities_to_client<G>(&mut self, game: &mut G, t: &csrs_delta::table::Tables, ci: usize, seq: u32, w: &mut BitWriter)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let c = ClientId(ci as u8);
        let slot = self.frame_slot(seq);
        let host_flags = i32::from(self.clients[ci].net.local_weapons);
        let maxc = usize::from(self.settings.max_clients);
        let sets = game.setup_visibility(&mut NetCx::new(self), c);
        let mut states: Vec<Vec<u8>> = Vec::new();
        let mut not_sent = 0usize;
        for e in 1..self.num_entities {
            if !self.in_use(e) {
                continue;
            }
            let player = e <= maxc;
            if player && !self.clients[e - 1].spawned() {
                continue;
            }
            let use_pas = self.rec(e).effects() & EF_REQUEST_PHS != 0;
            let cand = PackCandidate { viewer: c, entity: self.id_of(e), host_flags, player, use_pas };
            if let Some(s) = game.add_to_full_pack(&mut NetCx::new(self), &cand, &sets) {
                if states.len() < MAX_VISIBLE_PACKET - 1 {
                    states.push(crate::wire::entity_image(e as u16, &s));
                } else {
                    not_sent += 1;
                }
            }
        }
        if not_sent != self.clients[ci].net.ignored_ents {
            if not_sent > 0 {
                self.messages.push(format!("Too many entities in visible packet list. Ignored {not_sent} entities"));
            }
            self.clients[ci].net.ignored_ents = not_sent;
        }
        let number = |s: &Vec<u8>| i32::from_le_bytes(s[4..8].try_into().unwrap());
        states.sort_by_key(number);
        let first = self.next_client_entities;
        self.next_client_entities += states.len() as u64;
        let window = self.num_client_entities();
        let backup = self.update_backup();
        let ds = self.clients[ci].net.delta_sequence;
        {
            let f = &mut self.clients[ci].net.frames[slot];
            f.first_entity = first;
            f.entities = states;
        }
        let net = &self.clients[ci].net;
        // The delta frame, unless its entities rolled out of the window ("delta request from out of date entities").
        let from = (ds != -1)
            .then(|| &net.frames[ds as usize & (backup - 1)])
            .filter(|f| f.first_entity + window > self.next_client_entities)
            .map(|f| (ds as u8, f.entities.clone()));
        if ds != -1 && from.is_none() {
            self.messages.push(format!("{}: delta request from out of date entities.", self.clients[ci].name));
        }
        let to = net.frames[slot].entities.clone();
        if let Some(r) = self.frame_records.as_mut() {
            r.push(crate::FrameRecord { client: ci as u8, sequence: seq, time: self.time, delta_sequence: ds, entities: to.clone() });
        }
        let mut enc = std::mem::replace(&mut self.encoder, Box::new(csrs_delta::encoders::NoEncoder));
        let r = {
            let baseline = |n: i32| self.baselines.get(n as usize).cloned().flatten().unwrap_or_else(|| zero(StructId::EntityState));
            let classname = |n: i32| {
                let i = n as usize;
                if self.in_use(i) {
                    self.store.string(self.rec(i).classname()).as_bytes().to_vec()
                } else {
                    Vec::new()
                }
            };
            // A removal is "forced" (type 2) when the entity was freed or is about to be (`FL_KILLME`).
            let removed = |n: i32| {
                let i = n as usize;
                !self.in_use(i) || self.rec(i).flags().contains(EntFlags::KILLME)
            };
            let ctx = ServerCtx {
                maxclients: maxc as i32,
                max_edicts: self.settings.max_edicts as i32,
                timebase: self.time,
                baseline: &baseline,
                instanced: &self.instanced,
                instanced_on: self.cvars.float("sv_instancedbaseline") != 0.0,
                last_valid_baseline: self.last_valid_baseline,
                classname: &classname,
                removed_from_server: &removed,
            };
            emit_packet_entities(w, t, enc.as_mut(), from.as_ref().map(|(s, e)| (*s, e.as_slice())), &to, &ctx)
        };
        self.encoder = enc;
        if let Err(e) = r {
            self.messages.push(format!("packet entities: {e:?}"));
        }
        let numbers: Vec<i32> = to.iter().map(number).collect();
        self.emit_events(ci, &numbers, w);
        if self.clients[ci].lastcmd.buttons & IN_SCORE != 0 {
            let pings = self.pings();
            svc::write(w, t, &Svc::Pings(pings));
        }
    }

    /// `SV_EmitPings` with `SV_GetPlayerStats` (`sv_client.c:1273-1290`): each spawned client's ping (averaged over
    /// its last 16 acknowledged frames) and loss, refreshed every 2 s.
    fn pings(&mut self) -> Vec<(u8, u16, u8)> {
        let realtime = self.realtime;
        let mut out = Vec::new();
        for ci in 0..self.clients.len() {
            if !self.clients[ci].spawned() {
                continue;
            }
            if realtime >= self.clients[ci].net.next_checkpingtime {
                let p = self.calc_ping(ci);
                let loss = i32::from(self.clients[ci].packet_loss);
                let n = &mut self.clients[ci].net;
                n.next_checkpingtime = realtime + 2.0;
                n.last_ping = p;
                n.last_loss = loss;
            }
            let n = &self.clients[ci].net;
            out.push((ci as u8, n.last_ping as u16, n.last_loss as u8));
        }
        out
    }

    /// `SV_CalcPing` (`sv_client.c:1059-1093`): the acknowledged frames before the newest, up to 16 (half the ring
    /// in single player), with a positive ping time.
    fn calc_ping(&self, ci: usize) -> i32 {
        let n = &self.clients[ci].net;
        // A fake client, or one without its frame ring yet, has no ping (`sv_client.c:1066`).
        if self.clients[ci].fake || n.frames.is_empty() {
            return 0;
        }
        let backup = self.update_backup();
        let back = if backup <= 31 { backup / 2 } else { 16 };
        let (mut sum, mut count) = (0.0f32, 0);
        for i in 0..back {
            let idx = n.incoming_acknowledged.wrapping_add(!(i as u32));
            let f = &n.frames[idx as usize & (backup - 1)];
            if f.ping_time > 0.0 {
                sum += f.ping_time;
                count += 1;
            }
        }
        if count > 0 {
            ((sum / count as f32) * 1000.0) as i32
        } else {
            0
        }
    }

    /// The start of `SV_ExecuteClientMessage` (`sv_client.c:3683-3696`): the acknowledged frame's ping time, the
    /// client's latency, and no delta until the message asks for one. `incoming_acknowledged`, `outgoing_sequence`: the
    /// netchan's.
    pub fn client_message_begin(&mut self, c: ClientId, incoming_acknowledged: u32, outgoing_sequence: u32) {
        let ci = usize::from(c.0);
        let realtime = self.realtime;
        let backup = self.update_backup();
        if ci >= self.clients.len() {
            return;
        }
        let n = &mut self.clients[ci].net;
        n.incoming_acknowledged = incoming_acknowledged;
        n.outgoing_sequence = outgoing_sequence;
        if n.frames.is_empty() {
            return;
        }
        let interval = n.next_messageinterval;
        let started = n.connection_started;
        let f = &mut n.frames[incoming_acknowledged as usize & (backup - 1)];
        f.ping_time = (realtime - f.senttime - interval) as f32;
        if f.senttime == 0.0 {
            f.ping_time = 0.0;
        }
        if realtime - started < 2.0 && f.ping_time > 0.0 {
            f.ping_time = 0.0;
        }
        let latency = self.calc_client_time(ci);
        let n = &mut self.clients[ci].net;
        n.latency = latency;
        n.delta_sequence = -1;
    }

    /// `clc_delta`: the frame the client has, for the next snapshot.
    pub fn client_delta(&mut self, c: ClientId, sequence: u8) {
        if let Some(cl) = self.clients.get_mut(usize::from(c.0)) {
            cl.net.delta_sequence = i32::from(sequence);
        }
    }
}
