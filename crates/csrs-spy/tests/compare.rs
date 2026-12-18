// SPDX-License-Identifier: GPL-3.0-or-later
use csrs_spy::compare::{self, CallClass, CallReport, Val};
use csrs_spy::pmq::{self, kind, Enc, Fn, Query};
use csrs_spy::record::pm;
use csrs_spy::{fpenv, stream};

#[test]
fn ulp_distance_counts_representable_values() {
    let one = 1.0f32;
    let next = f32::from_bits(one.to_bits() + 1);
    assert_eq!(compare::ulp32(one, one), 0);
    assert_eq!(compare::ulp32(one, next), 1);
    assert_eq!(compare::ulp32(next, one), 1);
    assert_eq!(compare::ulp32(0.0, -0.0), 1, "the two zeros are adjacent");
    assert_eq!(compare::ulp32(-f32::from_bits(1), f32::from_bits(1)), 3, "across zero: -min, -0, +0, +min");
    assert_eq!(compare::ulp32(f32::NAN, f32::NAN), 0);
    assert_eq!(compare::ulp32(f32::NAN, 1.0), u64::MAX);
    assert_eq!(compare::ulp64(1.0, f64::from_bits(1.0f64.to_bits() + 2)), 2);
}

#[test]
fn head_fields_cover_every_byte_once() {
    let mut covered = vec![0u8; pm::HEAD];
    for &(_, off, k) in compare::HEAD_FIELDS {
        let len = match k {
            compare::Kind::Int | compare::Kind::Float | compare::Kind::Char => 4,
            compare::Kind::Vec3 => 12,
            compare::Kind::CStr(n) => n,
        };
        for b in &mut covered[off..off + len] {
            *b += 1;
        }
    }
    assert!(covered.iter().all(|&c| c == 1), "HEAD_FIELDS must tile the first {} bytes", pm::HEAD);
    // Fields measured independently (record.rs) agree with the table.
    let at = |n: &str| compare::HEAD_FIELDS.iter().find(|f| f.0 == n).unwrap().1;
    assert_eq!((at("origin"), at("velocity"), at("flags"), at("usehull"), at("onground"), at("maxspeed")), (pm::H_ORIGIN, pm::H_VELOCITY, pm::H_FLAGS, pm::H_USEHULL, pm::H_ONGROUND, pm::H_MAXSPEED));
}

#[test]
fn head_differences_are_named_and_measured() {
    let mut a = vec![0u8; pm::HEAD];
    a[pm::H_VELOCITY..pm::H_VELOCITY + 4].copy_from_slice(&250.0f32.to_le_bytes());
    let mut b = a.clone();
    b[pm::H_VELOCITY..pm::H_VELOCITY + 4].copy_from_slice(&f32::from_bits(250.0f32.to_bits() + 2).to_le_bytes());
    b[pm::H_ONGROUND..pm::H_ONGROUND + 4].copy_from_slice(&(-1i32).to_le_bytes());
    let d = compare::diff(&compare::decode_head(&a), &compare::decode_head(&b));
    assert_eq!(d.len(), 2);
    assert_eq!((d[0].name.as_str(), d[0].ulp, d[0].is_numeric()), ("velocity[0]", Some(2), true));
    assert_eq!((d[1].name.as_str(), d[1].is_numeric()), ("onground", false));
    let mut r = CallReport::default();
    r.diffs.push(("state".into(), d[0].clone()));
    assert_eq!(r.class(), CallClass::Numeric);
    r.diffs.push(("state".into(), d[1].clone()));
    assert_eq!(r.class(), CallClass::Logic);
}

#[test]
fn query_layouts_decode_what_the_spy_encodes() {
    let mut a = Enc::default();
    a.vec3([1.0, 2.0, 3.0]).vec3([4.0, 5.0, 6.0]).i32(0).i32(-1);
    let mut r = Enc::default();
    r.bytes(&[0u8; 68]);
    let (args, res) = compare::decode_query(Fn::PlayerTrace as u16, &a.0, &r.0).unwrap();
    assert_eq!(args.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["start[0]", "start[1]", "start[2]", "end[0]", "end[1]", "end[2]", "flags", "ignore_pe"]);
    assert_eq!(res.len(), 17);
    // Optional parts: PointContents with and without the true contents.
    let mut p = Enc::default();
    p.vec3([0.0; 3]).u8(1);
    assert!(compare::decode_query(Fn::PointContents as u16, &p.0, &[1, 0, 0, 0, 2, 0, 0, 0]).is_some());
    assert!(compare::decode_query(Fn::PointContents as u16, &p.0, &[1, 0, 0, 0]).is_some());
    // A hull reference with its clip data; a trailing byte is rejected.
    let mut h = Enc::default();
    h.u32(0x1234).i32(5).u8(1).bytes(&[0; 32]).i32(3).vec3([0.0; 3]);
    let args = compare::decode_args(Fn::HullPointContents as u16, &h.0).unwrap();
    assert!(args.iter().any(|x| x.0 == "hull.handle" && x.1 == Val::Int(5)));
    h.u8(0);
    assert!(compare::decode_args(Fn::HullPointContents as u16, &h.0).is_none());
    // Every callback has an argument layout the decoder accepts for empty input or rejects cleanly.
    for f in pmq::FNS.iter() {
        let _ = compare::decode_args(f.0 as u16, &[]);
    }
}

#[test]
fn stream_reader_returns_whole_calls_in_order() {
    let mut s = pmq::MAGIC.to_vec();
    pmq::chunk(&mut s, kind::STREAM_INFO, b"format=2\nreference=sse2\n");
    let mut m = Enc::default();
    m.f32(1.5).str(Some(b"jump"));
    pmq::chunk(&mut s, kind::MARK, &m.0);
    let mut b = Enc::default();
    b.u32(0).u8(1).i32(1).f32(2.0).i32(3);
    pmq::chunk(&mut s, kind::CALL_BEGIN, &b.0);
    let mut before = Enc::default();
    before.bytes(&[0; pm::HEAD]).bytes(&[0; pm::CMD_SIZE]).i32(0).i32(0).bytes(&[0; pm::PHYSINFO_SIZE]).bytes(&[0; pm::MOVEVARS_SIZE]).bytes(&[0; pm::HULLS_SIZE]).i32(1);
    pmq::chunk(&mut s, kind::STATE_BEFORE, &before.0);
    for (ord, f) in [(1u32, Fn::PlayerTrace), (0, Fn::PointContents)] {
        let q = Query { ordinal: ord, fn_id: f as u16, depth: 0, class: 0, usehull: 0, args: vec![], result: vec![] };
        pmq::chunk(&mut s, kind::QUERY, &q.encode());
    }
    let mut after = Enc::default();
    after.bytes(&[0; pm::HEAD]).i32(0);
    pmq::chunk(&mut s, kind::STATE_AFTER, &after.0);
    let mut end = Enc::default();
    end.u32(0).u32(2);
    pmq::chunk(&mut s, kind::CALL_END, &end.0);
    let mut ev = stream::events(&s);
    assert!(matches!(ev.next(), Some(stream::Event::Info(t)) if t.contains("reference=sse2")));
    assert!(matches!(ev.next(), Some(stream::Event::Mark(t, l)) if t == 1.5 && l == "jump"));
    let Some(stream::Event::Call(c)) = ev.next() else { panic!("call") };
    assert_eq!((c.seq, c.player_index, c.before.runfuncs, c.declared_queries), (0, 3, 1, 2));
    assert_eq!(c.queries.iter().map(|q| q.ordinal).collect::<Vec<_>>(), [0, 1], "sorted by ordinal");
    assert!(ev.next().is_none() && ev.error.is_none());
    // A truncated stream is reported, not silently accepted.
    let mut t = stream::events(&s[..s.len() - 3]);
    while t.next().is_some() {}
    assert!(t.error.is_some());
}

#[test]
fn fpenv_names_the_linux_defaults() {
    assert!(fpenv::is_default(0x037f, 0x1f80));
    assert!(fpenv::is_default(0x037f, 0x1fa0), "sticky exception flags are not part of the mode");
    assert!(!fpenv::is_default(0x027f, 0x1f80), "53-bit precision control");
    assert!(!fpenv::is_default(0x037f, 0x9f80), "flush-to-zero");
    let d = fpenv::describe(0x037f, 0x1f80);
    assert!(d.contains("extended (64-bit)") && d.contains("flush-to-zero off"), "{d}");
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let (cw, mx) = fpenv::read();
        assert!(fpenv::is_default(cw, mx), "the test process runs with the defaults: {}", fpenv::describe(cw, mx));
    }
}
