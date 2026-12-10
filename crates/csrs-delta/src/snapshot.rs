// SPDX-License-Identifier: GPL-3.0-or-later
//! Frames and baselines: which state each delta starts from.
//!
//! These are the bodies of `svc_spawnbaseline`, `svc_clientdata`, `svc_packetentities` and
//! `svc_deltapacketentities` (after the command byte, which `csrs-msg` will dispatch). They live
//! here because what they add to the delta codec is exactly the choice of `from`.
//!
//! **Client** ([`Client`], `engine/client/parse/cl_parse.c:1053-1283`, `cl_frame.c:640-900`):
//! - A frame lives in slot `incoming_sequence & 63` of a 64-frame ring. `svc_clientdata` deltas
//!   from the slot named by an 8-bit sequence (or from zeros); entities from a frame named by
//!   `svc_deltapacketentities`' byte, checked by `CL_ValidateDeltaPacket`.
//! - An entity that was not in the old frame deltas from its baseline (`svc_spawnbaseline`), or,
//!   with a baseline offset `n > 0`, from the state `n` slots earlier in the frame being built;
//!   `n < 0` names instanced baseline `-n - 1`.
//! - **Kept engine behaviour, possibly a defect:** clientdata and weapon data are read into the
//!   frame slot without resetting it from the delta frame first. Clientdata copies every unchanged
//!   *field*, so only bytes no field covers keep the old slot's contents. Weapon slots the server
//!   does not list keep **whatever the slot held 64 frames earlier**, not the delta frame's values.
//!   The server sends a weapon only when it changed against the delta frame, so a weapon that
//!   changed recently and then stayed the same reads back stale (inferred from the code; the
//!   captures cannot show the client's memory).
//! - **Kept engine behaviour, a latent defect:** the client reads at most 64 weapons and then no
//!   end bit, while the server always writes one. With all 64 weapons changed the client would be
//!   one bit off. CS has far fewer weapons.
//!
//! **Server** ([`emit_packet_entities`], `engine/server/sv_frame.c:179-345`, `:556-589`): new
//! entities are sent against the cheapest of up to 62 earlier entities of the same frame and type
//! (`SV_FindBestBaseline`, by `Delta_TestBaseline`'s estimate; only a strictly lower count wins, so
//! ties go to the nearest), unless instanced baselines apply.

use crate::codec::{self, DeltaType, EntityUpdate, Error, Sent, LAST_EDICT, MAX_ENTITY_BITS, MAX_WEAPON_BITS};
use crate::encoders::Encoder;
use crate::layout::{layout, StructId};
use crate::table::{TableId, Tables};
use csrs_bitio::{BitReader, BitWriter};

pub const MULTIPLAYER_BACKUP: usize = 64;
pub const NUM_PACKET_ENTITIES: usize = 256;
pub const MAX_VISIBLE_PACKET_BITS: u32 = 11;
pub const MAX_CUSTOM_BASELINES: usize = 64;
pub const MAX_LOCAL_WEAPONS: usize = 64;
pub const SVC_CLIENTDATA: u8 = 15;
pub const SVC_SPAWNBASELINE: u8 = 22;
pub const SVC_PACKETENTITIES: u8 = 40;
pub const SVC_DELTAPACKETENTITIES: u8 = 41;
const MAX_ENTNUMBER: i32 = 99999;

fn number(s: &[u8]) -> i32 {
    i32::from_le_bytes(s[4..8].try_into().unwrap())
}
fn entity_type(s: &[u8]) -> i32 {
    i32::from_le_bytes(s[0..4].try_into().unwrap())
}
fn zero(id: StructId) -> Vec<u8> {
    vec![0; layout(id).size]
}

/// A client frame (`frame_t`, the parts the delta code uses).
#[derive(Clone, Debug)]
pub struct Frame {
    pub first_entity: i32,
    pub num_entities: i32,
    pub valid: bool,
    pub clientdata: Vec<u8>,
    pub weapondata: Vec<Vec<u8>>,
}

/// `svc_spawnbaseline` as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baselines {
    pub entities: Vec<(i32, EntityUpdate)>,
    pub instanced: Vec<(i32, EntityUpdate)>,
}

/// `svc_clientdata` as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientDataMsg {
    pub delta_sequence: Option<u8>,
    /// `None`: the single-0 "no change" form.
    pub clientdata: Option<Vec<Sent>>,
    pub weapons: Vec<(u32, Vec<Sent>)>,
    /// False when 64 weapons were read and the reader stopped without an end bit.
    pub end_bit: bool,
}

/// `svc_packetentities` / `svc_deltapacketentities` as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PacketEntitiesMsg {
    pub count_minus_one: u32,
    pub delta_from: Option<u8>,
    pub updates: Vec<(i32, EntityUpdate)>,
    /// False when `CL_ValidateDeltaPacket` refused the old frame and the packet was flushed.
    pub applied: bool,
}

/// The client's view (`cl`, `cls`, `clgame`, the parts the delta code uses).
#[derive(Clone, Debug)]
pub struct Client {
    pub maxclients: i32,
    /// `clgame.maxEntities`, from `svc_serverdata`'s `max_edicts`.
    pub max_entities: i32,
    pub frames: Vec<Frame>,
    pub packet_entities: Vec<Vec<u8>>,
    pub next_client_entities: i32,
    /// `ent->baseline` per entity number.
    pub baselines: Vec<Vec<u8>>,
    pub instanced: Vec<Vec<u8>>,
    pub instanced_count: i32,
    pub statics: Vec<Vec<u8>>,
    pub validsequence: i32,
    /// The netchan's `incoming_sequence` for the packet being parsed (set by the caller).
    pub incoming_sequence: i32,
}

impl Client {
    pub fn new(maxclients: i32, max_entities: i32) -> Self {
        let backup = if maxclients <= 1 { 16 } else { MULTIPLAYER_BACKUP };
        let frame = Frame {
            first_entity: 0,
            num_entities: 0,
            valid: false,
            clientdata: zero(StructId::ClientData),
            weapondata: vec![zero(StructId::WeaponData); MAX_LOCAL_WEAPONS],
        };
        Client {
            maxclients,
            max_entities,
            frames: vec![frame; backup],
            packet_entities: vec![zero(StructId::EntityState); backup * NUM_PACKET_ENTITIES],
            next_client_entities: 0,
            baselines: vec![zero(StructId::EntityState); max_entities.max(0) as usize],
            instanced: vec![zero(StructId::EntityState); MAX_CUSTOM_BASELINES],
            instanced_count: 0,
            statics: Vec::new(),
            validsequence: 0,
            incoming_sequence: 0,
        }
    }
    fn mask(&self) -> usize {
        self.frames.len() - 1
    }
    fn slot(&self, i: i32) -> usize {
        (i as i64).rem_euclid(self.packet_entities.len() as i64) as usize
    }
    pub fn is_player(&self, n: i32) -> bool {
        n >= 1 && n <= self.maxclients
    }
    /// The current frame (`cl.frames[cl.parsecountmod]`).
    pub fn frame(&self) -> &Frame {
        &self.frames[self.incoming_sequence as usize & self.mask()]
    }
    /// The entity states of a frame.
    pub fn frame_entities(&self, f: &Frame) -> Vec<Vec<u8>> {
        (0..f.num_entities).map(|i| self.packet_entities[self.slot(f.first_entity + i)].clone()).collect()
    }

    /// `MSG_ReadDeltaEntity`'s choice of `from` for a non-zero baseline offset.
    fn resolve(&self, off: i32, delta: DeltaType) -> Option<Vec<u8>> {
        if delta == DeltaType::Static {
            let backup = (self.statics.len() as i32 - off.abs()).max(0) as usize;
            return self.statics.get(backup).cloned();
        }
        if off > 0 {
            return Some(self.packet_entities[self.slot(self.next_client_entities - off)].clone());
        }
        let i = (off + 1).abs();
        (i < self.instanced_count).then(|| self.instanced[i as usize].clone())
    }

    fn read_entity(&self, r: &mut BitReader, t: &Tables, from: &[u8], n: i32, delta: DeltaType, tb: f64) -> Result<(Vec<u8>, EntityUpdate, bool), Error> {
        let mut to = Vec::new();
        let mut resolve = |off| self.resolve(off, delta);
        let (u, alive) = codec::read_entity(r, t, from, &mut to, n, delta, tb, self.max_entities, &mut resolve)?;
        Ok((to, u, alive))
    }

    /// `CL_ParseBaseline` (after the command byte): baselines decode from zeros with time base 1.0.
    pub fn read_baselines(&mut self, r: &mut BitReader, t: &Tables) -> Result<Baselines, Error> {
        let null = zero(StructId::EntityState);
        let mut out = Baselines { entities: Vec::new(), instanced: Vec::new() };
        loop {
            let n = r.ubits(MAX_ENTITY_BITS)? as i32;
            if n == LAST_EDICT {
                break;
            }
            if n >= self.max_entities {
                return Err(Error::BadEntityNumber(n));
            }
            // The `player` flag is passed as the delta type: DELTA_ENTITY = 0, DELTA_PLAYER = 1.
            let delta = if self.is_player(n) { DeltaType::Player } else { DeltaType::Entity };
            let (to, u, _) = self.read_entity(r, t, &null, n, delta, 1.0)?;
            self.baselines[n as usize] = to;
            out.entities.push((n, u));
        }
        self.instanced_count = r.ubits(6)? as i32;
        for i in 0..self.instanced_count as usize {
            let n = r.ubits(MAX_ENTITY_BITS)? as i32;
            let (to, u, _) = self.read_entity(r, t, &null, n, DeltaType::Entity, 1.0)?;
            self.instanced[i] = to;
            out.instanced.push((n, u));
        }
        Ok(out)
    }

    /// `CL_ParseClientData` from its first delta bit (non-spectator).
    pub fn read_clientdata(&mut self, r: &mut BitReader, t: &Tables, timebase: f64) -> Result<ClientDataMsg, Error> {
        let mask = self.mask();
        let cur = self.incoming_sequence as usize & mask;
        let (delta_sequence, from_cd, from_wd) = if r.bit()? {
            let ds = r.byte()?;
            let f = &self.frames[ds as usize & mask];
            (Some(ds), f.clientdata.clone(), f.weapondata.clone())
        } else {
            (None, zero(StructId::ClientData), vec![zero(StructId::WeaponData); MAX_LOCAL_WEAPONS])
        };
        let mut to_cd = std::mem::take(&mut self.frames[cur].clientdata);
        let cd = codec::read_clientdata(r, t, &from_cd, &mut to_cd, timebase);
        self.frames[cur].clientdata = to_cd;
        let clientdata = cd?;
        let mut weapons = Vec::new();
        let mut end_bit = false;
        for _ in 0..MAX_LOCAL_WEAPONS {
            if !r.bit()? {
                end_bit = true;
                break;
            }
            let idx = r.ubits(MAX_WEAPON_BITS)?;
            let mut to = std::mem::take(&mut self.frames[cur].weapondata[idx as usize]);
            let res = codec::read_weapondata(r, t, &from_wd[idx as usize], &mut to, timebase);
            self.frames[cur].weapondata[idx as usize] = to;
            weapons.push((idx, res?));
        }
        Ok(ClientDataMsg { delta_sequence, clientdata, weapons, end_bit })
    }

    /// `CL_DeltaEntity`. `old` is the state to start from (`None`: a new entity, from its
    /// baseline). Returns the update if one was read.
    #[allow(clippy::too_many_arguments)]
    fn delta_entity(&mut self, r: &mut BitReader, t: &Tables, cur: usize, n: i32, old: Option<Vec<u8>>, update: bool, tb: f64) -> Result<Option<EntityUpdate>, Error> {
        let delta = if self.is_player(n) { DeltaType::Player } else { DeltaType::Entity };
        if n < 0 || n >= self.max_entities {
            if update {
                let from = old.unwrap_or_else(|| zero(StructId::EntityState));
                return Ok(Some(self.read_entity(r, t, &from, n, delta, tb)?.1));
            }
            return Ok(None);
        }
        let old = old.unwrap_or_else(|| self.baselines[n as usize].clone());
        let (state, u, alive) = if update {
            let (s, u, a) = self.read_entity(r, t, &old, n, delta, tb)?;
            (s, Some(u), a)
        } else {
            (old, None, true)
        };
        if alive {
            let slot = self.slot(self.next_client_entities);
            self.packet_entities[slot] = state;
            self.next_client_entities = self.next_client_entities.wrapping_add(1);
            self.frames[cur].num_entities += 1;
        }
        Ok(u)
    }

    fn old_entity(&self, i: i32, old: Option<(i32, i32)>) -> (i32, Option<Vec<u8>>) {
        match old {
            Some((first, num)) if i < num => {
                let s = self.packet_entities[self.slot(first + i)].clone();
                (number(&s), Some(s))
            }
            _ => (MAX_ENTNUMBER, None),
        }
    }

    /// `CL_ParsePacketEntities` (after the command byte).
    pub fn read_packet_entities(&mut self, r: &mut BitReader, t: &Tables, delta: bool, timebase: f64) -> Result<PacketEntitiesMsg, Error> {
        let count_minus_one = r.ubits(MAX_VISIBLE_PACKET_BITS)?;
        let cur = self.incoming_sequence as usize & self.mask();
        let first = self.next_client_entities;
        let f = &mut self.frames[cur];
        (f.first_entity, f.num_entities, f.valid) = (first, 0, true);
        let mut msg = PacketEntitiesMsg { count_minus_one, delta_from: None, updates: Vec::new(), applied: true };
        let mut old = None;
        if delta {
            let oldpacket = r.byte()?;
            msg.delta_from = Some(oldpacket);
            let of = &self.frames[oldpacket as usize & self.mask()];
            let sub = (self.incoming_sequence.wrapping_sub(oldpacket as i32)) & 0xff;
            let too_old = (self.next_client_entities.wrapping_sub(of.first_entity)) > (self.packet_entities.len() - NUM_PACKET_ENTITIES) as i32;
            if sub == 0 || sub >= self.mask() as i32 || too_old {
                // CL_FlushEntityPacket: read everything against zeros, keep nothing.
                self.frames[cur].valid = false;
                self.validsequence = 0;
                msg.applied = false;
                let null = zero(StructId::EntityState);
                loop {
                    let n = r.ubits(MAX_ENTITY_BITS)? as i32;
                    if n == LAST_EDICT {
                        break;
                    }
                    let d = if self.is_player(n) { DeltaType::Player } else { DeltaType::Entity };
                    msg.updates.push((n, self.read_entity(r, t, &null, n, d, timebase)?.1));
                }
                return Ok(msg);
            }
            old = Some((of.first_entity, of.num_entities));
        }
        self.validsequence = self.incoming_sequence;
        let mut oi = 0;
        let (mut oldnum, mut oldent) = self.old_entity(oi, old);
        loop {
            let n = r.ubits(MAX_ENTITY_BITS)? as i32;
            if n == LAST_EDICT {
                break;
            }
            while oldnum < n {
                self.delta_entity(r, t, cur, oldnum, oldent.take(), false, timebase)?;
                oi += 1;
                (oldnum, oldent) = self.old_entity(oi, old);
            }
            if oldnum == n {
                let u = self.delta_entity(r, t, cur, n, oldent.take(), true, timebase)?;
                msg.updates.push((n, u.expect("update read")));
                oi += 1;
                (oldnum, oldent) = self.old_entity(oi, old);
                continue;
            }
            let u = self.delta_entity(r, t, cur, n, None, true, timebase)?;
            msg.updates.push((n, u.expect("update read")));
        }
        while oldnum != MAX_ENTNUMBER {
            self.delta_entity(r, t, cur, oldnum, oldent.take(), false, timebase)?;
            oi += 1;
            (oldnum, oldent) = self.old_entity(oi, old);
        }
        Ok(msg)
    }
}

/// Writes a [`Baselines`] body again, bit for bit.
pub fn write_baselines_msg(w: &mut BitWriter, t: &Tables, b: &Baselines) {
    for (n, u) in &b.entities {
        codec::write_entity_update(w, t, *n, u);
    }
    w.write_ubits(LAST_EDICT as u32, MAX_ENTITY_BITS);
    w.write_ubits(b.instanced.len() as u32, 6);
    for (n, u) in &b.instanced {
        codec::write_entity_update(w, t, *n, u);
    }
}

/// Writes a [`ClientDataMsg`] body again, bit for bit.
pub fn write_clientdata_msg(w: &mut BitWriter, t: &Tables, m: &ClientDataMsg) {
    match m.delta_sequence {
        Some(ds) => {
            w.write_bit(true);
            w.write_ubits(ds as u32, 8);
        }
        None => w.write_bit(false),
    }
    match &m.clientdata {
        Some(sent) => {
            w.write_bit(true);
            codec::write_sent(w, &t[TableId::ClientData], sent);
        }
        None => w.write_bit(false),
    }
    for (idx, sent) in &m.weapons {
        w.write_bit(true);
        w.write_ubits(*idx, MAX_WEAPON_BITS);
        codec::write_sent(w, &t[TableId::WeaponData], sent);
    }
    if m.end_bit {
        w.write_bit(false);
    }
}

/// Writes a [`PacketEntitiesMsg`] body again, bit for bit.
pub fn write_packet_entities_msg(w: &mut BitWriter, t: &Tables, m: &PacketEntitiesMsg) {
    w.write_ubits(m.count_minus_one, MAX_VISIBLE_PACKET_BITS);
    if let Some(d) = m.delta_from {
        w.write_ubits(d as u32, 8);
    }
    for (n, u) in &m.updates {
        codec::write_entity_update(w, t, *n, u);
    }
    w.write_ubits(LAST_EDICT as u32, MAX_ENTITY_BITS);
}

// ---- server side -------------------------------------------------------------------------------

/// What the server's entity emitter needs from the rest of the server.
pub struct ServerCtx<'a> {
    pub maxclients: i32,
    pub max_edicts: i32,
    pub timebase: f64,
    /// `svs.baselines[n]`.
    pub baseline: &'a dyn Fn(i32) -> Vec<u8>,
    /// Instanced baselines with their class names, used when `sv_instancedbaseline` is on, there
    /// are any, and the entity number is at least `last_valid_baseline`.
    pub instanced: &'a [(Vec<u8>, Vec<u8>)],
    pub instanced_on: bool,
    pub last_valid_baseline: i32,
    pub classname: &'a dyn Fn(i32) -> Vec<u8>,
    /// For a removal: whether the entity was freed or killed (the "force" remove type 2).
    pub removed_from_server: &'a dyn Fn(i32) -> bool,
}

/// `SV_FindBestBaseline` for entity `index` of the new frame `to`: the baseline to delta from and
/// the offset to send (0: the entity's own baseline).
pub fn find_best_baseline(t: &Tables, enc: &mut dyn Encoder, index: usize, baseline: Vec<u8>, to: &[Vec<u8>], player: bool, tb: f64) -> Result<(Vec<u8>, i32), Error> {
    let target = &to[index];
    let mut best = codec::test_baseline(t, enc, &baseline, target, player, tb)?;
    let mut found = index;
    let mut i = index as i64 - 1;
    while best > 0 && i >= 0 && (index as i64 - i) < (MAX_CUSTOM_BASELINES as i64 - 1) {
        let test = &to[i as usize];
        if entity_type(target) == entity_type(test) {
            let n = codec::test_baseline(t, enc, test, target, player, tb)?;
            if n < best {
                best = n;
                found = i as usize;
            }
        }
        i -= 1;
    }
    if found != index {
        return Ok((to[found].clone(), (index - found) as i32));
    }
    Ok((baseline, 0))
}

/// `SV_EmitPacketEntities` with its command byte: `from` is the delta frame (its sequence byte and
/// entities) or `None` for a full update.
pub fn emit_packet_entities(w: &mut BitWriter, t: &Tables, enc: &mut dyn Encoder, from: Option<(u8, &[Vec<u8>])>, to: &[Vec<u8>], ctx: &ServerCtx) -> Result<(), Error> {
    let old: &[Vec<u8>] = from.map_or(&[], |f| f.1);
    match from {
        Some((seq, _)) => {
            w.write_ubits(SVC_DELTAPACKETENTITIES as u32, 8);
            w.write_ubits((to.len() as u32).wrapping_sub(1), MAX_VISIBLE_PACKET_BITS);
            w.write_ubits(seq as u32, 8);
        }
        None => {
            w.write_ubits(SVC_PACKETENTITIES as u32, 8);
            w.write_ubits((to.len() as u32).wrapping_sub(1), MAX_VISIBLE_PACKET_BITS);
        }
    }
    let (mut ni, mut oi) = (0, 0);
    while ni < to.len() || oi < old.len() {
        let (newnum, player) = if ni < to.len() {
            let n = number(&to[ni]);
            (n, n >= 1 && n <= ctx.maxclients)
        } else {
            (MAX_ENTNUMBER, false)
        };
        let oldnum = if oi < old.len() { number(&old[oi]) } else { MAX_ENTNUMBER };
        let delta = if player { DeltaType::Player } else { DeltaType::Entity };
        if newnum == oldnum {
            codec::write_entity(w, t, enc, Some(&old[oi]), Some(&to[ni]), false, delta, ctx.timebase, 0, ctx.max_edicts)?;
            (oi, ni) = (oi + 1, ni + 1);
        } else if newnum < oldnum {
            let mut base = (ctx.baseline)(newnum);
            let mut offset = 0;
            if !ctx.instanced_on || ctx.instanced.is_empty() || ctx.last_valid_baseline > newnum {
                (base, offset) = find_best_baseline(t, enc, ni, base, to, player, ctx.timebase)?;
            } else {
                let cls = (ctx.classname)(newnum);
                if let Some(i) = ctx.instanced.iter().position(|(c, _)| *c == cls) {
                    base = ctx.instanced[i].1.clone();
                    offset = -(i as i32) - 1;
                }
            }
            codec::write_entity(w, t, enc, Some(&base), Some(&to[ni]), true, delta, ctx.timebase, offset, ctx.max_edicts)?;
            ni += 1;
        } else {
            let force = (ctx.removed_from_server)(oldnum);
            codec::write_entity(w, t, enc, Some(&old[oi]), None, force, DeltaType::Entity, ctx.timebase, 0, ctx.max_edicts)?;
            oi += 1;
        }
    }
    w.write_ubits(LAST_EDICT as u32, MAX_ENTITY_BITS);
    Ok(())
}

/// The delta frame's and the new frame's 64 weapon states.
pub type WeaponFrames<'a> = (&'a [Vec<u8>], &'a [Vec<u8>]);

/// `SV_WriteClientdataToMessage` (non-HLTV) with its command byte. `weapons` is `None` when the
/// client does not predict weapons or the game returned no weapon data.
#[allow(clippy::too_many_arguments)]
pub fn write_clientdata(
    w: &mut BitWriter,
    t: &Tables,
    enc: &mut dyn Encoder,
    delta_sequence: Option<u8>,
    from_cd: &[u8],
    to_cd: &[u8],
    weapons: Option<WeaponFrames>,
    timebase: f64,
) -> Result<(), Error> {
    w.write_ubits(SVC_CLIENTDATA as u32, 8);
    match delta_sequence {
        Some(ds) => {
            w.write_bit(true);
            w.write_ubits(ds as u32, 8);
        }
        None => w.write_bit(false),
    }
    codec::write_clientdata(w, t, enc, from_cd, to_cd, timebase)?;
    if let Some((from, to)) = weapons {
        for i in 0..MAX_LOCAL_WEAPONS {
            codec::write_weapondata(w, t, enc, &from[i], &to[i], timebase, i as u32)?;
        }
    }
    w.write_bit(false);
    Ok(())
}

/// The baseline part of `SV_CreateBaseline` with its command byte: each entity forced against
/// zeros with time base 1.0, `LAST_EDICT`, then the instanced baselines.
pub fn write_spawnbaseline(w: &mut BitWriter, t: &Tables, enc: &mut dyn Encoder, entities: &[(DeltaType, Vec<u8>)], instanced: &[Vec<u8>], max_edicts: i32) -> Result<(), Error> {
    let null = zero(StructId::EntityState);
    w.write_ubits(SVC_SPAWNBASELINE as u32, 8);
    for (d, s) in entities {
        codec::write_entity(w, t, enc, Some(&null), Some(s), true, *d, 1.0, 0, max_edicts)?;
    }
    w.write_ubits(LAST_EDICT as u32, MAX_ENTITY_BITS);
    w.write_ubits(instanced.len() as u32, 6);
    for s in instanced {
        codec::write_entity(w, t, enc, Some(&null), Some(s), true, DeltaType::Entity, 1.0, 0, max_edicts)?;
    }
    Ok(())
}
