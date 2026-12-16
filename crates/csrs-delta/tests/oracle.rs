// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential tests against the delta oracle: our C driver linked with the engine's unmodified
//! `net_encode.c`, `net_buffer.c` and `crtlib.c` (`experiments/delta-oracle`, built by its
//! `build.sh` to `target/delta-oracle/`). Skipped when the oracle has not been built.
//!
//! The strict comparison is with the SSE2 build (the numeric baseline, D14): every encoded byte,
//! every decoded state byte, every bit count. The x87 build is compared too, and its differences
//! are counted and printed, not failed (x87 converts out-of-range floats differently).
//!
//! The tables come from the synthetic fixture, or from the server's real `delta.lst` when
//! `CSRS_DELTA_LST` names it or it is mounted at `/data/delta.lst`
//! (`MOUNT="src=<game>/cstrike,dst=/data,readonly" scripts/cargo.sh test`). It is read at run time
//! and never copied into the repository.

use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::codec::{self, DeltaType};
use csrs_delta::table::*;
use csrs_delta::{layout, StructId, UnsetList};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic-delta.lst")
}

/// The real delta.lst if one is available. With `CSRS_REQUIRE_INPUTS` set, a missing one fails instead (S4-R A4).
fn real_delta_lst() -> Option<PathBuf> {
    let p = std::env::var_os("CSRS_DELTA_LST").map(PathBuf::from).or_else(|| Some(PathBuf::from("/data/delta.lst"))).filter(|p| p.is_file());
    assert!(p.is_some() || !required(), "a real delta.lst is required (CSRS_DELTA_LST; CSRS_REQUIRE_INPUTS is set)");
    p
}

fn required() -> bool {
    std::env::var_os("CSRS_REQUIRE_INPUTS").is_some()
}

/// A test that ends without running because an input is missing: stderr, and a line in `$CSRS_SKIP_LOG` when set
/// (`scripts/test-all.sh` counts it as skipped, not passed; S4-R A4).
fn skipped(why: &str) {
    eprintln!("{why}; skipped");
    if let Some(path) = std::env::var_os("CSRS_SKIP_LOG") {
        use std::io::Write;
        let f = std::fs::OpenOptions::new().create(true).append(true).open(path);
        // One write per line, so tests skipping at once on other threads do not interleave (O_APPEND).
        let line = format!("csrs-delta oracle\t{why}\n");
        assert!(f.and_then(|mut f| f.write_all(line.as_bytes())).is_ok(), "CSRS_SKIP_LOG could not be written");
    }
}

struct Oracle {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Oracle {
    fn start(flavour: &str) -> Option<Oracle> {
        let path = root().join("target/delta-oracle").join(format!("oracle-{flavour}"));
        if !path.is_file() {
            assert!(!required(), "the delta oracle {} is required (experiments/delta-oracle/build.sh; CSRS_REQUIRE_INPUTS is set)", path.display());
            skipped(&format!("delta oracle {} not built (experiments/delta-oracle/build.sh)", path.display()));
            return None;
        }
        let child = Command::new(&path).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
        assert!(child.is_ok() || !required(), "the delta oracle {} did not start: {:?}", path.display(), child.as_ref().err());
        let mut child = child.ok()?;
        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);
        Some(Oracle { _child: child, stdin, stdout })
    }
    fn cmd(&mut self, line: &str) -> String {
        writeln!(self.stdin, "{line}").unwrap();
        self.stdin.flush().unwrap();
        let mut out = String::new();
        self.stdout.read_line(&mut out).unwrap();
        assert!(!out.starts_with("ERR"), "oracle: {out} for {}", &line[..line.len().min(200)]);
        out.trim_end().to_string()
    }
    fn init(&mut self, lst: &Path) {
        assert_eq!(self.cmd(&format!("INIT {}", lst.display())), "OK");
    }
}

fn hex(b: &[u8]) -> String {
    if b.is_empty() {
        return "-".into();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    if s == "-" {
        return Vec::new();
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

/// xorshift64*: deterministic, no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

/// A value for one field, biased to boundaries and quantization thresholds.
fn put_field(rng: &mut Rng, f: &Field, b: &mut [u8]) {
    let o = f.offset;
    let max = if f.bits >= 32 { u32::MAX as i64 } else { (1i64 << (f.bits - (f.flags & DT_SIGNED != 0) as u32)) - 1 };
    let mul = f.mul as f64;
    if f.flags & DT_STRING != 0 {
        let n = rng.below(f.size.min(40) as u64) as usize;
        for i in 0..n {
            let cs = b" abcXYZ09%_\\/.\x7f\xe9";
            b[o + i] = cs[rng.below(cs.len() as u64) as usize];
        }
        b[o + n] = 0;
        return;
    }
    let int: i64 = match rng.below(9) {
        0 => 0,
        1 => max,
        2 => max + 1,
        3 => -max - 1,
        4 => -max - 2,
        5 => -1,
        6 => rng.next() as i32 as i64,
        7 => [i32::MIN as i64, i32::MAX as i64, 1 << 16, 255, 256, 32767, 32768][rng.below(7) as usize],
        _ => rng.below(2 * max.min(1 << 20) as u64 + 1) as i64 - max.min(1 << 20),
    };
    let width = if f.flags & DT_BYTE != 0 {
        1
    } else if f.flags & DT_SHORT != 0 {
        2
    } else {
        4
    };
    if f.flags & (DT_BYTE | DT_SHORT | DT_INTEGER) != 0 {
        let v = if rng.chance(30) && mul != 1.0 { (int as f64 / mul) as i64 } else { int };
        b[o..o + width].copy_from_slice(&(v as u32).to_le_bytes()[..width]);
        return;
    }
    let fv: f32 = match rng.below(10) {
        0 => (int as f64 / mul) as f32,
        1 => ((int as f64 + 0.5) / mul) as f32,
        2 => f32::from_bits((((int as f64 + 0.5) / mul) as f32).to_bits() ^ 1),
        3 => [0.0, -0.0, f32::NAN, f32::INFINITY, -f32::INFINITY, 1e10, -1e10, 2147483648.0, -2147483904.0][rng.below(9) as usize],
        4 => f32::from_bits(rng.next() as u32),
        5 => (rng.below(720000) as f32 - 360000.0) / 1000.0,
        6 => (rng.below(1 << 20) as f32) / 37.0,
        _ => {
            // Near a quantization step: k / mul nudged up or down by an ulp.
            let x = (int as f64 / mul) as f32;
            if rng.chance(50) {
                f32::from_bits(x.to_bits().wrapping_add(1))
            } else {
                f32::from_bits(x.to_bits().wrapping_sub(1))
            }
        }
    };
    b[o..o + 4].copy_from_slice(&fv.to_bits().to_le_bytes());
}

/// Random `from` / `to` images for a table: random background bytes, then field values, some of
/// them equal on both sides.
fn states(rng: &mut Rng, id: StructId, tb: &Table) -> (Vec<u8>, Vec<u8>) {
    let size = layout(id).size;
    let mut from: Vec<u8> = (0..size).map(|_| rng.next() as u8).collect();
    let mut to: Vec<u8> = if rng.chance(20) { from.clone() } else { (0..size).map(|_| rng.next() as u8).collect() };
    // Every string member gets a terminator first, so no C string runs past the struct.
    for m in &layout(id).members {
        if matches!(m.ctype, csrs_delta::layout::CType::Chars(_)) {
            from[m.offset + m.size - 1] = 0;
            to[m.offset + m.size - 1] = 0;
        }
    }
    for f in &tb.fields {
        put_field(rng, f, &mut from);
        if rng.chance(35) {
            let n = if f.flags & DT_STRING != 0 { f.size } else { 4.min(size - f.offset) };
            to[f.offset..f.offset + n].copy_from_slice(&from[f.offset..f.offset + n]);
        } else {
            put_field(rng, f, &mut to);
        }
    }
    (from, to)
}

fn kind_struct(k: char) -> (StructId, TableId) {
    match k {
        'U' => (StructId::UserCmd, TableId::UserCmd),
        'E' => (StructId::Event, TableId::Event),
        'M' => (StructId::MoveVars, TableId::MoveVars),
        'C' => (StructId::ClientData, TableId::ClientData),
        'W' => (StructId::WeaponData, TableId::WeaponData),
        _ => unreachable!(),
    }
}

/// The bits of `bytes` (`bits` long) after the first `skip`.
fn skip_bits(bytes: &[u8], bits: usize, skip: usize) -> (Vec<u8>, usize) {
    let mut r = BitReader::with_bits(bytes, bits);
    r.seek(skip).unwrap();
    let rest = r.read_bits(bits - skip).unwrap();
    let mut w = BitWriter::new(rest.len() + 8);
    w.write_bits(&rest, bits - skip);
    (w.finish(), bits - skip)
}

fn parse_enc(s: &str) -> (usize, Vec<u8>, i32) {
    let p: Vec<&str> = s.split(' ').collect();
    assert_eq!(p[0], "BITS", "{s}");
    (p[1].parse().unwrap(), unhex(p[2]), p[3].parse().unwrap())
}

fn parse_dec(s: &str) -> (i64, i32, Vec<u8>) {
    let p: Vec<&str> = s.split(' ').collect();
    assert_eq!(p[0], "STATE", "{s}");
    (p[1].parse().unwrap(), p[2].parse().unwrap(), unhex(p[3]))
}

#[derive(Default)]
struct Diag {
    x87_enc: usize,
    x87_dec: usize,
    cases: usize,
}

/// One random case of a non-entity kind against both oracles; the SSE2 one strictly.
fn run_struct_case(rng: &mut Rng, t: &Tables, sse: &mut Oracle, cl: &mut Oracle, x87: &mut Option<Oracle>, k: char, d: &mut Diag) {
    let (sid, tid) = kind_struct(k);
    if !t[tid].initialized {
        return;
    }
    let (from, to) = states(rng, sid, &t[tid]);
    let tb = [0.0, 1.0, 12.5, 1234.567, -3.25][rng.below(5) as usize];
    let windex = rng.below(64) as u32;
    let mut enc = csrs_delta::NoEncoder;
    let mut w = BitWriter::new(1 << 16);
    let wrote = match k {
        'U' => codec::write_usercmd(&mut w, t, &mut enc, &from, &to).map(|_| true),
        'E' => codec::write_event(&mut w, t, &mut enc, &from, &to).map(|_| true),
        'M' => codec::write_movevars(&mut w, t, &mut enc, &from, &to),
        'C' => codec::write_clientdata(&mut w, t, &mut enc, &from, &to, tb).map(|_| true),
        'W' => codec::write_weapondata(&mut w, t, &mut enc, &from, &to, tb, windex),
        _ => unreachable!(),
    }
    .unwrap();
    let bits = w.pos();
    let ours = w.finish();
    let line = format!("ENC {k} {tb} {windex} 0 0 {} {}", hex(&from), hex(&to));
    let (obits, obytes, or) = parse_enc(&sse.cmd(&line));
    assert_eq!((bits, &ours), (obits, &obytes), "ENC {k}: bits and bytes differ\n{line}");
    if k == 'M' {
        assert_eq!(wrote, or != 0, "movevars return");
    }
    if let Some(x) = x87.as_mut() {
        if parse_enc(&x.cmd(&line)).1 != obytes {
            d.x87_enc += 1;
        }
    }
    d.cases += 1;
    if bits == 0 {
        return;
    }
    // Decode what was encoded: in the oracle and here, from the same from-state.
    let skip = match k {
        'M' => 8,
        'W' => 7,
        _ => 0,
    };
    let (body, nbits) = skip_bits(&ours, bits, skip);
    let line = format!("DEC {k} {tb} 0 0 {} {nbits} {}", hex(&from), hex(&body));
    let (oused, _, ostate) = parse_dec(&cl.cmd(&line));
    let mut r = BitReader::with_bits(&body, nbits);
    let mut state = match k {
        'C' => vec![0; from.len()],
        _ => from.clone(),
    };
    match k {
        'U' => drop(codec::read_usercmd(&mut r, t, &from, &mut state).unwrap()),
        'E' => drop(codec::read_event(&mut r, t, &from, &mut state).unwrap()),
        'M' => drop(codec::read_movevars(&mut r, t, &from, &mut state).unwrap()),
        'C' => drop(codec::read_clientdata(&mut r, t, &from, &mut state, tb).unwrap()),
        'W' => drop(codec::read_weapondata(&mut r, t, &from, &mut state, tb).unwrap()),
        _ => unreachable!(),
    }
    assert_eq!((r.pos() as i64, hex(&state)), (oused, hex(&ostate)), "DEC {k}: state differs\n{line}");
    assert_eq!(oused as usize, nbits, "DEC {k}: did not consume the whole update");
    if let Some(x) = x87.as_mut() {
        if parse_dec(&x.cmd(&line)).2 != ostate {
            d.x87_dec += 1;
        }
    }
}

fn entity_states(rng: &mut Rng, t: &Tables, delta: DeltaType) -> (Vec<u8>, Vec<u8>) {
    let ty = [1, 1, 1, 2, 0, 3][rng.below(6) as usize];
    let id = codec::entity_table(ty, delta);
    let (mut from, mut to) = states(rng, StructId::EntityState, &t[id]);
    let num = rng.below(2048) as i32;
    to[0..4].copy_from_slice(&ty.to_le_bytes());
    to[4..8].copy_from_slice(&num.to_le_bytes());
    let fty: i32 = if rng.chance(70) { ty } else { [0, 1, 2, 3][rng.below(4) as usize] };
    from[0..4].copy_from_slice(&fty.to_le_bytes());
    from[4..8].copy_from_slice(&(if rng.chance(80) { num } else { rng.below(2048) as i32 }).to_le_bytes());
    (from, to)
}

fn set_unset(sse: &mut Oracle, x87: &mut Option<Oracle>, u: &mut UnsetList, rng: &mut Rng) {
    for (i, list) in [&mut u.entity, &mut u.player, &mut u.custom].into_iter().enumerate() {
        list.clear();
        for _ in 0..rng.below(4) {
            list.push(rng.below(24) as i32 - 2);
        }
        let s = if list.is_empty() { "-".into() } else { list.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",") };
        let line = format!("UNSET {} {s}", 5 + i);
        assert_eq!(sse.cmd(&line), "OK");
        if let Some(x) = x87.as_mut() {
            assert_eq!(x.cmd(&line), "OK");
        }
    }
}

const RING_NEXT: i32 = 100;
/// The oracle splits a line into at most 64 tokens: `RING next count` and 60 states.
const RING_COUNT: usize = 60;

fn run_entity_case(rng: &mut Rng, t: &Tables, sse: &mut Oracle, cl: &mut Oracle, u: &mut UnsetList, ring: &[Vec<u8>], d: &mut Diag) {
    let delta = [DeltaType::Entity, DeltaType::Player, DeltaType::Static][rng.below(3) as usize];
    let (mut from, to) = entity_states(rng, t, delta);
    let tb = [0.0, 1.0, 12.5, 1234.567][rng.below(4) as usize];
    let force = rng.chance(30);
    let remove = rng.chance(10);
    let baseline = if rng.chance(50) { 0 } else { rng.below(127) as i32 - 64 };
    // The state a positive offset names on the client: the server encodes against that same state.
    // (Slots before the 60 written ones are still zero in the oracle's static ring.)
    let ring_state = |off: i32| RING_COUNT.checked_sub(off as usize).map_or(vec![0; layout(StructId::EntityState).size], |i| ring[i].clone());
    if baseline > 0 && delta != DeltaType::Static {
        from = ring_state(baseline);
    }
    let mut w = BitWriter::new(1 << 16);
    codec::write_entity(&mut w, t, u, Some(&from), (!remove).then_some(&to[..]), force, delta, tb, baseline, codec::MAX_EDICTS).unwrap();
    let bits = w.pos();
    let ours = w.finish();
    let to_hex = if remove { "-".to_string() } else { hex(&to) };
    if remove {
        // The oracle always passes a `to` pointer, so removals (to == NULL) are checked against
        // the engine's two writes by hand.
        let mut want = BitWriter::new(8);
        want.write_ubits(i32::from_le_bytes(from[4..8].try_into().unwrap()) as u32, 13);
        want.write_ubits(if force { 2 } else { 1 }, 2);
        assert_eq!(ours, want.finish());
        return;
    }
    let line = format!("ENC N {tb} {} {} {baseline} {} {to_hex}", force as i32, delta as i32, hex(&from));
    let (obits, obytes, _) = parse_enc(&sse.cmd(&line));
    assert_eq!((bits, &ours), (obits, &obytes), "ENC N: bits and bytes differ (unset {:?} {:?} {:?})\n{line}", u.entity, u.player, u.custom);
    d.cases += 1;
    if bits == 0 {
        return;
    }
    // Decode: the number is read by the caller in the engine.
    let number = i32::from_le_bytes(to[4..8].try_into().unwrap());
    let (body, nbits) = skip_bits(&ours, bits, 13);
    // A static delta with an offset indexes the client's static list, which the oracle does not
    // have: not decoded. A negative offset names an instanced baseline; there are none, so the
    // engine keeps `from`.
    if delta == DeltaType::Static && baseline != 0 {
        return;
    }
    let mut state = Vec::new();
    let mut r = BitReader::with_bits(&body, nbits);
    let mut resolve = |off: i32| (off > 0).then(|| ring_state(off));
    let (upd, alive) = codec::read_entity(&mut r, t, &from, &mut state, number, delta, tb, codec::MAX_EDICTS, &mut resolve).unwrap();
    assert_eq!(r.pos(), nbits);
    let line = format!("DEC N {tb} {number} {} {} {nbits} {}", delta as i32, hex(&from), hex(&body));
    let (oused, oalive, ostate) = parse_dec(&cl.cmd(&line));
    assert_eq!((r.pos() as i64, alive as i32, hex(&state)), (oused, oalive, hex(&ostate)), "DEC N differs\n{line}");
    // The update read back writes the same bits.
    let mut w2 = BitWriter::new(1 << 16);
    codec::write_entity_update(&mut w2, t, number, &upd);
    assert_eq!(w2.pos(), bits);
    assert_eq!(&w2.finish()[..bits / 8], &ours[..bits / 8]);
}

fn rust_tables(lst: &Path) -> Tables {
    Tables::from_delta_lst(&std::fs::read(lst).unwrap()).unwrap()
}

/// Checks the server's `svc_deltatable` messages against the oracle's, and builds the client
/// oracle's tables from them (`PARSETABLES` runs `Delta_Shutdown` first, which also drops the
/// registered encoders, so the client is a separate process).
fn check_tables(lst: &Path, sse: &mut Oracle, cl: &mut Oracle) -> Tables {
    sse.init(lst);
    let t = rust_tables(lst);
    let mut w = BitWriter::new(1 << 16);
    t.write_description(&mut w);
    let bits = w.pos();
    let ours = w.finish();
    let o = sse.cmd("TABLES");
    let p: Vec<&str> = o.split(' ').collect();
    assert_eq!(p[0], "BITS");
    assert_eq!(bits, p[1].parse::<usize>().unwrap(), "svc_deltatable bit count");
    assert_eq!(hex(&ours), p[2], "svc_deltatable bytes");

    // The client side: read the messages back into ClientTables and compare with the server's.
    let mut r = BitReader::with_bits(&ours, bits);
    let mut ct = ClientTables::default();
    while r.bits_left() >= 8 {
        assert_eq!(r.byte().unwrap(), SVC_DELTATABLE);
        let at = r.pos();
        let f = read_table_field(&mut r).unwrap();
        let mut w2 = BitWriter::new(64);
        write_wire_field(&mut w2, &f);
        assert_eq!(w2.pos(), r.pos() - at, "wire field length");
        ct.apply(&f);
    }
    ct.init_client();
    for id in TableId::ALL {
        assert_eq!(ct.tables[id].fields, t[id].fields, "{id:?} client table");
    }
    cl.init(lst);
    assert_eq!(cl.cmd(&format!("PARSETABLES {bits} {}", hex(&ours))), format!("OK {bits}"));
    t
}

fn run(lst: &Path, cases: usize, seed: u64) {
    let Some(mut sse) = Oracle::start("sse2") else { return };
    let Some(mut cl) = Oracle::start("sse2") else { return };
    let mut x87 = Oracle::start("x87");
    let t = check_tables(lst, &mut sse, &mut cl);
    if let Some(x) = x87.as_mut() {
        x.init(lst);
    }
    let mut rng = Rng(seed);
    let mut d = Diag::default();
    for _ in 0..cases {
        let k = ['U', 'E', 'M', 'C', 'W'][rng.below(5) as usize];
        run_struct_case(&mut rng, &t, &mut sse, &mut cl, &mut x87, k, &mut d);
    }
    // Entities, with a ring of earlier states for positive baseline offsets.
    let mut u = UnsetList::default();
    let ring: Vec<Vec<u8>> = (0..RING_COUNT).map(|_| entity_states(&mut rng, &t, DeltaType::Entity).1).collect();
    let line = format!("RING {RING_NEXT} {RING_COUNT} {}", ring.iter().map(|s| hex(s)).collect::<Vec<_>>().join(" "));
    assert_eq!(cl.cmd(&line), "OK");
    for i in 0..cases {
        if i % 50 == 0 {
            set_unset(&mut sse, &mut x87, &mut u, &mut rng);
        }
        run_entity_case(&mut rng, &t, &mut sse, &mut cl, &mut u, &ring, &mut d);
    }
    // Delta_TestBaseline with the same encoders.
    for _ in 0..cases / 4 {
        let player = rng.chance(50);
        let (from, to) = entity_states(&mut rng, &t, if player { DeltaType::Player } else { DeltaType::Entity });
        let ours = codec::test_baseline(&t, &mut u, &from, &to, player, 1.0).unwrap();
        let o = sse.cmd(&format!("TESTBL {} 1.0 {} {}", player as i32, hex(&from), hex(&to)));
        assert_eq!(o, format!("COUNT {ours}"));
    }
    eprintln!("{}: {} cases match the SSE2 oracle; x87 differs in {} encodes, {} decodes", lst.display(), d.cases, d.x87_enc, d.x87_dec);
}

#[test]
fn oracle_sizes_match_layouts() {
    let Some(mut o) = Oracle::start("sse2") else { return };
    let ids = [StructId::UserCmd, StructId::Event, StructId::MoveVars, StructId::ClientData, StructId::WeaponData, StructId::EntityState];
    let want = format!("SIZES {}", ids.map(|i| layout(i).size.to_string()).join(" "));
    assert_eq!(o.cmd("SIZES"), want);
}

#[test]
fn oracle_differential_synthetic() {
    run(&fixture(), 4000, 0x5eed_0001);
}

/// ReGameDLL's `Player_Encode` unsets the local player's origin with the indices `Entity_Encode`
/// found in the entity table. That is harmless only if both tables have `origin` at the same
/// positions; checked here on the server's real tables (no oracle needed).
#[test]
fn real_delta_lst_has_origin_at_the_same_indices_in_both_entity_tables() {
    let Some(p) = real_delta_lst() else { return skipped("no real delta.lst") };
    let t = rust_tables(&p);
    let idx = |id: TableId| ["origin[0]", "origin[1]", "origin[2]"].map(|n| t[id].find(n));
    eprintln!("origin indices: entity {:?}, player {:?}", idx(TableId::EntityState), idx(TableId::EntityStatePlayer));
    assert_eq!(idx(TableId::EntityState), idx(TableId::EntityStatePlayer));
    assert!(idx(TableId::EntityState).iter().all(Option::is_some));
}

#[test]
fn oracle_differential_real_delta_lst() {
    match real_delta_lst() {
        Some(p) => run(&p, 4000, 0x5eed_0002),
        None => skipped("no real delta.lst (CSRS_DELTA_LST or /data/delta.lst)"),
    }
}
