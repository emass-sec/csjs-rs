// SPDX-License-Identifier: GPL-3.0-or-later
use csrs_spy::names::{DLL_FUNCS, ENGINE_FUNCS};
use csrs_spy::record::*;

#[test]
fn slot_names_match_the_indices_the_hooks_use() {
    assert_eq!(ENGINE_FUNCS[46], "pfnMessageBegin");
    assert_eq!(ENGINE_FUNCS[47], "pfnMessageEnd");
    assert_eq!(ENGINE_FUNCS[48], "pfnWriteByte");
    assert_eq!(ENGINE_FUNCS[55], "pfnWriteEntity");
    assert_eq!(ENGINE_FUNCS[71], "pfnIndexOfEdict");
    assert_eq!(ENGINE_FUNCS[75], "pfnRegUserMsg");
    assert_eq!(ENGINE_FUNCS[81], "pfnServerPrint");
    assert_eq!(DLL_FUNCS[22], "pfnServerDeactivate");
    assert_eq!(DLL_FUNCS[25], "pfnStartFrame");
    assert_eq!(DLL_FUNCS[34], "pfnPM_Move");
}

#[test]
fn messages_get_names_and_are_capped_per_name() {
    let mut r = MessageRecorder::new(2);
    r.register(100, "Health", 1);
    for hp in [100, 90, 80] {
        r.begin(1.5, 1, 100, None, 3);
        r.write(Arg::Byte(hp));
        let kept = r.end();
        assert_eq!(kept.is_some(), hp != 80, "the third Health is only counted");
    }
    r.begin(2.0, 2, 23, Some([1.0, 2.0, 3.0]), -1);
    r.write(Arg::Coord(1.25));
    let svc = r.end().unwrap();
    assert_eq!(svc.name, "svc_23");
    r.begin(2.0, 2, 120, None, -1);
    assert_eq!(r.end().unwrap().name, "unregistered_120");
    assert_eq!(r.counts["Health"], 3);
    r.write(Arg::Byte(1));
    assert_eq!(r.stray_writes, 1);
    assert_eq!(r.end(), None);
}

#[test]
fn message_json_is_exact_and_escapes_bytes() {
    let mut r = MessageRecorder::new(10);
    r.register(70, "SayText", -1);
    r.begin(0.1, 0, 70, None, 1);
    r.write(Arg::Byte(1));
    r.write(Arg::Str(b"a\"b\\c\n\xff".to_vec()));
    r.write(Arg::Angle(0.1));
    r.write(Arg::Short(-2));
    let json = r.end().unwrap().to_json();
    assert_eq!(
        json,
        r#"{"t":0.1,"dest":0,"type":70,"name":"SayText","target":1,"args":[["byte",1],["string","a\"b\\c\n\u00ff"],["angle",0.1],["short",-2]]}"#
    );
}

#[test]
fn census_counts_used_slots() {
    let mut counts = [0u32; 159];
    counts[46] = 10;
    counts[81] = 2;
    let tsv = census_tsv(&counts);
    assert!(tsv.contains("46\tpfnMessageBegin\t10\n"));
    assert!(tsv.ends_with("# slots used at least once: 2 of 159; total calls: 12\n"));
    assert_eq!(tsv.lines().count(), 1 + 159 + 1);
}

#[test]
fn pmove_records_have_a_fixed_size() {
    let before = PmBefore {
        head: [1; pm::HEAD],
        cmd: [2; pm::CMD_SIZE],
        nummoveent: 3,
        numvisent: 4,
        physinfo: [5; pm::PHYSINFO_SIZE],
        movevars: [6; pm::MOVEVARS_SIZE],
        hulls: [7; pm::HULLS_SIZE],
    };
    let rec = pm_record(9, 1, 2.5, &before, &[8; pm::HEAD], 11);
    assert_eq!(rec.len(), PM_RECORD_SIZE);
    assert_eq!(PM_RECORD_SIZE, 1772);
    assert_eq!(&rec[0..4], &9u32.to_le_bytes());
    assert_eq!(&rec[PM_RECORD_SIZE - 4..], &11i32.to_le_bytes());
    assert_eq!(&pm_header()[..8], b"CSRSPM01");
    assert_eq!(rec[rec::CMD], 2);
    assert_eq!(rec[rec::MOVEVARS], 6);
    assert_eq!(rec[rec::AFTER_HEAD], 8);
    assert_eq!(rec::NUMTOUCH + 4, PM_RECORD_SIZE);
    // The layout constants are consistent with each other.
    assert_eq!(pm::PLAYER_MINS, pm::MOVEVARS_PTR + 4);
    assert_eq!(pm::NUMTOUCH, pm::CMD + pm::CMD_SIZE);
    assert_eq!(pm::MOVEVARS_PTR, pm::PHYSINFO + pm::PHYSINFO_SIZE);
}

#[test]
fn wire_bytes_follow_the_engine_encoding() {
    let args = [
        Arg::Byte(200),
        Arg::Char(-1),
        Arg::Short(-2),
        Arg::Long(0x01020304),
        Arg::Angle(90.0),
        Arg::Angle(-90.0),
        Arg::Coord(-1.5),
        Arg::Str(b"hi".to_vec()),
        Arg::Entity(3),
    ];
    assert_eq!(payload(&args, false), vec![200, 0xff, 0xfe, 0xff, 4, 3, 2, 1, 64, 192, 0xf4, 0xff, b'h', b'i', 0, 3, 0]);
    assert_eq!(Arg::Coord(-1.5).wire(true), (-2i16).to_le_bytes().to_vec());
    let v = serde_json::json!("a\u{ff}");
    assert_eq!(Arg::from_json_pair("string", &v), Some(Arg::Str(b"a\xff".to_vec())));
}
