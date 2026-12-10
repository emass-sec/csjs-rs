// SPDX-License-Identifier: GPL-3.0-or-later
//! Delta tables: what `delta.lst` describes, the `svc_deltatable` messages that carry it to the
//! client, and the client's copy built from them.
//!
//! Server: [`Tables::from_delta_lst`] is `Delta_Init` (`net_encode.c:849-944`): parse the file,
//! then add the engine's built-in `movevars_t` table when the file has none (the CS file has none).
//! [`Tables::write_description`] is `Delta_WriteDescriptionToClient` (`:2082-2097`, `:582-615`).
//!
//! Client: [`ClientTables`] follows `Delta_ParseTableField` (`:617-658`) and `Delta_InitClient`
//! (`:946-963`). The client never reads `delta.lst`; its tables are only what the server sent.

use crate::layout::{layout, StructId};
use crate::script::{q_atof, q_atoi, Tokens};
use csrs_bitio::{BitReader, BitWriter};

pub const DT_BYTE: u32 = 1 << 0;
pub const DT_SHORT: u32 = 1 << 1;
pub const DT_FLOAT: u32 = 1 << 2;
pub const DT_INTEGER: u32 = 1 << 3;
pub const DT_ANGLE: u32 = 1 << 4;
pub const DT_TIMEWINDOW_8: u32 = 1 << 5;
pub const DT_TIMEWINDOW_BIG: u32 = 1 << 6;
pub const DT_STRING: u32 = 1 << 7;
pub const DT_SIGNED: u32 = 1 << 8;

const FLAG_NAMES: [(&str, u32); 9] = [
    ("DT_BYTE", DT_BYTE),
    ("DT_SHORT", DT_SHORT),
    ("DT_FLOAT", DT_FLOAT),
    ("DT_INTEGER", DT_INTEGER),
    ("DT_ANGLE", DT_ANGLE),
    ("DT_TIMEWINDOW_8", DT_TIMEWINDOW_8),
    ("DT_TIMEWINDOW_BIG", DT_TIMEWINDOW_BIG),
    ("DT_STRING", DT_STRING),
    ("DT_SIGNED", DT_SIGNED),
];

/// `svc_deltatable`.
pub const SVC_DELTATABLE: u8 = 14;

/// The eight tables, in the engine's `DT_*` order (`net_encode.h:35-47`). The index is the
/// table number on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableId {
    Event = 0,
    MoveVars = 1,
    UserCmd = 2,
    ClientData = 3,
    WeaponData = 4,
    EntityState = 5,
    EntityStatePlayer = 6,
    CustomEntityState = 7,
}

impl TableId {
    pub const ALL: [TableId; 8] = [
        TableId::Event,
        TableId::MoveVars,
        TableId::UserCmd,
        TableId::ClientData,
        TableId::WeaponData,
        TableId::EntityState,
        TableId::EntityStatePlayer,
        TableId::CustomEntityState,
    ];
    pub fn name(self) -> &'static str {
        [
            "event_t",
            "movevars_t",
            "usercmd_t",
            "clientdata_t",
            "weapon_data_t",
            "entity_state_t",
            "entity_state_player_t",
            "custom_entity_state_t",
        ][self as usize]
    }
    pub fn structure(self) -> StructId {
        match self {
            TableId::Event => StructId::Event,
            TableId::MoveVars => StructId::MoveVars,
            TableId::UserCmd => StructId::UserCmd,
            TableId::ClientData => StructId::ClientData,
            TableId::WeaponData => StructId::WeaponData,
            _ => StructId::EntityState,
        }
    }
    pub fn from_index(i: usize) -> Option<TableId> {
        TableId::ALL.get(i).copied()
    }
    fn by_name(name: &[u8]) -> Option<TableId> {
        // Q_stricmp.
        TableId::ALL.into_iter().find(|t| t.name().as_bytes().eq_ignore_ascii_case(name))
    }
}

/// One field of a table (`delta_t` without `bInactive`, which lives in the encoder's mask).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The engine's field name.
    pub name: &'static str,
    /// Position in the struct's field table: the name index on the wire.
    pub info: usize,
    pub offset: usize,
    pub size: usize,
    pub flags: u32,
    pub bits: u32,
    pub mul: f32,
    pub post_mul: f32,
}

/// Who may set fields inactive before encoding (`CUSTOM_*`, `net_encode.h:19-24`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Custom {
    #[default]
    None,
    /// "gamedll": the game library registers an encoder by name.
    Server,
    /// "clientdll".
    Client,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub fields: Vec<Field>,
    pub custom: Custom,
    /// The encoder name from `delta.lst` (`funcName`, at most 31 bytes).
    pub func_name: String,
    pub initialized: bool,
}

impl Table {
    pub fn find(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableError {
    /// `Sys_Error` in `Delta_InitFields`: a struct name the engine does not know.
    UnknownStruct(String),
    /// `Sys_Error`: no `{` after the header.
    MissingBrace(&'static str),
    /// More fields than the struct describes. The engine writes past its allocation here; this
    /// is refused instead.
    TooManyFields(&'static str),
    /// A bit count outside 1..=32. The engine would accept it and send `bits - 1` unmasked in a
    /// 5-bit field, so the client would read a different width; refused instead.
    BadBits { table: &'static str, field: &'static str, bits: i32 },
    /// `Host_Error` in `Delta_ParseTableField`: a table number above 7.
    BadTableIndex(u32),
    /// The message ran out.
    Truncated,
}

impl std::fmt::Display for TableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for TableError {}

/// All eight tables.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    pub t: [Table; 8],
}

impl std::ops::Index<TableId> for Tables {
    type Output = Table;
    fn index(&self, i: TableId) -> &Table {
        &self.t[i as usize]
    }
}
impl std::ops::IndexMut<TableId> for Tables {
    fn index_mut(&mut self, i: TableId) -> &mut Table {
        &mut self.t[i as usize]
    }
}

fn eq(t: &Option<Vec<u8>>, s: &str) -> bool {
    t.as_deref().unwrap_or(b"") == s.as_bytes()
}

/// `Delta_ParseField`. `Ok(None)` is the engine's "return false": the field is skipped and parsing
/// goes on from wherever the tokens stopped.
fn parse_field(tok: &mut Tokens, id: TableId, post: bool) -> Result<Option<Field>, TableError> {
    let lay = layout(id.structure());
    if !eq(&tok.next(), "(") {
        return Ok(None);
    }
    let Some(name) = tok.next() else { return Ok(None) };
    let Some(info) = lay.fields.iter().position(|f| f.name.as_bytes() == name.as_slice()) else { return Ok(None) };
    if !eq(&tok.next(), ",") {
        return Ok(None);
    }
    let mut flags = 0;
    let mut t = tok.next();
    while let Some(s) = &t {
        if s == b"," {
            break;
        }
        if let Some(&(_, f)) = FLAG_NAMES.iter().find(|(n, _)| n.as_bytes() == s.as_slice()) {
            flags |= f;
        }
        t = tok.next();
    }
    if !eq(&t, ",") {
        return Ok(None);
    }
    let Some(bits) = tok.next() else { return Ok(None) };
    let bits = q_atoi(&bits);
    if !eq(&tok.next(), ",") {
        return Ok(None);
    }
    let Some(mul) = tok.next() else { return Ok(None) };
    let mul = q_atof(&mul);
    let post_mul = if post {
        if !eq(&tok.next(), ",") {
            return Ok(None);
        }
        let Some(p) = tok.next() else { return Ok(None) };
        q_atof(&p)
    } else {
        1.0
    };
    if !eq(&tok.next(), ")") {
        return Ok(None);
    }
    let back = tok.pos();
    if tok.next().map_or(true, |t| t.first() != Some(&b',')) {
        tok.set_pos(back);
    }
    let fi = &lay.fields[info];
    if !(1..=32).contains(&bits) {
        return Err(TableError::BadBits { table: id.name(), field: fi.name, bits });
    }
    Ok(Some(Field { name: fi.name, info, offset: fi.offset, size: fi.size, flags, bits: bits as u32, mul, post_mul }))
}

impl Tables {
    /// `Delta_Init` on the server: parse `delta.lst`, then the built-in `movevars_t` if the file
    /// did not describe it.
    pub fn from_delta_lst(script: &[u8]) -> Result<Tables, TableError> {
        let mut tables = Tables::default();
        let mut tok = Tokens::new(script);
        while let Some(name) = tok.next() {
            let id = TableId::by_name(&name).ok_or_else(|| TableError::UnknownStruct(String::from_utf8_lossy(&name).into()))?;
            let dll = tok.next().unwrap_or_default();
            let func = if dll.eq_ignore_ascii_case(b"none") { b"null".to_vec() } else { tok.next().unwrap_or_default() };
            if tok.next().and_then(|t| t.first().copied()) != Some(b'{') {
                return Err(TableError::MissingBrace(id.name()));
            }
            // Delta_ParseTable. A second section for the same struct starts it again.
            let max = layout(id.structure()).fields.len();
            let mut fields = Vec::new();
            while let Some(t) = tok.next() {
                let post = match t.as_slice() {
                    b"DEFINE_DELTA" => false,
                    b"DEFINE_DELTA_POST" => true,
                    _ if t.first() == Some(&b'}') => break,
                    _ => continue,
                };
                if let Some(f) = parse_field(&mut tok, id, post)? {
                    if fields.len() == max {
                        return Err(TableError::TooManyFields(id.name()));
                    }
                    fields.push(f);
                }
            }
            let table = &mut tables[id];
            table.fields = fields;
            table.func_name = String::from_utf8_lossy(&func[..func.len().min(31)]).into();
            if dll.eq_ignore_ascii_case(b"none") {
                table.custom = Custom::None;
            } else if dll.eq_ignore_ascii_case(b"gamedll") {
                table.custom = Custom::Server;
            } else if dll.eq_ignore_ascii_case(b"clientdll") {
                table.custom = Custom::Client;
            }
            table.initialized = true;
        }
        if !tables[TableId::MoveVars].initialized {
            tables.add_default_movevars();
        }
        Ok(tables)
    }

    /// The engine's own `movevars_t` description (`net_encode.c:901-943`): 27 fields, the first 27
    /// of the field table's 31 except that the order of `Delta_AddField` calls decides the order.
    fn add_default_movevars(&mut self) {
        let fs = DT_FLOAT | DT_SIGNED;
        let list: [(&str, u32, u32, f32); 27] = [
            ("gravity", fs, 16, 8.0),
            ("stopspeed", fs, 16, 8.0),
            ("maxspeed", fs, 16, 8.0),
            ("spectatormaxspeed", fs, 16, 8.0),
            ("accelerate", fs, 16, 8.0),
            ("airaccelerate", fs, 16, 8.0),
            ("wateraccelerate", fs, 16, 8.0),
            ("friction", fs, 16, 8.0),
            ("edgefriction", fs, 16, 8.0),
            ("waterfriction", fs, 16, 8.0),
            ("bounce", fs, 16, 8.0),
            ("stepsize", fs, 16, 16.0),
            ("maxvelocity", fs, 16, 8.0),
            ("zmax", DT_FLOAT, 24, 1.0),
            ("waveHeight", fs, 16, 16.0),
            ("skyName", DT_STRING, 1, 1.0),
            ("footsteps", DT_INTEGER, 1, 1.0),
            ("rollangle", fs, 16, 32.0),
            ("rollspeed", fs, 16, 8.0),
            ("skycolor_r", fs, 16, 1.0),
            ("skycolor_g", fs, 16, 1.0),
            ("skycolor_b", fs, 16, 1.0),
            ("skyvec_x", fs, 16, 32.0),
            ("skyvec_y", fs, 16, 32.0),
            ("skyvec_z", fs, 16, 32.0),
            ("wateralpha", fs, 16, 32.0),
            ("fog_settings", DT_INTEGER, 32, 1.0),
        ];
        for (name, flags, bits, mul) in list {
            let added = add_field(&mut self[TableId::MoveVars], TableId::MoveVars, name, flags, bits, mul, 1.0);
            debug_assert!(added);
        }
        self[TableId::MoveVars].initialized = true;
    }

    /// The `svc_deltatable` messages for every field of every table, each with its command byte.
    pub fn write_description(&self, w: &mut BitWriter) {
        for id in TableId::ALL {
            for f in &self[id].fields {
                w.write_ubits(SVC_DELTATABLE as u32, 8);
                write_table_field(w, id, f);
            }
        }
    }

    /// The table registered under an encoder name (`Delta_FindStructByEncoder`, case-insensitive),
    /// if it accepts a custom encoder (`Delta_AddEncoder` refuses `CUSTOM_NONE` tables).
    pub fn encoder_table(&self, name: &str) -> Option<TableId> {
        TableId::ALL.into_iter().find(|&t| {
            let tb = &self[t];
            tb.initialized && tb.custom != Custom::None && tb.func_name.eq_ignore_ascii_case(name)
        })
    }
}

/// `Delta_WriteTableField` after its command byte.
pub fn write_table_field(w: &mut BitWriter, id: TableId, f: &Field) {
    w.write_ubits(id as u32, 4);
    w.write_ubits(f.info as u32, 8);
    w.write_ubits(f.flags, 10);
    w.write_ubits(f.bits - 1, 5);
    for m in [f.mul, f.post_mul] {
        if crate::num::q_equal_f32(m, 1.0) {
            w.write_bit(false);
        } else {
            w.write_bit(true);
            w.write_float(m);
        }
    }
}

/// `Delta_AddField`: update a field of the same name, or append one; false when the name is not
/// in the struct's field table or the table is full.
fn add_field(t: &mut Table, id: TableId, name: &str, flags: u32, bits: u32, mul: f32, post_mul: f32) -> bool {
    if let Some(f) = t.fields.iter_mut().find(|f| f.name == name) {
        (f.flags, f.bits, f.mul, f.post_mul) = (flags, bits, mul, post_mul);
        return true;
    }
    let lay = layout(id.structure());
    let Some(info) = lay.field_index(name) else { return false };
    if t.fields.len() + 1 > lay.fields.len() {
        return false;
    }
    let fi = &lay.fields[info];
    t.fields.push(Field { name: fi.name, info, offset: fi.offset, size: fi.size, flags, bits, mul, post_mul });
    true
}

/// One field description as read from `svc_deltatable`.
#[derive(Clone, Debug, PartialEq)]
pub struct WireField {
    pub table: TableId,
    /// The name index; `None` when it is outside the struct's field table (the engine ignores it).
    pub info: Option<usize>,
    pub raw_info: u32,
    pub flags: u32,
    pub bits: u32,
    pub mul: Option<f32>,
    pub post_mul: Option<f32>,
}

/// `Delta_ParseTableField` without the table update: the body of one `svc_deltatable`.
pub fn read_table_field(r: &mut BitReader) -> Result<WireField, TableError> {
    let ovf = |_| TableError::Truncated;
    let t = r.ubits(4).map_err(ovf)?;
    let table = TableId::from_index(t as usize).ok_or(TableError::BadTableIndex(t))?;
    let raw_info = r.ubits(8).map_err(ovf)?;
    let info = ((raw_info as usize) < layout(table.structure()).fields.len()).then_some(raw_info as usize);
    let flags = r.ubits(10).map_err(ovf)?;
    let bits = r.ubits(5).map_err(ovf)? + 1;
    let mul = if r.bit().map_err(ovf)? { Some(r.float().map_err(ovf)?) } else { None };
    let post_mul = if r.bit().map_err(ovf)? { Some(r.float().map_err(ovf)?) } else { None };
    Ok(WireField { table, info, raw_info, flags, bits, mul, post_mul })
}

/// Writes a [`WireField`] back, bit for bit (including a `mul` of exactly 1.0 sent explicitly).
pub fn write_wire_field(w: &mut BitWriter, f: &WireField) {
    w.write_ubits(f.table as u32, 4);
    w.write_ubits(f.raw_info, 8);
    w.write_ubits(f.flags, 10);
    w.write_ubits(f.bits - 1, 5);
    for m in [f.mul, f.post_mul] {
        match m {
            Some(m) => {
                w.write_bit(true);
                w.write_float(m);
            }
            None => w.write_bit(false),
        }
    }
}

/// The client's tables, built from `svc_deltatable` messages.
#[derive(Clone, Debug, Default)]
pub struct ClientTables {
    pub tables: Tables,
    /// The engine's `delta_init`: set by [`ClientTables::init_client`]. While set, the next
    /// `svc_deltatable` first clears every table (`Delta_Shutdown`), which is how a second sign-on
    /// starts over.
    pub initialized: bool,
}

impl ClientTables {
    /// Applies one `svc_deltatable` (`Delta_ParseTableField`).
    pub fn apply(&mut self, f: &WireField) {
        let Some(info) = f.info else { return };
        if self.initialized {
            self.tables = Tables::default();
            self.initialized = false;
        }
        let name = layout(f.table.structure()).fields[info].name;
        add_field(&mut self.tables[f.table], f.table, name, f.flags, f.bits, f.mul.unwrap_or(1.0), f.post_mul.unwrap_or(1.0));
    }
    /// `Delta_InitClient`, called by the engine before reading movevars and baselines.
    pub fn init_client(&mut self) {
        if self.initialized {
            return;
        }
        let mut any = false;
        for t in &mut self.tables.t {
            if !t.fields.is_empty() {
                t.initialized = true;
                any = true;
            }
        }
        self.initialized = any;
    }
}
