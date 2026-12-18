// SPDX-License-Identifier: GPL-3.0-or-later
//! The synthetic game's scenario, the same code on every target: load a map from its bytes, connect one player,
//! run `ticks` frames of the scripted walk, and record a hash per tick (the engine's state hash, the game's own
//! state hash). The native binary prints them; the wasm module hands them to Node (`run.mjs`).

use csrs_engine::{Engine, MemResources, Settings};
use csrs_game::{ClientId, EntityStore, NativeStore, Record};
use csrs_game_synth::{script, Synth};

/// One tick's record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    pub engine: u64,
    pub game: u64,
}

/// The scenario's result: per-tick hashes and a summary line (counts only).
#[derive(Debug)]
pub struct Run {
    pub ticks: Vec<Tick>,
    pub summary: String,
}

pub fn run(map_name: &str, bsp: &[u8], materials: Option<&[u8]>, ticks: u32, seed: i32) -> Result<Run, String> {
    let settings = Settings { max_clients: 1, ..Settings::default() };
    let mut e = Engine::new(NativeStore::new(1365), settings, seed);
    let mut res = MemResources::default();
    if let Some(m) = materials {
        res.files.insert("sound/materials.txt".into(), m.to_vec());
    }
    e.set_resources(Box::new(res));
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, map_name, bsp).map_err(|x| x.to_string())?;
    let c = ClientId(0);
    let p = e.connect(&mut g, c, "walker")?;
    let yaw = e.store().get(usize::from(p.index())).map_or(0.0, |r| r.v_angle()[1]);
    let mut out = Vec::with_capacity(ticks as usize + 1);
    out.push(Tick { engine: e.state_hash(), game: g.hash() });
    for t in 0..ticks {
        e.frame_with(&mut g, &[(c, script::command(t, yaw), t)]);
        out.push(Tick { engine: e.state_hash(), game: g.hash() });
    }
    let s = &g.stats;
    let o = e.store().get(usize::from(p.index())).map_or([0.0; 3], |r| r.origin());
    let summary = format!(
        "entities {} spawned {} removed_in_spawn {} thinks {} touches {} door_moves {} blocked {} freed_notes {} child {}/{} child_violations {} hinge_turns {} move_errors {} stale {} world_errors {} sounds {} player_bits {:08x}{:08x}{:08x}",
        e.slots().iter().filter(|x| !x.free).count(),
        s.spawned,
        s.removed_in_spawn,
        s.thinks,
        s.touches,
        s.door_moves,
        s.blocked,
        s.freed_notes,
        s.child_same_frame,
        s.child_next_frame,
        s.child_order_violations,
        s.hinge_turns,
        s.move_errors,
        s.stale_resolved,
        e.world_errors().len(),
        e.sound_events().len(),
        o[0].to_bits(),
        o[1].to_bits(),
        o[2].to_bits()
    );
    Ok(Run { ticks: out, summary })
}

/// The lines every target prints: one per tick, then the summary.
pub fn lines(r: &Run) -> String {
    let mut s = String::new();
    for (i, t) in r.ticks.iter().enumerate() {
        s.push_str(&format!("{i}\t{:016x}\t{:016x}\n", t.engine, t.game));
    }
    s.push_str(&format!("summary\t{}\n", r.summary));
    s
}

// ---- the wasm module's interface (raw memory, as experiments/world-wasm does) ----

static mut OUT: Vec<u8> = Vec::new();

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = vec![0u8; len];
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}

/// Runs the scenario on de_nuke-like input and leaves the text output in memory; returns its length (0 on error,
/// with the message as the output).
///
/// # Safety
/// `bsp`/`mat` must point to `bsp_len`/`mat_len` readable bytes (from [`alloc`]); `mat_len` 0 means none.
#[no_mangle]
pub unsafe extern "C" fn run_at(bsp: *const u8, bsp_len: usize, mat: *const u8, mat_len: usize, ticks: u32, seed: i32) -> usize {
    let bsp = core::slice::from_raw_parts(bsp, bsp_len);
    let mat = (mat_len > 0).then(|| core::slice::from_raw_parts(mat, mat_len));
    let text = match run("de_nuke", bsp, mat, ticks, seed) {
        Ok(r) => lines(&r),
        Err(e) => format!("error\t{e}\n"),
    };
    let out = &mut *core::ptr::addr_of_mut!(OUT);
    *out = text.into_bytes();
    out.len()
}

/// Where the output of the last [`run_at`] is.
#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    // SAFETY: single-threaded module; read after run_at returned.
    unsafe { (*core::ptr::addr_of!(OUT)).as_ptr() }
}
