// SPDX-License-Identifier: GPL-3.0-or-later
use csrs_spy::pmq::{self, kind, layout as L, Class, Enc, Fn, Query};
use csrs_spy::record::pm;

#[test]
fn callback_offsets_follow_the_struct() {
    // 30 pointers, 4 bytes apart, with `runfuncs` between memfgets and PM_PlaySound.
    let offs: Vec<usize> = pmq::FNS[..30].iter().map(|f| f.3).collect();
    assert_eq!(offs[0], pm::PLAYER_MINS + pm::HULLS_SIZE);
    for w in offs.windows(2) {
        let gap = w[1] - w[0];
        assert!(gap == 4 || (gap == 8 && w[0] + 4 == L::RUNFUNCS), "gap {gap} after {}", w[0]);
    }
    assert_eq!(offs[29] + 4, pm::SIZE, "PM_TraceSurface is the last field");
    for (i, f) in pmq::FNS.iter().enumerate() {
        assert_eq!(f.0 as usize, i + 1, "ids follow the field order");
    }
}

#[test]
fn entity_list_bounds_match_the_measured_offsets() {
    assert_eq!(L::PHYSENTS + L::MAX_PHYSENTS * L::PHYSENT_SIZE, pm::NUMMOVEENT);
    assert_eq!(L::MOVEENTS, pm::NUMMOVEENT + 4);
    assert_eq!(L::MOVEENTS + L::MAX_MOVEENTS * L::PHYSENT_SIZE, pm::NUMVISENT);
    assert_eq!(L::VISENTS + L::MAX_PHYSENTS * L::PHYSENT_SIZE, pm::CMD);
    assert_eq!(L::TOUCHINDEX, pm::NUMTOUCH + 4);
    assert_eq!(L::TOUCHINDEX + L::MAX_TOUCH * L::PMTRACE_SIZE, pm::PHYSINFO);
    const _: () = assert!(L::MODEL_HULLS + L::MAX_MAP_HULLS * L::HULL_SIZE <= 392);
}

#[test]
fn queries_round_trip() {
    let mut a = Enc::default();
    a.vec3([1.0, -2.5, 3.0]).vec3([4.0, 5.0, 6.0]).i32(0).i32(-1);
    let q = Query { ordinal: 7, fn_id: Fn::PlayerTrace as u16, depth: 0, class: Class::WorldQuery as u8, usehull: 1, args: a.0, result: vec![9; 68] };
    assert_eq!(Query::decode(&q.encode()), Some(q));
    let mut s = Enc::default();
    s.str(None).str(Some(b"ab"));
    let mut d = pmq::Dec(&s.0);
    assert_eq!(d.str(), Some(None));
    assert_eq!(d.str(), Some(Some(&b"ab"[..])));
}

fn call(stream: &mut Vec<u8>, seq: u32, queries: &[(u32, Fn, u8)]) {
    let mut b = Enc::default();
    b.u32(seq).u8(1).i32(1).f32(1.0).i32(0);
    pmq::chunk(stream, kind::CALL_BEGIN, &b.0);
    let mut e = Enc::default();
    e.u8(0).u32(0);
    pmq::chunk(stream, kind::ENTITIES, &e.0);
    for &(ordinal, f, depth) in queries {
        let class = pmq::fn_info(f as u16).unwrap().2 as u8;
        let q = Query { ordinal, fn_id: f as u16, depth, class, usehull: 0, args: vec![], result: vec![] };
        pmq::chunk(stream, kind::QUERY, &q.encode());
    }
    let mut end = Enc::default();
    end.u32(seq).u32(queries.len() as u32);
    pmq::chunk(stream, kind::CALL_END, &end.0);
}

#[test]
fn validator_accepts_ordered_calls_and_nested_filters() {
    let mut s = pmq::MAGIC.to_vec();
    pmq::chunk(&mut s, kind::STREAM_INFO, b"format=2\n");
    call(&mut s, 0, &[(0, Fn::PointContents, 0), (2, Fn::Filter, 1), (1, Fn::PlayerTraceEx, 0)]);
    call(&mut s, 1, &[]);
    let mut c = Enc::default();
    c.i32(1).f32(2.0).str(Some(b"cl_pmove_version 1.0"));
    pmq::chunk(&mut s, kind::CLIENT_COMMAND, &c.0);
    let sum = pmq::validate(&s).unwrap();
    assert_eq!((sum.calls_move, sum.queries, sum.nested, sum.client_commands), (2, 3, 1, 1));
    assert_eq!(sum.info, vec!["format=2".to_string()]);
}

#[test]
fn validator_rejects_divergent_structure() {
    let mut gap = pmq::MAGIC.to_vec();
    call(&mut gap, 0, &[(0, Fn::RandomLong, 0), (2, Fn::RandomLong, 0)]);
    assert!(pmq::validate(&gap).unwrap_err().contains("ordinals"));
    let mut nested = pmq::MAGIC.to_vec();
    call(&mut nested, 0, &[(0, Fn::PlayerTrace, 1)]);
    assert!(pmq::validate(&nested).unwrap_err().contains("not a game callback"));
    let mut seq = pmq::MAGIC.to_vec();
    call(&mut seq, 1, &[]);
    assert!(pmq::validate(&seq).unwrap_err().contains("expected 0"));
    assert!(pmq::validate(b"CSRSPM01").is_err());
}

mod director {
    use csrs_spy::director::*;

    #[test]
    fn parses_a_scenario() {
        let sc = parse(
            "player A 1\nplayer B 2\n0 mark ladder climb\n0 A tp ent:func_ladder:0:front\n0.5 A look keep -60 # up\n\
             0.5 A move 250 0 0\n3 A buttons jump,duck\n4 A autojump on\n5 B tp near:A:0,0,0\n6 A use func_door 2\n9 end\n",
        )
        .unwrap();
        assert_eq!(sc.players, vec![("A".into(), 1), ("B".into(), 2)]);
        assert_eq!(sc.steps.len(), 9);
        assert_eq!(sc.steps[0].verb, Verb::Mark("ladder climb".into()));
        assert_eq!(sc.steps[1].verb, Verb::Tp(Target::Ent { class: "func_ladder".into(), n: 0, place: Place::Front }, None));
        assert_eq!(sc.steps[2].verb, Verb::Look(None, -60.0));
        assert_eq!(sc.steps[4].verb, Verb::Buttons(0b110));
        assert!(parse("player A 1\n1 C move 1 0 0\n").unwrap_err().contains("unknown player"));
        assert!(parse("player A 1\n1 A fly\n").is_err());
        let nan = parse("player A 1\n1 A push nan,0,0\n").unwrap();
        assert!(matches!(nan.steps[0].verb, Verb::Push(v) if v[0].is_nan()));
    }

    #[test]
    fn autojump_presses_only_on_landing_frames() {
        let mut i = Input { autojump: true, forward: 250.0, ..Default::default() };
        let b: Vec<bool> = [true, true, false, false, true, true].iter().map(|&g| i.frame(0.01, g).5 & IN_JUMP != 0).collect();
        assert_eq!(b, vec![true, false, false, false, true, false]);
        let mut t = Input { turn: 90.0, yaw: 350.0, ..Default::default() };
        assert_eq!(t.frame(0.5, true).0, 35.0);
    }

    #[test]
    fn ladder_candidates_face_the_thin_side() {
        let c = place_candidates([0.0, 0.0, 0.0], [4.0, 64.0, 128.0], Place::Front);
        assert_eq!(c[0], ([-18.0, 32.0, 37.0], Some(0.0)));
        assert_eq!(c[1], ([22.0, 32.0, 37.0], Some(180.0)));
        assert!(c.iter().all(|p| p.0[2] <= 128.0 + 36.0));
        let t = place_candidates([0.0, 0.0, 0.0], [100.0, 200.0, 10.0], Place::Top);
        assert_eq!((t.len(), t[0].0, t[1].0), (20, [50.0, 100.0, 47.0], [25.0, 50.0, 47.0]));
    }
}

#[test]
fn validator_collects_marks() {
    let mut s = pmq::MAGIC.to_vec();
    let mut m = Enc::default();
    m.f32(3.5).str(Some(b"ladder up"));
    pmq::chunk(&mut s, kind::MARK, &m.0);
    call(&mut s, 0, &[]);
    assert_eq!(pmq::validate(&s).unwrap().marks, vec![(3.5, "ladder up".to_string())]);
}

#[test]
fn director_sets_movement_bits_like_a_client() {
    use csrs_spy::director::*;
    let mut i = Input { forward: 250.0, side: -100.0, ..Default::default() };
    let b = i.frame(0.01, true).5;
    assert_eq!(b & (IN_FORWARD | IN_MOVELEFT), IN_FORWARD | IN_MOVELEFT);
    assert_eq!(b & (IN_BACK | IN_MOVERIGHT), 0);
}
