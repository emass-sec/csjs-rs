// SPDX-License-Identifier: GPL-3.0-or-later
//! The six structures the delta code reads and writes, as byte images in the engine's memory layout.
//!
//! **Why byte images.** The engine addresses a field by its offset and *reads it at the width its
//! delta type names*, not at the width of the C member (`net_encode.c:1023-1350`). `delta.lst` can
//! and does disagree with the member: `entity_state_t.eflags` is a `byte` described as
//! `DT_INTEGER`, so the engine reads it together with the three padding bytes behind it, and a
//! decode writes four bytes there. Reproducing that exactly needs the real layout. The layouts are
//! the 32-bit C ones (i386 and wasm32 agree: these structs hold no pointers or `long`s), computed
//! here from the declarations in the engine's headers. `csrs-abi` has independent `#[repr(C)]`
//! definitions for four of them; the tests compare the offsets, and the oracle compares the sizes.
//!
//! **Field tables.** Each struct has the engine's table of describable fields (`ev_fields`,
//! `pm_fields`, `cmd_fields`, `cd_fields`, `wd_fields`, `ent_fields`; `net_encode.c:54-336`). A
//! field's position in that table is its *name index* on the wire (`svc_deltatable`), so the order
//! is part of the protocol. Names are the engine's, including its aliases (`impact_index` is
//! `usercmd_t.reserved[0]`, `skycolor_r` is `movevars_t.skycolor[0]`).

use std::sync::OnceLock;

/// The C type of a struct member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CType {
    I8,
    U8,
    I16,
    U16,
    I32,
    F32,
    /// `char[n]`.
    Chars(usize),
    /// `color24`: three bytes `r`, `g`, `b`.
    Color24,
}

impl CType {
    fn size_align(self) -> (usize, usize) {
        match self {
            CType::I8 | CType::U8 => (1, 1),
            CType::I16 | CType::U16 => (2, 2),
            CType::I32 | CType::F32 => (4, 4),
            CType::Chars(n) => (n, 1),
            CType::Color24 => (3, 1),
        }
    }
}

/// A member after array expansion (`origin[0]`, `rendercolor.r`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub ctype: CType,
    pub offset: usize,
    pub size: usize,
}

/// One entry of the engine's field table: the name used in `delta.lst` and on the wire, and the
/// member it addresses (`delta_field_t`: name, offset, size).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldInfo {
    pub name: &'static str,
    pub offset: usize,
    pub size: usize,
}

/// A structure: its size and members, and the engine's field table for it.
#[derive(Debug)]
pub struct Layout {
    pub c_name: &'static str,
    pub size: usize,
    pub members: Vec<Member>,
    pub fields: Vec<FieldInfo>,
}

impl Layout {
    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }
    pub fn field_index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }
}

/// The structures, in the engine's `DT_*` order for the first five; the three entity tables share
/// `entity_state_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StructId {
    Event,
    MoveVars,
    UserCmd,
    ClientData,
    WeaponData,
    EntityState,
}

type Decl = (&'static str, CType, usize);

fn build(c_name: &'static str, decl: &[Decl], fields: &[(&'static str, &str)]) -> Layout {
    let mut members = Vec::new();
    let (mut off, mut max_align) = (0usize, 1usize);
    for &(name, ctype, count) in decl {
        let (size, align) = ctype.size_align();
        max_align = max_align.max(align);
        off = off.next_multiple_of(align);
        for i in 0..count {
            let base = if count > 1 { format!("{name}[{i}]") } else { name.to_string() };
            if ctype == CType::Color24 {
                for (j, c) in ["r", "g", "b"].iter().enumerate() {
                    members.push(Member { name: format!("{base}.{c}"), ctype: CType::U8, offset: off + j, size: 1 });
                }
            }
            members.push(Member { name: base, ctype, offset: off, size });
            off += size;
        }
    }
    let size = off.next_multiple_of(max_align);
    let fields = fields
        .iter()
        .map(|&(name, member)| {
            let m = members.iter().find(|m| m.name == member).unwrap_or_else(|| panic!("{c_name}: no member {member}"));
            FieldInfo { name, offset: m.offset, size: m.size }
        })
        .collect();
    Layout { c_name, size, members, fields }
}

/// Field table entries whose name is the member's name.
macro_rules! same {
    ($($n:literal),* $(,)?) => { &[$(($n, $n)),*] };
}

use CType::*;

fn event() -> Layout {
    // event_args_t, common/event_args.h
    let decl: &[Decl] = &[
        ("flags", I32, 1),
        ("entindex", I32, 1),
        ("origin", F32, 3),
        ("angles", F32, 3),
        ("velocity", F32, 3),
        ("ducking", I32, 1),
        ("fparam1", F32, 1),
        ("fparam2", F32, 1),
        ("iparam1", I32, 1),
        ("iparam2", I32, 1),
        ("bparam1", I32, 1),
        ("bparam2", I32, 1),
    ];
    build(
        "event_args_t",
        decl,
        same!(
            "flags", "entindex", "origin[0]", "origin[1]", "origin[2]", "angles[0]", "angles[1]", "angles[2]",
            "velocity[0]", "velocity[1]", "velocity[2]", "ducking", "fparam1", "fparam2", "iparam1", "iparam2", "bparam1",
            "bparam2"
        ),
    )
}

fn movevars() -> Layout {
    // The engine's movevars_t (common/pmove.h), longer than the game library's.
    let mut decl: Vec<Decl> = [
        "gravity",
        "stopspeed",
        "maxspeed",
        "spectatormaxspeed",
        "accelerate",
        "airaccelerate",
        "wateraccelerate",
        "friction",
        "edgefriction",
        "waterfriction",
        "entgravity",
        "bounce",
        "stepsize",
        "maxvelocity",
        "zmax",
        "waveHeight",
    ]
    .iter()
    .map(|&n| (n, F32, 1))
    .collect();
    decl.extend_from_slice(&[
        ("footsteps", I32, 1),
        ("skyName", Chars(32), 1),
        ("rollangle", F32, 1),
        ("rollspeed", F32, 1),
        ("skycolor", F32, 3),
        ("skyvec", F32, 3),
        ("features", I32, 1),
        ("fog_settings", I32, 1),
        ("wateralpha", F32, 1),
        ("skydir", F32, 3),
        ("skyangle", F32, 1),
    ]);
    let mut fields: Vec<(&'static str, &str)> = [
        "gravity",
        "stopspeed",
        "maxspeed",
        "spectatormaxspeed",
        "accelerate",
        "airaccelerate",
        "wateraccelerate",
        "friction",
        "edgefriction",
        "waterfriction",
        "bounce",
        "stepsize",
        "maxvelocity",
        "zmax",
        "waveHeight",
        "footsteps",
        "skyName",
        "rollangle",
        "rollspeed",
    ]
    .iter()
    .map(|&n| (n, n))
    .collect();
    fields.extend_from_slice(&[
        ("skycolor_r", "skycolor[0]"),
        ("skycolor_g", "skycolor[1]"),
        ("skycolor_b", "skycolor[2]"),
        ("skyvec_x", "skyvec[0]"),
        ("skyvec_y", "skyvec[1]"),
        ("skyvec_z", "skyvec[2]"),
        ("fog_settings", "fog_settings"),
        ("wateralpha", "wateralpha"),
        ("skydir_x", "skydir[0]"),
        ("skydir_y", "skydir[1]"),
        ("skydir_z", "skydir[2]"),
        ("skyangle", "skyangle"),
    ]);
    build("movevars_t", &decl, &fields)
}

fn usercmd() -> Layout {
    // The engine's usercmd_t (common/q_client.h), with explicit padding and `reserved`.
    let decl: &[Decl] = &[
        ("lerp_msec", I16, 1),
        ("msec", I8, 1),
        ("pad1", U8, 1),
        ("viewangles", F32, 3),
        ("forwardmove", F32, 1),
        ("sidemove", F32, 1),
        ("upmove", F32, 1),
        ("lightlevel", U8, 1),
        ("pad2", U8, 1),
        ("buttons", U16, 1),
        ("impulse", U8, 1),
        ("weaponselect", U8, 1),
        ("pad3", U8, 2),
        ("reserved", I32, 4),
    ];
    build(
        "usercmd_t",
        decl,
        &[
            ("lerp_msec", "lerp_msec"),
            ("msec", "msec"),
            ("viewangles[0]", "viewangles[0]"),
            ("viewangles[1]", "viewangles[1]"),
            ("viewangles[2]", "viewangles[2]"),
            ("forwardmove", "forwardmove"),
            ("sidemove", "sidemove"),
            ("upmove", "upmove"),
            ("lightlevel", "lightlevel"),
            ("buttons", "buttons"),
            ("impulse", "impulse"),
            ("weaponselect", "weaponselect"),
            ("impact_index", "reserved[0]"),
            ("impact_position[0]", "reserved[1]"),
            ("impact_position[1]", "reserved[2]"),
            ("impact_position[2]", "reserved[3]"),
        ],
    )
}

fn user4(decl: &mut Vec<Decl>) {
    decl.extend_from_slice(&[
        ("iuser1", I32, 1),
        ("iuser2", I32, 1),
        ("iuser3", I32, 1),
        ("iuser4", I32, 1),
        ("fuser1", F32, 1),
        ("fuser2", F32, 1),
        ("fuser3", F32, 1),
        ("fuser4", F32, 1),
        ("vuser1", F32, 3),
        ("vuser2", F32, 3),
        ("vuser3", F32, 3),
        ("vuser4", F32, 3),
    ]);
}

const USER4_FIELDS: [&str; 20] = [
    "iuser1", "iuser2", "iuser3", "iuser4", "fuser1", "fuser2", "fuser3", "fuser4", "vuser1[0]", "vuser1[1]", "vuser1[2]",
    "vuser2[0]", "vuser2[1]", "vuser2[2]", "vuser3[0]", "vuser3[1]", "vuser3[2]", "vuser4[0]", "vuser4[1]", "vuser4[2]",
];

/// `MAX_PHYSINFO_STRING`.
pub const MAX_PHYSINFO_STRING: usize = 256;

fn clientdata() -> Layout {
    // clientdata_t, common/entity_state.h
    let mut decl: Vec<Decl> = vec![
        ("origin", F32, 3),
        ("velocity", F32, 3),
        ("viewmodel", I32, 1),
        ("punchangle", F32, 3),
        ("flags", I32, 1),
        ("waterlevel", I32, 1),
        ("watertype", I32, 1),
        ("view_ofs", F32, 3),
        ("health", F32, 1),
        ("bInDuck", I32, 1),
        ("weapons", I32, 1),
        ("flTimeStepSound", I32, 1),
        ("flDuckTime", I32, 1),
        ("flSwimTime", I32, 1),
        ("waterjumptime", I32, 1),
        ("maxspeed", F32, 1),
        ("fov", F32, 1),
        ("weaponanim", I32, 1),
        ("m_iId", I32, 1),
        ("ammo_shells", I32, 1),
        ("ammo_nails", I32, 1),
        ("ammo_cells", I32, 1),
        ("ammo_rockets", I32, 1),
        ("m_flNextAttack", F32, 1),
        ("tfstate", I32, 1),
        ("pushmsec", I32, 1),
        ("deadflag", I32, 1),
        ("physinfo", Chars(MAX_PHYSINFO_STRING), 1),
    ];
    user4(&mut decl);
    let mut fields: Vec<&str> = vec![
        "origin[0]",
        "origin[1]",
        "origin[2]",
        "velocity[0]",
        "velocity[1]",
        "velocity[2]",
        "viewmodel",
        "punchangle[0]",
        "punchangle[1]",
        "punchangle[2]",
        "flags",
        "waterlevel",
        "watertype",
        "view_ofs[0]",
        "view_ofs[1]",
        "view_ofs[2]",
        "health",
        "bInDuck",
        "weapons",
        "flTimeStepSound",
        "flDuckTime",
        "flSwimTime",
        "waterjumptime",
        "maxspeed",
        "fov",
        "weaponanim",
        "m_iId",
        "ammo_shells",
        "ammo_nails",
        "ammo_cells",
        "ammo_rockets",
        "m_flNextAttack",
        "tfstate",
        "pushmsec",
        "deadflag",
        "physinfo",
    ];
    fields.extend_from_slice(&USER4_FIELDS);
    let pairs: Vec<(&'static str, &str)> = fields.iter().map(|&n| (leak(n), n)).collect();
    build("clientdata_t", &decl, &pairs)
}

fn weapondata() -> Layout {
    // weapon_data_t, common/weaponinfo.h
    let decl: &[Decl] = &[
        ("m_iId", I32, 1),
        ("m_iClip", I32, 1),
        ("m_flNextPrimaryAttack", F32, 1),
        ("m_flNextSecondaryAttack", F32, 1),
        ("m_flTimeWeaponIdle", F32, 1),
        ("m_fInReload", I32, 1),
        ("m_fInSpecialReload", I32, 1),
        ("m_flNextReload", F32, 1),
        ("m_flPumpTime", F32, 1),
        ("m_fReloadTime", F32, 1),
        ("m_fAimedDamage", F32, 1),
        ("m_fNextAimBonus", F32, 1),
        ("m_fInZoom", I32, 1),
        ("m_iWeaponState", I32, 1),
        ("iuser1", I32, 1),
        ("iuser2", I32, 1),
        ("iuser3", I32, 1),
        ("iuser4", I32, 1),
        ("fuser1", F32, 1),
        ("fuser2", F32, 1),
        ("fuser3", F32, 1),
        ("fuser4", F32, 1),
    ];
    let pairs: Vec<(&'static str, &str)> = decl.iter().map(|d| (d.0, d.0)).collect();
    build("weapon_data_t", decl, &pairs)
}

fn entity() -> Layout {
    // entity_state_t, common/entity_state.h
    let mut decl: Vec<Decl> = vec![
        ("entityType", I32, 1),
        ("number", I32, 1),
        ("msg_time", F32, 1),
        ("messagenum", I32, 1),
        ("origin", F32, 3),
        ("angles", F32, 3),
        ("modelindex", I32, 1),
        ("sequence", I32, 1),
        ("frame", F32, 1),
        ("colormap", I32, 1),
        ("skin", I16, 1),
        ("solid", I16, 1),
        ("effects", I32, 1),
        ("scale", F32, 1),
        ("eflags", U8, 1),
        ("rendermode", I32, 1),
        ("renderamt", I32, 1),
        ("rendercolor", Color24, 1),
        ("renderfx", I32, 1),
        ("movetype", I32, 1),
        ("animtime", F32, 1),
        ("framerate", F32, 1),
        ("body", I32, 1),
        ("controller", U8, 4),
        ("blending", U8, 4),
        ("velocity", F32, 3),
        ("mins", F32, 3),
        ("maxs", F32, 3),
        ("aiment", I32, 1),
        ("owner", I32, 1),
        ("friction", F32, 1),
        ("gravity", F32, 1),
        ("team", I32, 1),
        ("playerclass", I32, 1),
        ("health", I32, 1),
        ("spectator", I32, 1),
        ("weaponmodel", I32, 1),
        ("gaitsequence", I32, 1),
        ("basevelocity", F32, 3),
        ("usehull", I32, 1),
        ("oldbuttons", I32, 1),
        ("onground", I32, 1),
        ("iStepLeft", I32, 1),
        ("flFallVelocity", F32, 1),
        ("fov", F32, 1),
        ("weaponanim", I32, 1),
        ("startpos", F32, 3),
        ("endpos", F32, 3),
        ("impacttime", F32, 1),
        ("starttime", F32, 1),
    ];
    user4(&mut decl);
    let mut fields: Vec<&str> = vec![
        "entityType",
        "origin[0]",
        "origin[1]",
        "origin[2]",
        "angles[0]",
        "angles[1]",
        "angles[2]",
        "modelindex",
        "sequence",
        "frame",
        "colormap",
        "skin",
        "solid",
        "effects",
        "scale",
        "eflags",
        "rendermode",
        "renderamt",
        "rendercolor.r",
        "rendercolor.g",
        "rendercolor.b",
        "renderfx",
        "movetype",
        "animtime",
        "framerate",
        "body",
        "controller[0]",
        "controller[1]",
        "controller[2]",
        "controller[3]",
        "blending[0]",
        "blending[1]",
        "blending[2]",
        "blending[3]",
        "velocity[0]",
        "velocity[1]",
        "velocity[2]",
        "mins[0]",
        "mins[1]",
        "mins[2]",
        "maxs[0]",
        "maxs[1]",
        "maxs[2]",
        "aiment",
        "owner",
        "friction",
        "gravity",
        "team",
        "playerclass",
        "health",
        "spectator",
        "weaponmodel",
        "gaitsequence",
        "basevelocity[0]",
        "basevelocity[1]",
        "basevelocity[2]",
        "usehull",
        "oldbuttons",
        "onground",
        "iStepLeft",
        "flFallVelocity",
        "fov",
        "weaponanim",
        "startpos[0]",
        "startpos[1]",
        "startpos[2]",
        "endpos[0]",
        "endpos[1]",
        "endpos[2]",
        "impacttime",
        "starttime",
    ];
    fields.extend_from_slice(&USER4_FIELDS);
    let pairs: Vec<(&'static str, &str)> = fields.iter().map(|&n| (leak(n), n)).collect();
    build("entity_state_t", &decl, &pairs)
}

fn leak(s: &str) -> &'static str {
    // Field names live as long as the layouts (built once).
    Box::leak(s.to_string().into_boxed_str())
}

/// The layout of a structure (built once).
pub fn layout(id: StructId) -> &'static Layout {
    static L: OnceLock<[Layout; 6]> = OnceLock::new();
    let all = L.get_or_init(|| [event(), movevars(), usercmd(), clientdata(), weapondata(), entity()]);
    &all[id as usize]
}

/// A structure as the bytes the engine would hold, with typed access by member name.
#[derive(Clone, PartialEq, Eq)]
pub struct State {
    pub id: StructId,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "State({:?}, {} bytes)", self.id, self.bytes.len())
    }
}

impl State {
    /// All zero, like `memset( &x, 0, sizeof( x ))` or `= { 0 }`.
    pub fn zeroed(id: StructId) -> Self {
        State { id, bytes: vec![0; layout(id).size] }
    }
    pub fn from_bytes(id: StructId, bytes: &[u8]) -> Self {
        assert_eq!(bytes.len(), layout(id).size, "{id:?}");
        State { id, bytes: bytes.to_vec() }
    }
    fn at(&self, name: &str) -> usize {
        layout(self.id).member(name).unwrap_or_else(|| panic!("{:?} has no member {name}", self.id)).offset
    }
    pub fn i32(&self, name: &str) -> i32 {
        let o = self.at(name);
        i32::from_le_bytes(self.bytes[o..o + 4].try_into().unwrap())
    }
    pub fn f32(&self, name: &str) -> f32 {
        f32::from_bits(self.i32(name) as u32)
    }
    pub fn i16(&self, name: &str) -> i16 {
        let o = self.at(name);
        i16::from_le_bytes(self.bytes[o..o + 2].try_into().unwrap())
    }
    pub fn u8(&self, name: &str) -> u8 {
        self.bytes[self.at(name)]
    }
    /// A `char[]` member up to its first NUL.
    pub fn str(&self, name: &str) -> &[u8] {
        let m = layout(self.id).member(name).expect("member");
        let s = &self.bytes[m.offset..m.offset + m.size];
        &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]
    }
    pub fn set_i32(&mut self, name: &str, v: i32) -> &mut Self {
        let o = self.at(name);
        self.bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
        self
    }
    pub fn set_f32(&mut self, name: &str, v: f32) -> &mut Self {
        self.set_i32(name, v.to_bits() as i32)
    }
    pub fn set_i16(&mut self, name: &str, v: i16) -> &mut Self {
        let o = self.at(name);
        self.bytes[o..o + 2].copy_from_slice(&v.to_le_bytes());
        self
    }
    pub fn set_u8(&mut self, name: &str, v: u8) -> &mut Self {
        let o = self.at(name);
        self.bytes[o] = v;
        self
    }
    /// Copies `s` and a NUL into a `char[]` member (truncated to fit), leaving the rest as it was.
    pub fn set_str(&mut self, name: &str, s: &[u8]) -> &mut Self {
        let m = layout(self.id).member(name).expect("member").clone();
        let n = s.len().min(m.size - 1);
        self.bytes[m.offset..m.offset + n].copy_from_slice(&s[..n]);
        self.bytes[m.offset + n] = 0;
        self
    }
}
