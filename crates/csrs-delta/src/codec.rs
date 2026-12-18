// SPDX-License-Identifier: GPL-3.0-or-later
//! Whole structures (`net_encode.c:1144-1197`, `:1532-2036`): the per-struct writers and readers
//! the engine calls, with their framing bits, and `Delta_TestBaseline`.
//!
//! Every reader returns the fields it found on the wire ([`Sent`]) next to the state it built, so
//! a caller can write exactly the same bits again ([`write_sent`]) and compare. Re-encoding from
//! the decoded *values* instead is not always exact: the engine's quantization is not idempotent
//! for every multiplier, and a float that changed by less than its resolution is still sent (the
//! compare looks at raw bits). Both effects are measured on the captures (`docs/s3-results.md`).

use crate::encoders::Encoder;
use crate::field::{self, Raw};
use crate::layout::{layout, StructId};
use crate::table::{Table, TableId, Tables};
use csrs_bitio::{BitReader, BitWriter, Overflow};

/// `MAX_ENTITY_BITS`, `LAST_EDICT`, `MAX_WEAPON_BITS`, `ENTITY_BEAM`.
pub const MAX_ENTITY_BITS: u32 = 13;
pub const MAX_EDICTS: i32 = 1 << MAX_ENTITY_BITS;
pub const LAST_EDICT: i32 = MAX_EDICTS - 1;
pub const MAX_WEAPON_BITS: u32 = 6;
pub const ENTITY_NORMAL: i32 = 1;
pub const ENTITY_BEAM: i32 = 2;
/// `svc_deltamovevars`.
pub const SVC_DELTAMOVEVARS: u8 = 44;

/// The engine's `DELTA_ENTITY`, `DELTA_PLAYER`, `DELTA_STATIC` ("don't change order!").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaType {
    Entity = 0,
    Player = 1,
    Static = 2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Overflow(Overflow),
    /// The engine asserts the table is initialized; this reports it instead.
    TableNotInitialized(TableId),
    /// `Host_Error` (server) or an error print (client) for an entity number out of range.
    BadEntityNumber(i32),
}

impl From<Overflow> for Error {
    fn from(o: Overflow) -> Self {
        Error::Overflow(o)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

/// A field found on the wire: its index in the table and its raw value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub index: usize,
    pub raw: Raw,
}

fn table(t: &Tables, id: TableId) -> Result<&Table, Error> {
    let tb = &t[id];
    if tb.initialized {
        Ok(tb)
    } else {
        Err(Error::TableNotInitialized(id))
    }
}

/// `Delta_CustomEncode`: every field active, then the game's encoder if one is registered for the
/// table.
pub fn active_fields(t: &Tables, id: TableId, enc: &mut dyn Encoder, from: &[u8], to: &[u8]) -> Vec<bool> {
    let tb = &t[id];
    let mut active = vec![true; tb.fields.len()];
    if let Some(name) = enc.registered().iter().copied().find(|n| t.encoder_table(n) == Some(id)) {
        enc.encode(name, tb, &mut active, from, to);
    }
    active
}

/// `Delta_WriteField` over a table: a changed bit per field, then the value of each changed one.
/// Returns how many fields were sent.
pub fn write_fields(w: &mut BitWriter, tb: &Table, active: &[bool], from: &[u8], to: &[u8], timebase: f64) -> usize {
    let mut n = 0;
    for (f, &on) in tb.fields.iter().zip(active) {
        if !on || field::equal(f, from, to) {
            w.write_bit(false);
        } else {
            w.write_bit(true);
            field::write_raw(w, f, &field::encode(f, to, timebase));
            n += 1;
        }
    }
    n
}

/// `Delta_ReadField` over a table. Unchanged fields are copied from `from`.
pub fn read_fields(r: &mut BitReader, tb: &Table, from: &[u8], to: &mut [u8], timebase: f64) -> Result<Vec<Sent>, Overflow> {
    let mut sent = Vec::new();
    for (i, f) in tb.fields.iter().enumerate() {
        if r.bit()? {
            sent.push(Sent { index: i, raw: field::read(r, f, to, timebase)? });
        } else {
            field::copy(f, from, to);
        }
    }
    Ok(sent)
}

/// The changed bits and values of [`read_fields`] again, bit for bit.
pub fn write_sent(w: &mut BitWriter, tb: &Table, sent: &[Sent]) {
    let mut it = sent.iter().peekable();
    for (i, f) in tb.fields.iter().enumerate() {
        match it.peek() {
            Some(s) if s.index == i => {
                w.write_bit(true);
                field::write_raw(w, f, &s.raw);
                it.next();
            }
            _ => w.write_bit(false),
        }
    }
}

fn check(id: StructId, b: &[u8]) {
    assert_eq!(b.len(), layout(id).size, "{id:?} image size");
}

/// `MSG_WriteDeltaUsercmd`.
pub fn write_usercmd(w: &mut BitWriter, t: &Tables, enc: &mut dyn Encoder, from: &[u8], to: &[u8]) -> Result<(), Error> {
    check(StructId::UserCmd, from);
    let tb = table(t, TableId::UserCmd)?;
    let active = active_fields(t, TableId::UserCmd, enc, from, to);
    write_fields(w, tb, &active, from, to, 0.0);
    Ok(())
}

/// `MSG_ReadDeltaUsercmd`: `*to = *from`, the fields, then `COM_NormalizeAngles` on the view
/// angles (one correction of 360 at most per angle).
pub fn read_usercmd(r: &mut BitReader, t: &Tables, from: &[u8], to: &mut Vec<u8>) -> Result<Vec<Sent>, Error> {
    check(StructId::UserCmd, from);
    let tb = table(t, TableId::UserCmd)?;
    *to = from.to_vec();
    let sent = read_fields(r, tb, from, to, 0.0)?;
    let base = layout(StructId::UserCmd).member("viewangles[0]").unwrap().offset;
    for i in 0..3 {
        let o = base + 4 * i;
        let mut a = f32::from_le_bytes(to[o..o + 4].try_into().unwrap());
        if a > 180.0 {
            a -= 360.0;
        } else if a < -180.0 {
            a += 360.0;
        }
        to[o..o + 4].copy_from_slice(&a.to_le_bytes());
    }
    Ok(sent)
}

/// `MSG_WriteDeltaEvent`.
pub fn write_event(w: &mut BitWriter, t: &Tables, enc: &mut dyn Encoder, from: &[u8], to: &[u8]) -> Result<(), Error> {
    check(StructId::Event, from);
    let tb = table(t, TableId::Event)?;
    let active = active_fields(t, TableId::Event, enc, from, to);
    write_fields(w, tb, &active, from, to, 0.0);
    Ok(())
}

/// `MSG_ReadDeltaEvent`.
pub fn read_event(r: &mut BitReader, t: &Tables, from: &[u8], to: &mut Vec<u8>) -> Result<Vec<Sent>, Error> {
    check(StructId::Event, from);
    let tb = table(t, TableId::Event)?;
    *to = from.to_vec();
    Ok(read_fields(r, tb, from, to, 0.0)?)
}

/// `MSG_WriteDeltaMovevars`: the `svc_deltamovevars` command byte and the fields, or nothing (the
/// writer seeks back over the byte) when no field changed. Returns whether anything was written.
pub fn write_movevars(w: &mut BitWriter, t: &Tables, enc: &mut dyn Encoder, from: &[u8], to: &[u8]) -> Result<bool, Error> {
    check(StructId::MoveVars, from);
    let tb = table(t, TableId::MoveVars)?;
    let start = w.pos();
    let active = active_fields(t, TableId::MoveVars, enc, from, to);
    w.write_ubits(SVC_DELTAMOVEVARS as u32, 8);
    if write_fields(w, tb, &active, from, to, 0.0) == 0 {
        w.seek(start);
        return Ok(false);
    }
    Ok(true)
}

/// `MSG_ReadDeltaMovevars` (after the command byte).
pub fn read_movevars(r: &mut BitReader, t: &Tables, from: &[u8], to: &mut Vec<u8>) -> Result<Vec<Sent>, Error> {
    check(StructId::MoveVars, from);
    let tb = table(t, TableId::MoveVars)?;
    *to = from.to_vec();
    Ok(read_fields(r, tb, from, to, 0.0)?)
}

/// `MSG_WriteClientData`: a 1 and the fields, or a single 0 when nothing changed.
pub fn write_clientdata(w: &mut BitWriter, t: &Tables, enc: &mut dyn Encoder, from: &[u8], to: &[u8], timebase: f64) -> Result<(), Error> {
    check(StructId::ClientData, from);
    let tb = table(t, TableId::ClientData)?;
    let start = w.pos();
    w.write_bit(true);
    let active = active_fields(t, TableId::ClientData, enc, from, to);
    if write_fields(w, tb, &active, from, to, timebase) == 0 {
        w.seek(start);
        w.write_bit(false);
    }
    Ok(())
}

/// `MSG_ReadClientData`. **`to` is not reset from `from` first** (the engine does not do it): bytes
/// no field covers keep whatever the destination held, in the engine the frame slot from 64 frames
/// earlier. Returns `None` for the single-0 form (every field copied).
pub fn read_clientdata(r: &mut BitReader, t: &Tables, from: &[u8], to: &mut [u8], timebase: f64) -> Result<Option<Vec<Sent>>, Error> {
    check(StructId::ClientData, from);
    let tb = table(t, TableId::ClientData)?;
    if !r.bit()? {
        for f in &tb.fields {
            field::copy(f, from, to);
        }
        return Ok(None);
    }
    Ok(Some(read_fields(r, tb, from, to, timebase)?))
}

/// `MSG_WriteWeaponData`: a 1, the 6-bit index and the fields, or nothing when no field changed.
pub fn write_weapondata(w: &mut BitWriter, t: &Tables, enc: &mut dyn Encoder, from: &[u8], to: &[u8], timebase: f64, index: u32) -> Result<bool, Error> {
    check(StructId::WeaponData, from);
    let tb = table(t, TableId::WeaponData)?;
    let active = active_fields(t, TableId::WeaponData, enc, from, to);
    let start = w.pos();
    w.write_bit(true);
    w.write_ubits(index, MAX_WEAPON_BITS);
    if write_fields(w, tb, &active, from, to, timebase) == 0 {
        w.seek(start);
        return Ok(false);
    }
    Ok(true)
}

/// `MSG_ReadWeaponData`: the fields only (the caller reads the bit and the index). Like
/// clientdata, `to` is not reset first.
pub fn read_weapondata(r: &mut BitReader, t: &Tables, from: &[u8], to: &mut [u8], timebase: f64) -> Result<Vec<Sent>, Error> {
    check(StructId::WeaponData, from);
    let tb = table(t, TableId::WeaponData)?;
    Ok(read_fields(r, tb, from, to, timebase)?)
}

fn i32_at(b: &[u8], name: &str) -> i32 {
    let o = layout(StructId::EntityState).member(name).unwrap().offset;
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// The entity table for a state: beams use `custom_entity_state_t`, then players, then the rest.
pub fn entity_table(entity_type: i32, delta: DeltaType) -> TableId {
    if entity_type & ENTITY_BEAM != 0 {
        TableId::CustomEntityState
    } else if delta == DeltaType::Player {
        TableId::EntityStatePlayer
    } else {
        TableId::EntityState
    }
}

/// `MSG_WriteDeltaEntity`.
/// - `to == None`: a removal, the number and a 2-bit type (2 with `force`, else 1).
/// - Otherwise: number, `0` (alive), the baseline offset if not 0 (a 1 and 7 signed bits), the
///   entity type if forced or changed, the fields. With no change and no `force`, the writer seeks
///   back and nothing is sent.
#[allow(clippy::too_many_arguments)]
pub fn write_entity(
    w: &mut BitWriter,
    t: &Tables,
    enc: &mut dyn Encoder,
    from: Option<&[u8]>,
    to: Option<&[u8]>,
    force: bool,
    delta: DeltaType,
    timebase: f64,
    baseline: i32,
    max_edicts: i32,
) -> Result<(), Error> {
    let Some(to) = to else {
        if let Some(from) = from {
            w.write_ubits(i32_at(from, "number") as u32, MAX_ENTITY_BITS);
            w.write_ubits(if force { 2 } else { 1 }, 2);
        }
        return Ok(());
    };
    check(StructId::EntityState, to);
    let from = from.expect("an update needs a from state");
    let start = w.pos();
    let number = i32_at(to, "number");
    if number < 0 || number >= max_edicts {
        return Err(Error::BadEntityNumber(number));
    }
    w.write_ubits(number as u32, MAX_ENTITY_BITS);
    w.write_ubits(0, 2);
    if baseline != 0 {
        w.write_bit(true);
        w.write_sbits(baseline, 7);
    } else {
        w.write_bit(false);
    }
    let mut changes = 0;
    let to_type = i32_at(to, "entityType");
    if force || to_type != i32_at(from, "entityType") {
        w.write_bit(true);
        w.write_ubits(to_type as u32, 2);
        changes += 1;
    } else {
        w.write_bit(false);
    }
    let id = entity_table(to_type, delta);
    let tb = table(t, id)?;
    let active = if delta == DeltaType::Static { vec![true; tb.fields.len()] } else { active_fields(t, id, enc, from, to) };
    changes += write_fields(w, tb, &active, from, to, timebase);
    if changes == 0 && !force {
        w.seek(start);
    }
    Ok(())
}

/// What one entity update in a packet said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntityUpdate {
    /// Remove type 1 ("left the packet"), 2 ("removed from the server", `number` becomes -1) or 3
    /// (never written; the reader treats it as 1).
    Removed(u32),
    /// An update. `baseline` is `Some` when the baseline bit was set; `entity_type` when the type
    /// bit was set; `table` is the table the fields were read with (`None`: the table was not
    /// initialized, the engine prints "broken delta" and reads no fields).
    Delta { baseline: Option<i32>, entity_type: Option<u32>, table: Option<TableId>, sent: Vec<Sent> },
}

/// `MSG_ReadDeltaEntity` after the entity number. `resolve` maps a non-zero baseline offset to the
/// state the engine would delta from (the caller's frame bookkeeping, see [`crate::snapshot`]);
/// `None` keeps `from`. Returns the update and whether the entity is alive.
#[allow(clippy::too_many_arguments)]
pub fn read_entity(
    r: &mut BitReader,
    t: &Tables,
    from: &[u8],
    to: &mut Vec<u8>,
    number: i32,
    delta: DeltaType,
    timebase: f64,
    max_entities: i32,
    resolve: &mut dyn FnMut(i32) -> Option<Vec<u8>>,
) -> Result<(EntityUpdate, bool), Error> {
    check(StructId::EntityState, from);
    if number < 0 || number >= max_entities {
        return Err(Error::BadEntityNumber(number));
    }
    let remove = r.ubits(2)?;
    if remove != 0 {
        *to = vec![0; from.len()];
        if remove & 1 == 0 {
            to[4..8].copy_from_slice(&(-1i32).to_le_bytes());
        }
        return Ok((EntityUpdate::Removed(remove), false));
    }
    let baseline = if r.bit()? { Some(r.sbits(7)?) } else { None };
    let base = match baseline {
        Some(off) if off != 0 => resolve(off),
        _ => None,
    };
    let from: &[u8] = base.as_deref().unwrap_or(from);
    *to = from.to_vec();
    let entity_type = if r.bit()? { Some(r.ubits(2)?) } else { None };
    if let Some(v) = entity_type {
        to[0..4].copy_from_slice(&v.to_le_bytes());
    }
    to[4..8].copy_from_slice(&number.to_le_bytes());
    let id = entity_table(i32_at(to, "entityType"), delta);
    if !t[id].initialized {
        return Ok((EntityUpdate::Delta { baseline, entity_type, table: None, sent: Vec::new() }, true));
    }
    let sent = read_fields(r, &t[id], from, to, timebase)?;
    Ok((EntityUpdate::Delta { baseline, entity_type, table: Some(id), sent }, true))
}

/// Writes an [`EntityUpdate`] read by [`read_entity`] again, bit for bit.
pub fn write_entity_update(w: &mut BitWriter, t: &Tables, number: i32, u: &EntityUpdate) {
    w.write_ubits(number as u32, MAX_ENTITY_BITS);
    match u {
        EntityUpdate::Removed(k) => w.write_ubits(*k, 2),
        EntityUpdate::Delta { baseline, entity_type, table, sent } => {
            w.write_ubits(0, 2);
            match baseline {
                Some(b) => {
                    w.write_bit(true);
                    w.write_sbits(*b, 7);
                }
                None => w.write_bit(false),
            }
            match entity_type {
                Some(v) => {
                    w.write_bit(true);
                    w.write_ubits(*v, 2);
                }
                None => w.write_bit(false),
            }
            if let Some(id) = table {
                write_sent(w, &t[*id], sent);
            }
        }
    }
}

/// `Delta_TestBaseline`: the engine's estimate, in bits, of an update from `from` to `to`. It
/// counts 13 + 2 + 1 bits of header (not the baseline offset or the 2-bit type), a bit per field,
/// and per changed field its width, or 8 bits per character for strings (without the terminator).
/// It runs the game's encoder like a real write.
pub fn test_baseline(t: &Tables, enc: &mut dyn Encoder, from: &[u8], to: &[u8], player: bool, _timebase: f64) -> Result<i32, Error> {
    let mut count = MAX_ENTITY_BITS as i32 + 2;
    let id = entity_table(i32_at(to, "entityType"), if player { DeltaType::Player } else { DeltaType::Entity });
    let tb = table(t, id)?;
    count += 1;
    let active = active_fields(t, id, enc, from, to);
    for (f, &on) in tb.fields.iter().zip(&active) {
        count += 1;
        if on && !field::equal(f, from, to) {
            count += if f.flags & crate::table::DT_STRING != 0 { field::cstr(to, f.offset).len() as i32 * 8 } else { f.bits as i32 };
        }
    }
    Ok(count)
}
