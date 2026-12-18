// SPDX-License-Identifier: GPL-3.0-or-later
//! Routine regression tests on synthetic data: the fixture `delta.lst` written for this
//! repository, and hand-built states. The expected values follow the engine code cited in each
//! module; the differential test (`tests/oracle.rs`) checks the same code paths against the
//! engine's own C at random.

use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::codec::{self, DeltaType, EntityUpdate};
use csrs_delta::field::{self, Raw};
use csrs_delta::snapshot::{self, Client, ServerCtx};
use csrs_delta::table::*;
use csrs_delta::{layout, NoEncoder, ReGame, State, StructId};
use std::mem::offset_of;

fn fixture() -> Tables {
    Tables::from_delta_lst(include_bytes!("fixtures/synthetic-delta.lst")).unwrap()
}

fn fld<'a>(t: &'a Tables, id: TableId, name: &str) -> &'a Field {
    &t[id].fields[t[id].find(name).unwrap_or_else(|| panic!("{name}"))]
}

fn st(id: StructId) -> State {
    State::zeroed(id)
}

// ---- layouts -----------------------------------------------------------------------------------

macro_rules! offsets {
    ($id:expr, $ty:ty, [$($m:ident),*], [$($a:ident),*]) => {{
        let l = layout($id);
        assert_eq!(l.size, std::mem::size_of::<$ty>(), "{:?} size", $id);
        $( assert_eq!(l.member(stringify!($m)).unwrap().offset, offset_of!($ty, $m), stringify!($m)); )*
        $( assert_eq!(l.member(concat!(stringify!($a), "[0]")).unwrap().offset, offset_of!($ty, $a), stringify!($a)); )*
    }};
}

#[test]
fn layouts_match_the_abi_crate() {
    use csrs_abi::types::{ClientData, EntityState, WeaponData};
    offsets!(StructId::EntityState, EntityState,
        [entityType, number, msg_time, messagenum, modelindex, sequence, frame, colormap, skin, solid, effects, scale,
         eflags, rendermode, renderamt, renderfx, movetype, animtime, framerate, body, aiment, owner, friction, gravity,
         team, playerclass, health, spectator, weaponmodel, gaitsequence, usehull, oldbuttons, onground, iStepLeft,
         flFallVelocity, fov, weaponanim, impacttime, starttime, iuser1, iuser2, iuser3, iuser4, fuser1, fuser2, fuser3,
         fuser4],
        [origin, angles, controller, blending, velocity, mins, maxs, basevelocity, startpos, endpos, vuser1, vuser2,
         vuser3, vuser4]);
    assert_eq!(layout(StructId::EntityState).member("rendercolor.r").unwrap().offset, offset_of!(EntityState, rendercolor));
    offsets!(StructId::ClientData, ClientData,
        [viewmodel, flags, waterlevel, watertype, health, bInDuck, weapons, flTimeStepSound, flDuckTime, flSwimTime,
         waterjumptime, maxspeed, fov, weaponanim, m_iId, ammo_shells, ammo_nails, ammo_cells, ammo_rockets,
         m_flNextAttack, tfstate, pushmsec, deadflag, physinfo, iuser1, iuser2, iuser3, iuser4, fuser1, fuser2, fuser3,
         fuser4],
        [origin, velocity, punchangle, view_ofs, vuser1, vuser2, vuser3, vuser4]);
    offsets!(StructId::WeaponData, WeaponData,
        [m_iId, m_iClip, m_flNextPrimaryAttack, m_flNextSecondaryAttack, m_flTimeWeaponIdle, m_fInReload,
         m_fInSpecialReload, m_flNextReload, m_flPumpTime, m_fReloadTime, m_fAimedDamage, m_fNextAimBonus, m_fInZoom,
         m_iWeaponState, iuser1, iuser2, iuser3, iuser4, fuser1, fuser2, fuser3, fuser4], []);
}

// ---- delta.lst ---------------------------------------------------------------------------------

#[test]
fn fixture_parses_like_the_engine() {
    let t = fixture();
    let n = |id| t[id].fields.len();
    assert_eq!(
        [n(TableId::Event), n(TableId::UserCmd), n(TableId::ClientData), n(TableId::WeaponData)],
        [9, 14, 18, 6]
    );
    assert_eq!([n(TableId::EntityState), n(TableId::EntityStatePlayer), n(TableId::CustomEntityState)], [20, 11, 13]);
    // No movevars_t section: the engine's 27 built-in fields.
    assert_eq!(n(TableId::MoveVars), 27);
    assert_eq!(t[TableId::MoveVars].fields[11].name, "stepsize");
    // "DT_SIGNED|DT_FLOAT" is one token: an unknown flag, ignored. The field exists without a type.
    assert_eq!(fld(&t, TableId::ClientData, "fuser3").flags, 0);
    // impact_index is the engine's alias for reserved[0]; the wire name index is the table position.
    let ii = fld(&t, TableId::UserCmd, "impact_index");
    assert_eq!(ii.offset, layout(StructId::UserCmd).member("reserved[0]").unwrap().offset);
    assert_eq!(t[TableId::EntityState].func_name, "Entity_Encode");
    assert_eq!(t[TableId::EntityState].custom, Custom::Server);
    assert_eq!(t.encoder_table("player_encode"), Some(TableId::EntityStatePlayer));
    assert_eq!(t.encoder_table("none"), None);
    let p = fld(&t, TableId::ClientData, "fuser1");
    assert_eq!((p.flags, p.bits, p.mul, p.post_mul), (DT_FLOAT, 16, 100.0, 0.5));
}

#[test]
fn malformed_delta_lst() {
    let parse = |s: &str| Tables::from_delta_lst(s.as_bytes());
    assert!(matches!(parse("bogus_t none {}"), Err(TableError::UnknownStruct(_))));
    assert!(matches!(parse("event_t none DEFINE_DELTA"), Err(TableError::MissingBrace(_))));
    for bits in [0, 33, -1] {
        let s = format!("event_t none {{ DEFINE_DELTA( flags, DT_INTEGER, {bits}, 1.0 ) }}");
        assert!(matches!(parse(&s), Err(TableError::BadBits { bits: b, .. }) if b == bits), "{bits}");
    }
    let max = layout(StructId::Event).fields.len();
    let s = format!("event_t none {{ {} }}", "DEFINE_DELTA( flags, DT_INTEGER, 8, 1.0 ),".repeat(max + 1));
    assert!(matches!(parse(&s), Err(TableError::TooManyFields(_))));
    // Fields the engine skips: unknown name, missing parenthesis, missing comma. Comments are ignored,
    // the multiplier reads without an exponent ("1e3" is 1.0), "+" is not a sign.
    let t = parse(
        "event_t none { // comment\n DEFINE_DELTA( nosuch, DT_INTEGER, 8, 1.0 ), DEFINE_DELTA flags, DT_INTEGER, 8, 1.0 ),\n\
         DEFINE_DELTA( entindex DT_INTEGER, 8, 1.0 ), DEFINE_DELTA( ducking, DT_INTEGER, 1, 1e3 ) }",
    )
    .unwrap();
    let names: Vec<_> = t[TableId::Event].fields.iter().map(|f| (f.name, f.mul)).collect();
    assert_eq!(names, [("ducking", 1.0)]);
}

// ---- svc_deltatable ----------------------------------------------------------------------------

#[test]
fn deltatable_round_trip_and_client_tables() {
    let t = fixture();
    let mut w = BitWriter::new(1 << 14);
    t.write_description(&mut w);
    let bits = w.pos();
    let bytes = w.finish();
    let mut r = BitReader::with_bits(&bytes, bits);
    let mut ct = ClientTables::default();
    let mut again = BitWriter::new(1 << 14);
    while r.bits_left() > 0 {
        assert_eq!(r.byte().unwrap(), SVC_DELTATABLE);
        let f = read_table_field(&mut r).unwrap();
        again.write_ubits(SVC_DELTATABLE as u32, 8);
        write_wire_field(&mut again, &f);
        ct.apply(&f);
    }
    assert_eq!(again.finish(), bytes);
    ct.init_client();
    assert!(ct.initialized);
    for id in TableId::ALL {
        assert_eq!(ct.tables[id].fields, t[id].fields, "{id:?}");
        assert!(ct.tables[id].initialized);
    }
    // A second sign-on: the next svc_deltatable clears every table first.
    let mut w = BitWriter::new(64);
    write_table_field(&mut w, TableId::Event, &t[TableId::Event].fields[3]);
    let b = w.finish();
    ct.apply(&read_table_field(&mut BitReader::new(&b)).unwrap());
    assert_eq!(ct.tables[TableId::Event].fields.len(), 1);
    assert!(ct.tables[TableId::EntityState].fields.is_empty());
}

#[test]
fn malformed_deltatable() {
    // Table 9 (there are 8): Host_Error in the engine.
    let mut w = BitWriter::new(16);
    w.write_ubits(9, 4);
    w.write_ubits(0, 8 + 10 + 5 + 2);
    assert_eq!(read_table_field(&mut BitReader::new(&w.finish())), Err(TableError::BadTableIndex(9)));
    // Truncated before the multiplier.
    let mut w = BitWriter::new(16);
    w.write_ubits(0, 4 + 8 + 10 + 5);
    w.write_bit(true);
    let b = w.finish();
    assert_eq!(read_table_field(&mut BitReader::with_bits(&b, 28)), Err(TableError::Truncated));
    // A name index past the struct's field table is read and ignored.
    let mut w = BitWriter::new(16);
    w.write_ubits(TableId::Event as u32, 4);
    w.write_ubits(200, 8);
    w.write_ubits(DT_INTEGER, 10);
    w.write_ubits(7, 5);
    w.write_ubits(0, 2);
    let f = read_table_field(&mut BitReader::new(&w.finish())).unwrap();
    assert_eq!((f.info, f.raw_info, f.bits), (None, 200, 8));
    let mut ct = ClientTables::default();
    ct.apply(&f);
    assert!(ct.tables[TableId::Event].fields.is_empty());
}

// ---- one field -----------------------------------------------------------------------------------

fn cd() -> State {
    st(StructId::ClientData)
}

#[test]
fn integer_clamping_and_unsigned_spill() {
    let t = fixture();
    let ev = |name| fld(&t, TableId::Event, name).clone();
    let mut s = st(StructId::Event);
    s.set_i32("flags", 300);
    assert_eq!(field::encode(&ev("flags"), &s.bytes, 0.0), Raw::U(255));
    s.set_i32("iparam1", 40000);
    assert_eq!(field::encode(&ev("iparam1"), &s.bytes, 0.0), Raw::S(32767));
    s.set_i32("iparam1", -40000);
    assert_eq!(field::encode(&ev("iparam1"), &s.bytes, 0.0), Raw::S(-32768));
    // Compare happens after clamping: 300 and 255 encode alike and count as unchanged.
    let mut a = st(StructId::Event);
    a.set_i32("flags", 255);
    let mut b = st(StructId::Event);
    b.set_i32("flags", 300);
    assert!(field::equal(&ev("flags"), &a.bytes, &b.bytes));
    // An unsigned field is clamped only from above: -1 reaches the bit writer whole, and its
    // high bits spill into the rest of the byte (the reader sees 11 ones).
    s.set_i32("entindex", -1);
    let raw = field::encode(&ev("entindex"), &s.bytes, 0.0);
    assert_eq!(raw, Raw::U(u32::MAX));
    let mut w = BitWriter::new(8);
    field::write_raw(&mut w, &ev("entindex"), &raw);
    assert_eq!(w.finish(), [0xff, 0xff], "spill past bit 11");
    assert_eq!(raw.as_read(11), Raw::U(0x7ff));
}

#[test]
fn multipliers_quantize_and_are_not_always_idempotent() {
    let t = fixture();
    let fov = fld(&t, TableId::ClientData, "fov").clone(); // DT_FLOAT, 8 bits, x3
    let mut s = cd();
    s.set_f32("fov", 33.4);
    let raw = field::encode(&fov, &s.bytes, 0.0);
    assert_eq!(raw, Raw::U(100)); // (int)(33.4 * 3.0) in double
    let mut w = BitWriter::new(8);
    field::write_raw(&mut w, &fov, &raw);
    let b = w.finish();
    let mut back = cd();
    field::read(&mut BitReader::new(&b), &fov, &mut back.bytes, 0.0).unwrap();
    assert_eq!(back.f32("fov"), 100.0f32 / 3.0);
    // Sending the read-back value again gives 99, not 100: 33.333332 * 3 = 99.99999.
    assert_eq!(field::encode(&fov, &back.bytes, 0.0), Raw::U(99));

    // Integer with a multiplier: through float, both ways.
    let iu2 = fld(&t, TableId::ClientData, "iuser2").clone(); // DT_INTEGER, 10 bits, x3
    s.set_i32("iuser2", 7);
    assert_eq!(field::encode(&iu2, &s.bytes, 0.0), Raw::U(21));
    // A signed integer with a multiplier: the writer converts through an unsigned integer, so a
    // negative value is sent as 0, while compare (through int) sees it as changed.
    let iu1 = fld(&t, TableId::ClientData, "iuser1").clone(); // DT_INTEGER|DT_SIGNED, 16 bits, x128
    s.set_i32("iuser1", -2);
    assert_eq!(field::encode(&iu1, &s.bytes, 0.0), Raw::S(0));
    assert!(!field::equal(&iu1, &cd().bytes, &s.bytes));
    // And the reader turns -256 into a large positive number for the same reason.
    let mut w = BitWriter::new(8);
    w.write_sbits(-256, 16);
    let b = w.finish();
    let mut back = cd();
    field::read(&mut BitReader::new(&b), &iu1, &mut back.bytes, 0.0).unwrap();
    assert_eq!(back.i32("iuser1"), 33554430);

    // A post-multiplier applies on the client only: 1.5 is sent as 150 and read as 0.75.
    let fu1 = fld(&t, TableId::ClientData, "fuser1").clone();
    s.set_f32("fuser1", 1.5);
    assert_eq!(field::encode(&fu1, &s.bytes, 0.0), Raw::U(150));
    let mut w = BitWriter::new(8);
    w.write_ubits(150, 16);
    let b = w.finish();
    field::read(&mut BitReader::new(&b), &fu1, &mut back.bytes, 0.0).unwrap();
    assert_eq!(back.f32("fuser1"), 0.75);
}

#[test]
fn float_compare_is_bitwise_and_typeless_fields_never_send() {
    let t = fixture();
    let ms = fld(&t, TableId::ClientData, "maxspeed").clone();
    let mut a = cd();
    let mut b = cd();
    a.set_f32("maxspeed", 0.0);
    b.set_f32("maxspeed", -0.0);
    assert!(!field::equal(&ms, &a.bytes, &b.bytes), "+0 and -0 differ");
    // A change below the field's resolution still counts.
    a.set_f32("maxspeed", 250.0);
    b.set_f32("maxspeed", 250.01);
    assert!(!field::equal(&ms, &a.bytes, &b.bytes));
    assert_eq!(field::encode(&ms, &a.bytes, 0.0), field::encode(&ms, &b.bytes, 0.0));
    // fuser3 has no type flag: always "unchanged", not copied either.
    let fu3 = fld(&t, TableId::ClientData, "fuser3").clone();
    b.set_f32("fuser3", 9.0);
    assert!(field::equal(&fu3, &a.bytes, &b.bytes));
    assert_eq!(field::encode(&fu3, &b.bytes, 0.0), Raw::Nothing);
    let mut to = cd();
    field::copy(&fu3, &b.bytes, &mut to.bytes);
    assert_eq!(to.f32("fuser3"), 0.0);
}

#[test]
fn time_windows() {
    let t = fixture();
    let tw8 = fld(&t, TableId::ClientData, "vuser1[0]").clone(); // 8 bits
    let twb = fld(&t, TableId::ClientData, "vuser1[1]").clone(); // 16 bits, x1000
    let mut a = cd();
    let mut b = cd();
    // Compare rounds value * 100: 9.991 and 9.992 are both 999.
    a.set_f32("vuser1[0]", 9.991);
    b.set_f32("vuser1[0]", 9.992);
    assert!(field::equal(&tw8, &a.bytes, &b.bytes));
    b.set_f32("vuser1[0]", 10.0);
    assert!(!field::equal(&tw8, &a.bytes, &b.bytes));
    // Sent relative to the time base, in hundredths, signed and clamped.
    a.set_f32("vuser1[0]", 9.99);
    assert_eq!(field::encode(&tw8, &a.bytes, 10.0), Raw::S(1));
    a.set_f32("vuser1[0]", 0.0);
    assert_eq!(field::encode(&tw8, &a.bytes, 10.0), Raw::S(127));
    a.set_f32("vuser1[0]", 20.0);
    assert_eq!(field::encode(&tw8, &a.bytes, 10.0), Raw::S(-128));
    // Read back: (timebase * 100 - v) / 100.
    let mut w = BitWriter::new(8);
    w.write_sbits(1, 8);
    let bytes = w.finish();
    let mut back = cd();
    field::read(&mut BitReader::new(&bytes), &tw8, &mut back.bytes, 10.0).unwrap();
    assert_eq!(back.f32("vuser1[0]"), ((10.0f64 * 100.0 - 1.0) / 100.0) as f32);
    // TIMEWINDOW_BIG uses its multiplier.
    a.set_f32("vuser1[1]", 9.999);
    assert_eq!(field::encode(&twb, &a.bytes, 10.0), Raw::S(1));
}

#[test]
fn strings_and_angles() {
    let t = fixture();
    let pi = fld(&t, TableId::ClientData, "physinfo").clone();
    let mut s = cd();
    s.set_str("physinfo", b"a%b");
    let raw = field::encode(&pi, &s.bytes, 0.0);
    assert_eq!(raw, Raw::Str { bytes: b"a%b".to_vec(), terminated: true });
    let mut w = BitWriter::new(16);
    field::write_raw(&mut w, &pi, &raw);
    let b = w.finish();
    assert_eq!(b, b"a%b\0");
    // The reader turns % into . and copies with Q_strncpy: bytes after the terminator stay.
    let mut back = cd();
    back.set_str("physinfo", b"XXXXXXXX");
    let got = field::read(&mut BitReader::new(&b), &pi, &mut back.bytes, 0.0).unwrap();
    assert_eq!(got, raw);
    let o = layout(StructId::ClientData).member("physinfo").unwrap().offset;
    assert_eq!(&back.bytes[o..o + 9], b"a.b\0XXXX\0");
    // An unterminated string stops after 4095 bytes.
    let long = vec![b'z'; 5000];
    let mut r = BitReader::new(&long);
    let got = field::read(&mut r, &pi, &mut back.bytes, 0.0).unwrap();
    assert!(matches!(got, Raw::Str { ref bytes, terminated: false } if bytes.len() == 4095));
    assert_eq!(back.str("physinfo").len(), 255);

    let ang = fld(&t, TableId::Event, "angles[0]").clone(); // 14 bits
    let mut e = st(StructId::Event);
    e.set_f32("angles[0]", -90.0);
    assert_eq!(field::encode(&ang, &e.bytes, 0.0), Raw::U(3 << 12));
    let mut w = BitWriter::new(8);
    w.write_ubits(3 << 12, 14);
    let b = w.finish();
    field::read(&mut BitReader::new(&b), &ang, &mut e.bytes, 0.0).unwrap();
    assert_eq!(e.f32("angles[0]"), -90.0);
}

// ---- whole structures ---------------------------------------------------------------------------

#[test]
fn framing_of_unchanged_structures() {
    let t = fixture();
    let mut enc = NoEncoder;
    let z = |id| st(id).bytes;
    // movevars: nothing at all (the command byte is taken back).
    let mut w = BitWriter::new(64);
    assert!(!codec::write_movevars(&mut w, &t, &mut enc, &z(StructId::MoveVars), &z(StructId::MoveVars)).unwrap());
    assert_eq!(w.pos(), 0);
    let mut mv = st(StructId::MoveVars);
    mv.set_f32("gravity", 800.0);
    assert!(codec::write_movevars(&mut w, &t, &mut enc, &z(StructId::MoveVars), &mv.bytes).unwrap());
    assert_eq!(w.data()[0], codec::SVC_DELTAMOVEVARS);
    // clientdata: a single 0.
    let mut w = BitWriter::new(64);
    codec::write_clientdata(&mut w, &t, &mut enc, &z(StructId::ClientData), &z(StructId::ClientData), 0.0).unwrap();
    assert_eq!(w.pos(), 1);
    // weapon: nothing; changed: a 1, the 6-bit index, the fields.
    let mut w = BitWriter::new(64);
    assert!(!codec::write_weapondata(&mut w, &t, &mut enc, &z(StructId::WeaponData), &z(StructId::WeaponData), 0.0, 5).unwrap());
    assert_eq!(w.pos(), 0);
    let mut wd = st(StructId::WeaponData);
    wd.set_i32("m_iClip", 30);
    assert!(codec::write_weapondata(&mut w, &t, &mut enc, &z(StructId::WeaponData), &wd.bytes, 0.0, 5).unwrap());
    let b = w.finish();
    let mut r = BitReader::new(&b);
    assert_eq!((r.bit().unwrap(), r.ubits(6).unwrap()), (true, 5));
    // usercmd, event: a 0 per field.
    let mut w = BitWriter::new(64);
    codec::write_usercmd(&mut w, &t, &mut enc, &z(StructId::UserCmd), &z(StructId::UserCmd)).unwrap();
    assert_eq!(w.pos(), t[TableId::UserCmd].fields.len());
}

#[test]
fn usercmd_angles_are_normalized_once() {
    let t = fixture();
    let mut from = st(StructId::UserCmd);
    from.set_f32("viewangles[0]", 200.0).set_f32("viewangles[1]", -500.0);
    let mut to = from.clone();
    to.set_i16("buttons", 1);
    let mut w = BitWriter::new(64);
    codec::write_usercmd(&mut w, &t, &mut NoEncoder, &from.bytes, &to.bytes).unwrap();
    let b = w.finish();
    let mut out = Vec::new();
    let sent = codec::read_usercmd(&mut BitReader::new(&b), &t, &from.bytes, &mut out).unwrap();
    assert_eq!(sent.len(), 1);
    let out = State::from_bytes(StructId::UserCmd, &out);
    // Unchanged angles come from `from` and get one correction of 360.
    assert_eq!((out.f32("viewangles[0]"), out.f32("viewangles[1]")), (-160.0, -140.0));
    assert_eq!(out.i16("buttons"), 1);
}

fn ent(number: i32, f: impl FnOnce(&mut State)) -> Vec<u8> {
    let mut s = st(StructId::EntityState);
    s.set_i32("entityType", codec::ENTITY_NORMAL).set_i32("number", number);
    f(&mut s);
    s.bytes
}

#[test]
fn entity_framing() {
    let t = fixture();
    let mut enc = NoEncoder;
    let a = ent(7, |s| {
        s.set_f32("origin[0]", 8.5);
    });
    // Removal: number and remove type (2 when forced).
    for (force, kind) in [(false, 1), (true, 2)] {
        let mut w = BitWriter::new(16);
        codec::write_entity(&mut w, &t, &mut enc, Some(&a), None, force, DeltaType::Entity, 0.0, 0, 8192).unwrap();
        let b = w.finish();
        let mut r = BitReader::new(&b);
        assert_eq!((r.ubits(13).unwrap(), r.ubits(2).unwrap()), (7, kind));
        assert_eq!(b.len(), 2);
    }
    // Remove type read back: 2 means the entity is gone from the server, number -1.
    let mut w = BitWriter::new(4);
    w.write_ubits(2, 2);
    let b = w.finish();
    let mut out = Vec::new();
    let (u, alive) = codec::read_entity(&mut BitReader::new(&b), &t, &a, &mut out, 7, DeltaType::Entity, 0.0, 8192, &mut |_| None).unwrap();
    assert_eq!((u, alive), (EntityUpdate::Removed(2), false));
    assert_eq!(State::from_bytes(StructId::EntityState, &out).i32("number"), -1);
    // Unchanged and not forced: nothing. Forced: the header and a 0 per field.
    let mut w = BitWriter::new(64);
    codec::write_entity(&mut w, &t, &mut enc, Some(&a), Some(&a), false, DeltaType::Entity, 0.0, 0, 8192).unwrap();
    assert_eq!(w.pos(), 0);
    codec::write_entity(&mut w, &t, &mut enc, Some(&a), Some(&a), true, DeltaType::Entity, 0.0, -3, 8192).unwrap();
    assert_eq!(w.pos(), 13 + 2 + 1 + 7 + 1 + 2 + 20);
    let b = w.finish();
    let mut r = BitReader::new(&b);
    assert_eq!(r.ubits(13).unwrap(), 7);
    let (u, _) = codec::read_entity(&mut r, &t, &a, &mut out, 7, DeltaType::Entity, 0.0, 8192, &mut |_| None).unwrap();
    assert_eq!(u, EntityUpdate::Delta { baseline: Some(-3), entity_type: Some(1), table: Some(TableId::EntityState), sent: vec![] });
    // A bad number is refused (Host_Error in the engine).
    let bad = ent(9000, |_| {});
    let mut w = BitWriter::new(64);
    assert_eq!(
        codec::write_entity(&mut w, &t, &mut enc, Some(&a), Some(&bad), true, DeltaType::Entity, 0.0, 0, 8192),
        Err(codec::Error::BadEntityNumber(9000))
    );
    // Beams use the custom table whatever the delta type.
    assert_eq!(codec::entity_table(codec::ENTITY_BEAM, DeltaType::Player), TableId::CustomEntityState);
}

#[test]
fn test_baseline_counts_like_the_engine() {
    let t = fixture();
    let a = ent(3, |_| {});
    let b = ent(3, |s| {
        s.set_i32("sequence", 4).set_f32("origin[0]", 1.0);
    });
    // 13 + 2 + 1, a bit per field, and the width of each changed field (8 + 21).
    assert_eq!(codec::test_baseline(&t, &mut NoEncoder, &a, &b, false, 0.0).unwrap(), 16 + 20 + 8 + 21);
    assert_eq!(codec::test_baseline(&t, &mut NoEncoder, &a, &a, false, 0.0).unwrap(), 16 + 20);
}

// ---- ReGameDLL's encoders ------------------------------------------------------------------------

fn active(t: &Tables, id: TableId, enc: &mut ReGame, from: &[u8], to: &[u8]) -> Vec<&'static str> {
    let a = codec::active_fields(t, id, enc, from, to);
    t[id].fields.iter().zip(a).filter(|(_, on)| !on).map(|(f, _)| f.name).collect()
}

#[test]
fn regame_entity_encode() {
    let t = fixture();
    let id = TableId::EntityState;
    let z = ent(0, |_| {});
    // Entity 1 is client 0: its origin is not sent to itself.
    let mut g = ReGame::new(0);
    let me = ent(1, |_| {});
    assert_eq!(active(&t, id, &mut g, &z, &me), ["origin[0]", "origin[1]", "origin[2]"]);
    let other = ent(2, |_| {});
    assert!(active(&t, id, &mut g, &z, &other).is_empty());
    // Impact and start time both set: origin and angles off.
    let proj = ent(9, |s| {
        s.set_f32("impacttime", 1.0).set_f32("starttime", 1.0);
    });
    assert_eq!(active(&t, id, &mut g, &z, &proj), ["origin[0]", "angles[0]", "angles[1]", "origin[1]", "origin[2]"]);
    // Following an entity: origin off.
    let follow = ent(9, |s| {
        s.set_i32("movetype", 12).set_i32("aiment", 3);
    });
    assert_eq!(active(&t, id, &mut g, &follow, &follow).len(), 3);
    // Not following and aiment changed: origin back on, even for the local player.
    let me2 = ent(1, |s| {
        s.set_i32("aiment", 5);
    });
    assert!(active(&t, id, &mut g, &z, &me2).is_empty());
    // With no current player (baselines at map load) the world, entity 0, counts as local.
    let mut g = ReGame::new(-1);
    assert_eq!(active(&t, id, &mut g, &z, &z).len(), 3);
}

#[test]
fn regame_player_encode_uses_the_entity_tables_indices() {
    let t = fixture();
    let z = ent(0, |_| {});
    let me = ent(1, |_| {});
    // Before Entity_Encode ever ran, entity_field_alias is all zeros: Player_Encode switches off
    // field 0 (animtime here) instead of the origin.
    let mut g = ReGame::new(0);
    assert_eq!(active(&t, TableId::EntityStatePlayer, &mut g, &z, &me), ["animtime"]);
    // After Entity_Encode looked its indices up (2, 5, 6), the player table happens to have origin at
    // the same positions in this fixture, so the origin is switched off.
    active(&t, TableId::EntityState, &mut g, &z, &z);
    assert_eq!(g.entity_alias()[..3], [2, 5, 6]);
    assert_eq!(active(&t, TableId::EntityStatePlayer, &mut g, &z, &me), ["origin[0]", "origin[1]", "origin[2]"]);
}

#[test]
fn regame_custom_encode() {
    let t = fixture();
    let id = TableId::CustomEntityState;
    let mut g = ReGame::new(0);
    let beam = |mode: i32, at: f32| {
        ent(40, |s| {
            s.set_i32("entityType", codec::ENTITY_BEAM).set_i32("rendermode", mode).set_f32("animtime", at);
        })
    };
    let from = beam(0, 0.5);
    // POINTS: nothing but skin and sequence; animtime off when the whole seconds agree.
    assert_eq!(active(&t, id, &mut g, &from, &beam(0, 0.9)), ["sequence", "skin", "animtime"]);
    assert_eq!(active(&t, id, &mut g, &from, &beam(0, 1.1)), ["sequence", "skin"]);
    // ENTPOINT: angles off, origin kept, skin and sequence kept.
    assert_eq!(active(&t, id, &mut g, &from, &beam(1, 1.1)), ["angles[0]", "angles[1]", "angles[2]"]);
    // ENTS: origin and angles off.
    assert_eq!(active(&t, id, &mut g, &from, &beam(2, 1.1)).len(), 6);
    // Other types (and flags in the high bits are masked off): all eight.
    assert_eq!(active(&t, id, &mut g, &from, &beam(0x13, 1.1)).len(), 8);
}

// ---- frames and baselines ------------------------------------------------------------------------

fn pick(names: &[(&str, f32)], n: i32) -> Vec<u8> {
    ent(n, |s| {
        for &(k, v) in names {
            if matches!(k, "sequence" | "modelindex" | "movetype" | "health" | "gaitsequence") {
                s.set_i32(k, v as i32);
            } else {
                s.set_f32(k, v);
            }
        }
    })
}

/// The bytes with the pad bits after `bits` cleared.
fn masked(b: &[u8], bits: usize) -> Vec<u8> {
    let mut v = b[..bits.div_ceil(8)].to_vec();
    if bits % 8 != 0 {
        *v.last_mut().unwrap() &= (1u8 << (bits % 8)) - 1;
    }
    v
}

fn frame_states(c: &Client) -> Vec<Vec<u8>> {
    c.frame_entities(c.frame())
}

fn ctx<'a>(baselines: &'a dyn Fn(i32) -> Vec<u8>, removed: &'a dyn Fn(i32) -> bool, cls: &'a dyn Fn(i32) -> Vec<u8>) -> ServerCtx<'a> {
    ServerCtx {
        maxclients: 4,
        max_edicts: 2048,
        timebase: 0.0,
        baseline: baselines,
        instanced: &[],
        instanced_on: false,
        last_valid_baseline: 0,
        classname: cls,
        removed_from_server: removed,
    }
}

#[test]
fn server_frames_reconstruct_on_the_client() {
    let t = fixture();
    let mut enc = NoEncoder;
    let e5 = pick(&[("origin[0]", 100.0), ("modelindex", 3.0), ("scale", 1.0)], 5);
    let e7 = pick(&[("origin[1]", -64.25), ("sequence", 2.0), ("angles[0]", 90.0)], 7);
    let p2 = pick(&[("origin[2]", 36.0), ("health", 100.0)], 2);
    // Baselines.
    let mut w = BitWriter::new(1024);
    snapshot::write_spawnbaseline(&mut w, &t, &mut enc, &[(DeltaType::Player, p2.clone()), (DeltaType::Entity, e5.clone())], &[], 2048).unwrap();
    let bits = w.pos();
    let b = w.finish();
    let mut c = Client::new(4, 2048);
    let mut r = BitReader::with_bits(&b, bits);
    assert_eq!(r.byte().unwrap(), snapshot::SVC_SPAWNBASELINE);
    let bl = c.read_baselines(&mut r, &t).unwrap();
    assert_eq!(r.pos(), bits);
    assert_eq!((&c.baselines[2], &c.baselines[5]), (&p2, &e5));
    let mut again = BitWriter::new(1024);
    again.write_ubits(snapshot::SVC_SPAWNBASELINE as u32, 8);
    snapshot::write_baselines_msg(&mut again, &t, &bl);
    assert_eq!(again.finish(), b);

    let baselines = |n: i32| match n {
        2 => p2.clone(),
        5 => e5.clone(),
        _ => st(StructId::EntityState).bytes,
    };
    let removed = |_| false;
    let cls = |_| Vec::new();
    let cx = ctx(&baselines, &removed, &cls);

    // Frame 1: a full update; each new entity against the cheaper of its baseline and earlier ones.
    let f1 = vec![p2.clone(), e5.clone(), e7.clone()];
    let mut w = BitWriter::new(1024);
    snapshot::emit_packet_entities(&mut w, &t, &mut enc, None, &f1, &cx).unwrap();
    let bits = w.pos();
    let b = w.finish();
    c.incoming_sequence = 1;
    let mut r = BitReader::with_bits(&b, bits);
    assert_eq!(r.byte().unwrap(), snapshot::SVC_PACKETENTITIES);
    let m1 = c.read_packet_entities(&mut r, &t, false, 0.0).unwrap();
    assert_eq!(r.pos(), bits);
    assert_eq!(frame_states(&c), f1);
    let mut again = BitWriter::new(1024);
    again.write_ubits(snapshot::SVC_PACKETENTITIES as u32, 8);
    snapshot::write_packet_entities_msg(&mut again, &t, &m1);
    assert_eq!(again.finish(), b);

    // Frame 2, delta from 1: 5 removed, 7 changed, 9 new and identical to 7 but for its number, so
    // it deltas from 7 with offset 1.
    let e7b = pick(&[("origin[1]", -64.25), ("sequence", 3.0), ("angles[0]", 90.0)], 7);
    let e9 = pick(&[("origin[1]", -64.25), ("sequence", 3.0), ("angles[0]", 90.0)], 9);
    let f2 = vec![p2.clone(), e7b.clone(), e9.clone()];
    let mut w = BitWriter::new(1024);
    snapshot::emit_packet_entities(&mut w, &t, &mut enc, Some((1, &f1)), &f2, &cx).unwrap();
    let bits = w.pos();
    let b = w.finish();
    c.incoming_sequence = 2;
    let mut r = BitReader::with_bits(&b, bits);
    assert_eq!(r.byte().unwrap(), snapshot::SVC_DELTAPACKETENTITIES);
    let m2 = c.read_packet_entities(&mut r, &t, true, 0.0).unwrap();
    assert!(m2.applied);
    assert_eq!(frame_states(&c), f2);
    let nums: Vec<i32> = m2.updates.iter().map(|u| u.0).collect();
    assert_eq!(nums, [5, 7, 9], "player 2 unchanged, not sent");
    assert_eq!(m2.updates[0].1, EntityUpdate::Removed(1));
    assert!(matches!(m2.updates[2].1, EntityUpdate::Delta { baseline: Some(1), .. }));
    let mut again = BitWriter::new(1024);
    again.write_ubits(snapshot::SVC_DELTAPACKETENTITIES as u32, 8);
    snapshot::write_packet_entities_msg(&mut again, &t, &m2);
    assert_eq!(again.finish(), b);

    // A delta from the frame being built (sequence 2 from 2) is refused: CL_FlushEntityPacket.
    let mut w = BitWriter::new(1024);
    snapshot::emit_packet_entities(&mut w, &t, &mut enc, Some((2, &f2)), &f2, &cx).unwrap();
    let b = w.finish();
    let mut r = BitReader::new(&b);
    r.byte().unwrap();
    let m3 = c.read_packet_entities(&mut r, &t, true, 0.0).unwrap();
    assert!(!m3.applied);
    assert!(!c.frame().valid);
}

#[test]
fn find_best_baseline_prefers_the_cheapest_earlier_entity() {
    let t = fixture();
    let a = pick(&[("origin[0]", 1.0), ("sequence", 1.0)], 10);
    let b = pick(&[("origin[0]", 2.0), ("sequence", 9.0), ("modelindex", 4.0)], 11);
    let c = pick(&[("origin[0]", 2.0), ("sequence", 9.0), ("modelindex", 4.0)], 12);
    let to = vec![a, b.clone(), c];
    let zero = st(StructId::EntityState).bytes;
    let (base, off) = snapshot::find_best_baseline(&t, &mut NoEncoder, 2, zero.clone(), &to, false, 0.0).unwrap();
    assert_eq!((off, base), (1, b));
    // A different entity type is never used.
    let beam = ent(13, |s| {
        s.set_i32("entityType", codec::ENTITY_BEAM).set_i32("sequence", 9);
    });
    let to = vec![to[1].clone(), beam];
    let (_, off) = snapshot::find_best_baseline(&t, &mut NoEncoder, 1, zero, &to, false, 0.0).unwrap();
    assert_eq!(off, 0);
}

#[test]
fn unlisted_weapons_keep_the_slot_contents_from_64_frames_earlier() {
    let t = fixture();
    let mut enc = NoEncoder;
    let zcd = st(StructId::ClientData).bytes;
    let zw = vec![st(StructId::WeaponData).bytes; 64];
    let mut ww = zw.clone();
    let mut w3 = st(StructId::WeaponData);
    w3.set_i32("m_iClip", 30);
    ww[3] = w3.bytes.clone();
    let mut c = Client::new(4, 2048);
    // Frame 1 from nothing: weapon 3 sent.
    let mut w = BitWriter::new(256);
    snapshot::write_clientdata(&mut w, &t, &mut enc, None, &zcd, &zcd, Some((&zw, &ww)), 0.0).unwrap();
    let bits = w.pos();
    let b = w.finish();
    c.incoming_sequence = 1;
    let mut r = BitReader::new(&b);
    assert_eq!(r.byte().unwrap(), snapshot::SVC_CLIENTDATA);
    let m = c.read_clientdata(&mut r, &t, 0.0).unwrap();
    assert_eq!(m.weapons.len(), 1);
    assert!(m.clientdata.is_none() && m.end_bit);
    assert_eq!(c.frame().weapondata[3], w3.bytes);
    // The re-encode matches every bit sent. The pad bits of the last byte differ: the server's
    // writes for unchanged weapons were sought back over, and their bits stay in its buffer.
    let mut again = BitWriter::new(256);
    again.write_ubits(snapshot::SVC_CLIENTDATA as u32, 8);
    snapshot::write_clientdata_msg(&mut again, &t, &m);
    assert_eq!(again.pos(), bits);
    assert_eq!(masked(&again.finish(), bits), masked(&b, bits));
    // Frame 2 from 1: nothing changed, so weapon 3 is not sent; the client's slot for frame 2 still
    // holds what it held before (zeros), not frame 1's 30 rounds.
    let mut w = BitWriter::new(256);
    snapshot::write_clientdata(&mut w, &t, &mut enc, Some(1), &zcd, &zcd, Some((&ww, &ww)), 0.0).unwrap();
    let b = w.finish();
    c.incoming_sequence = 2;
    let mut r = BitReader::new(&b);
    r.byte().unwrap();
    let m = c.read_clientdata(&mut r, &t, 0.0).unwrap();
    assert!(m.weapons.is_empty());
    assert_eq!(State::from_bytes(StructId::WeaponData, &c.frame().weapondata[3]).i32("m_iClip"), 0);
    // Clientdata itself copies every unchanged field from the delta frame.
    assert_eq!(c.frames[1].weapondata[3], w3.bytes);
}

#[test]
fn malformed_entity_input() {
    let t = fixture();
    // Truncated in the middle of a field.
    let a = pick(&[("origin[0]", 100.0)], 5);
    let mut w = BitWriter::new(64);
    codec::write_entity(&mut w, &t, &mut NoEncoder, Some(&st(StructId::EntityState).bytes), Some(&a), true, DeltaType::Entity, 0.0, 0, 8192).unwrap();
    let bits = w.pos();
    let b = w.finish();
    let mut r = BitReader::with_bits(&b, bits - 3);
    r.ubits(13).unwrap();
    let mut out = Vec::new();
    let res = codec::read_entity(&mut r, &t, &st(StructId::EntityState).bytes, &mut out, 5, DeltaType::Entity, 0.0, 8192, &mut |_| None);
    assert!(matches!(res, Err(codec::Error::Overflow(_))));
    // A number past the client's entity count.
    let mut c = Client::new(4, 64);
    let mut w = BitWriter::new(64);
    w.write_ubits(100, 13);
    let b = w.finish();
    assert_eq!(c.read_baselines(&mut BitReader::new(&b), &t), Err(codec::Error::BadEntityNumber(100)));
    // Uninitialized tables are reported, not asserted.
    let empty = Tables::default();
    let mut w = BitWriter::new(64);
    assert_eq!(
        codec::write_usercmd(&mut w, &empty, &mut NoEncoder, &st(StructId::UserCmd).bytes, &st(StructId::UserCmd).bytes),
        Err(codec::Error::TableNotInitialized(TableId::UserCmd))
    );
}
