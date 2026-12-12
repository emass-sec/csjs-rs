// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5b: the movement corpus through the native world. Each recorded `PM_Init` and `PM_Move` call of a
//! format v2 stream runs in `csrs-pmove` (the Rust port, linked in) with its world queries answered by
//! `csrs-world` through `csrs-pmove-world`'s adapter, not from the recording. The result must equal the recorded
//! one bit for bit: the state head, the touch list, and the order of every callback.
//!
//! pm-replay (S2) answered every callback from the recording, so it tested the movement arithmetic alone. Here the
//! map, the entity lists and the movement code are the only inputs: the collision answers are computed. Only the
//! engine's nondeterministic inputs come from the recording (`RandomLong`, `Sys_FloatTime`), and the file the
//! movement code loads (`sound/materials.txt`) comes from the game data, its length checked against the recording.
//!
//!   pm_adapter_replay --bsp <map.bsp> --game <game dir> --stream <pmove-v2.bin> [--examples <n>]
//!
//! Runs on i686 only: the recordings hold the i386 `playermove_t` bytes, which are copied into the struct as they
//! are. Exit 1 on any difference. Prints counts and field names only (no map content).

#[cfg(not(target_arch = "x86"))]
fn main() {
    eprintln!("pm_adapter_replay copies i386 playermove_t bytes: build it for i686-unknown-linux-gnu");
    std::process::exit(2);
}

#[cfg(target_arch = "x86")]
fn main() {
    std::process::exit(imp::main());
}

#[cfg(target_arch = "x86")]
mod imp {
    use core::ffi::CStr;
    use std::path::{Path, PathBuf};

    use csrs_bsp::LoadOptions;
    use csrs_pmove::abi::{MoveVars, PlayerMove};
    use csrs_pmove::{pm_init, pm_move, GameInputs, PmState};
    use csrs_pmove_world::{new_player_move, zero_movevars, Adapter, Callback, ModelToken, MoveEnv, MoveHost};
    use csrs_spy::compare;
    use csrs_spy::pmq::{self, layout as L, Dec};
    use csrs_spy::record::pm;
    use csrs_spy::stream::{self, Event, RecCall};
    use csrs_world::studio::{NoBones, Studio, StudioModel};
    use csrs_world::{Map, PlayerHulls};

    /// The hull sizes the map's clip hulls are measured against (as `world_parity`).
    const CS_HULLS: csrs_bsp::PlayerHulls = csrs_bsp::PlayerHulls {
        mins: [[-16.0, -16.0, -36.0], [-16.0, -16.0, -18.0], [0.0; 3], [-32.0, -32.0, -32.0]],
        maxs: [[16.0, 16.0, 36.0], [16.0, 16.0, 32.0], [0.0; 3], [32.0, 32.0, 32.0]],
    };

    /// The recorded answers of the nondeterministic callbacks, and the order check.
    struct Host<'a> {
        queries: Vec<&'a pmq::Query>,
        cursor: usize,
        current: Option<&'a pmq::Query>,
        problems: Vec<String>,
        game: PathBuf,
        loaded_len: Option<i32>,
    }

    impl<'a> Host<'a> {
        fn answer(&mut self, what: &str) -> Option<&'a pmq::Query> {
            let q = self.current;
            if q.is_none() {
                self.problems.push(format!("{what}: no recorded query to answer from"));
            }
            q
        }
    }

    impl MoveHost for Host<'_> {
        fn on_callback(&mut self, cb: Callback) {
            let q = self.queries.get(self.cursor).copied();
            self.cursor += 1;
            self.current = q;
            match q {
                Some(q) if q.fn_id == cb as u16 => {}
                Some(q) => {
                    let name = |id: u16| pmq::fn_info(id).map_or("?", |f| f.1);
                    self.problems.push(format!("callback {}: recorded {}, called {}", self.cursor - 1, name(q.fn_id), name(cb as u16)));
                    self.current = None;
                }
                None => self.problems.push(format!("callback {}: {:?} after all {} recorded callbacks", self.cursor - 1, cb, self.queries.len())),
            }
        }
        fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
            let Some(q) = self.answer("RandomLong") else { return lo };
            let mut a = Dec(&q.args);
            if (a.i32(), a.i32()) != (Some(lo), Some(hi)) {
                self.problems.push(format!("RandomLong({lo}, {hi}): different arguments recorded"));
            }
            Dec(&q.result).i32().unwrap_or(lo)
        }
        fn sys_float_time(&mut self) -> f64 {
            let Some(q) = self.answer("Sys_FloatTime") else { return 0.0 };
            q.result.get(..8).map_or(0.0, |b| f64::from_le_bytes(b.try_into().unwrap()))
        }
        fn play_sound(&mut self, channel: i32, sample: &CStr, volume: f32, attenuation: f32, flags: i32, pitch: i32) {
            let Some(q) = self.answer("PM_PlaySound") else { return };
            let mut e = pmq::Enc::default();
            e.i32(channel).str(Some(sample.to_bytes())).f32(volume).f32(attenuation).i32(flags).i32(pitch);
            if e.0 != q.args {
                self.problems.push("PM_PlaySound: different arguments recorded".into());
            }
        }
        fn load_file(&mut self, path: &CStr) -> Option<Vec<u8>> {
            let q = self.answer("COM_LoadFile")?;
            let mut d = Dec(&q.result);
            let (_raw, len) = (d.u32(), d.i32());
            self.loaded_len = len;
            let rel = path.to_str().ok()?;
            let bytes = ["cstrike", "valve"].iter().find_map(|dir| read_nocase(&self.game.join(dir), rel))?;
            if Some(bytes.len() as i32) != len {
                self.problems.push(format!("{rel}: {} bytes in the game data, {len:?} recorded", bytes.len()));
            }
            Some(bytes)
        }
    }

    fn read_nocase(dir: &Path, rel: &str) -> Option<Vec<u8>> {
        let mut p = dir.to_path_buf();
        for part in rel.split('/') {
            let want = part.to_ascii_lowercase();
            let found = std::fs::read_dir(&p).ok()?.filter_map(Result::ok).find(|e| e.file_name().to_string_lossy().to_ascii_lowercase() == want)?;
            p = found.path();
        }
        std::fs::read(p).ok()
    }

    fn bytes_of<T>(v: &mut T) -> &mut [u8] {
        // SAFETY: the playermove_t / movevars_t structs are plain C data with no invalid bit patterns for the
        // bytes written here (numbers and, for the physents, pointers that are replaced by tokens before use).
        unsafe { core::slice::from_raw_parts_mut(v as *mut T as *mut u8, core::mem::size_of::<T>()) }
    }

    fn model_token(name: Option<&[u8]>, ty: i32, map_name: &str) -> Option<ModelToken> {
        if ty != 0 {
            return Some(ModelToken::Other(ty));
        }
        let name = name?;
        if let Some(n) = name.strip_prefix(b"*") {
            return std::str::from_utf8(n).ok()?.parse().ok().map(ModelToken::Brush);
        }
        (name == format!("maps/{map_name}.bsp").as_bytes()).then_some(ModelToken::Brush(0))
    }

    /// Writes the recorded state into the struct as pm-replay does, with tokens for the model pointers.
    fn setup(p: &mut PlayerMove, mv: &mut MoveVars, call: &RecCall, map_name: &str) -> Result<(), String> {
        let b = &call.before;
        let raw = bytes_of(p);
        raw[..b.head.len()].copy_from_slice(&b.head);
        for (list, base) in [(0usize, L::PHYSENTS), (1, L::MOVEENTS), (2, L::VISENTS)] {
            for (i, e) in call.ents[list].iter().enumerate() {
                raw[base + i * L::PHYSENT_SIZE..][..e.raw.len()].copy_from_slice(&e.raw);
            }
        }
        raw[pm::CMD..pm::CMD + b.cmd.len()].copy_from_slice(&b.cmd);
        raw[pm::PHYSINFO..pm::PHYSINFO + b.physinfo.len()].copy_from_slice(&b.physinfo);
        raw[pm::PLAYER_MINS..pm::PLAYER_MINS + b.hulls.len()].copy_from_slice(&b.hulls);
        // The recording holds the engine's whole movevars_t (160 bytes); csrs-abi's struct has the leading fields the
        // movement code reads.
        let mvb = bytes_of(mv);
        let n = mvb.len().min(b.movevars.len());
        mvb[..n].copy_from_slice(&b.movevars[..n]);
        p.nummoveent = b.nummoveent;
        p.numvisent = b.numvisent;
        p.numtouch = 0;
        p.runfuncs = b.runfuncs;
        p.movevars = core::ptr::null_mut();
        for (list, arr) in [(0usize, &mut p.physents[..]), (1, &mut p.moveents[..]), (2, &mut p.visents[..])] {
            for (i, e) in call.ents[list].iter().enumerate() {
                let pe = &mut arr[i];
                if !pe.model.is_null() {
                    let t = model_token(e.model_name.as_deref(), e.model_type, map_name).ok_or("a model the map does not have")?;
                    pe.model = t.to_ptr();
                }
                if !pe.studiomodel.is_null() {
                    // Unknown without a session snapshot: model 0 of a placeholder table, flags 0 (as world_parity).
                    pe.studiomodel = ModelToken::Studio(0).to_ptr();
                }
            }
        }
        Ok(())
    }

    #[derive(Default)]
    struct Totals {
        calls: u64,
        exact: u64,
        callbacks: u64,
        by_cb: std::collections::BTreeMap<String, u64>,
        failures: Vec<String>,
    }

    pub fn main() -> i32 {
        let mut args = std::env::args().skip(1);
        let (mut bsp, mut game, mut streams, mut examples) = (None, None, Vec::new(), 10usize);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--bsp" => bsp = args.next().map(PathBuf::from),
                "--game" => game = args.next().map(PathBuf::from),
                "--stream" => streams.push(PathBuf::from(args.next().expect("--stream <file>"))),
                "--examples" => examples = args.next().and_then(|v| v.parse().ok()).expect("--examples <n>"),
                _ => panic!("unknown argument {a}"),
            }
        }
        let bsp = bsp.expect("--bsp <map.bsp>");
        let game = game.expect("--game <dir>");
        let map_name = bsp.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&bsp).expect("read the map");
        let map = Map::new(csrs_bsp::load(&bytes, &LoadOptions { world: true, hulls: CS_HULLS, entities: None }).expect("load the map"));
        let studio = Studio { models: vec![StudioModel { flags: 0, numbones: 0, hitboxes: Vec::new(), sequences: Vec::new() }], ..Studio::default() };
        let mut t = Totals::default();
        let mut st = Box::<PmState>::default();
        let mut p = new_player_move();
        let mut mv = zero_movevars();
        let inputs = GameInputs::default();
        for s in &streams {
            let data = std::fs::read(s).unwrap_or_else(|e| panic!("{}: {e}", s.display()));
            let mut ev = stream::events(&data);
            for e in ev.by_ref() {
                let Event::Call(call) = e else { continue };
                t.calls += 1;
                let mut problems = Vec::new();
                if let Err(e) = setup(&mut p, &mut mv, &call, &map_name) {
                    problems.push(e);
                }
                // The library's hidden stuck state must have evolved like the recording; then resync (as pm-replay).
                if let Some((_, rec)) = call.game_state.iter().find(|g| g.0 == "rgStuckLast") {
                    let mut want = st.stuck_last;
                    let n = core::mem::size_of_val(&want);
                    bytes_of(&mut want).copy_from_slice(&rec[..n]);
                    if want != st.stuck_last {
                        problems.push("hidden state: rgStuckLast differs before the call".into());
                        st.stuck_last = want;
                    }
                }
                let hulls = PlayerHulls { mins: p.player_mins, maxs: p.player_maxs };
                let env = MoveEnv { map: &map, hulls: &hulls, studio: Some(&studio), bones: &NoBones, features: Default::default() };
                let queries: Vec<&pmq::Query> = call.queries.iter().filter(|q| q.depth == 0).collect();
                let mut host = Host { queries, cursor: 0, current: None, problems: Vec::new(), game: game.clone(), loaded_len: None };
                let error = {
                    let mut w = Adapter::new(env, &mut host, &p);
                    if call.entry == 0 {
                        pm_init(&mut p, &mut w, &mut st);
                    } else {
                        pm_move(&mut p, &mv, call.server, &mut w, &mut st, &inputs);
                    }
                    w.error().cloned()
                };
                for q in &host.queries[..host.cursor.min(host.queries.len())] {
                    *t.by_cb.entry(pmq::fn_info(q.fn_id).map_or("?", |f| f.1).to_string()).or_default() += 1;
                }
                t.callbacks += host.cursor as u64;
                if host.cursor < host.queries.len() {
                    problems.push(format!("{} recorded callbacks not made, the first {}", host.queries.len() - host.cursor, pmq::fn_info(host.queries[host.cursor].fn_id).map_or("?", |f| f.1)));
                }
                problems.extend(host.problems);
                if let Some(e) = error {
                    problems.push(format!("refused query: {e:?}"));
                }
                let raw = bytes_of(&mut *p);
                if raw[..pm::HEAD] != call.after.head[..] {
                    for d in compare::diff(&compare::decode_head(&call.after.head), &compare::decode_head(&raw[..pm::HEAD])) {
                        problems.push(format!("state {}: recorded {} | adapter {}", d.name, d.expected.show(), d.actual.show()));
                    }
                }
                let numtouch = p.numtouch;
                if numtouch != call.after.numtouch {
                    problems.push(format!("touch count: recorded {}, adapter {numtouch}", call.after.numtouch));
                } else {
                    let n = numtouch.max(0) as usize * L::PMTRACE_SIZE;
                    if bytes_of(&mut *p)[L::TOUCHINDEX..L::TOUCHINDEX + n] != call.after.touches[..] {
                        problems.push("touch list differs".into());
                    }
                }
                if problems.is_empty() {
                    t.exact += 1;
                } else if t.failures.len() < examples {
                    t.failures.push(format!("{} call {}: {}", s.display(), call.seq, problems.join("; ")));
                }
            }
            if let Some(e) = ev.error {
                t.failures.push(format!("{}: stream error {e}", s.display()));
            }
        }
        println!("map {map_name}: {} calls, {} exact, {} different; {} callbacks made", t.calls, t.exact, t.calls - t.exact, t.callbacks);
        for (k, v) in &t.by_cb {
            println!("  {k}: {v}");
        }
        for f in &t.failures {
            println!("DIFF {f}");
        }
        i32::from(t.exact != t.calls || !t.failures.is_empty())
    }
}
