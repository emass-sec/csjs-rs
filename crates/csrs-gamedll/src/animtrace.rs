// SPDX-License-Identifier: GPL-3.0-or-later
//! S4-R R8: the players' view and animation state at four calls into the game, written in the spy's call-log line
//! format (`docs/calllog-format.md`) so `e2e/s4r/r8-trace.py` reads the Rust server's trace as it reads the C
//! server's (`csrs-spy`'s `an` fields, `ffi_calllog.rs`): `PlayerPreThink`, `CmdStart` (with the command) and
//! `UpdateClientData` before the call, `PlayerPostThink` after it, and a `frame` line at each `StartFrame`.
//! On only when `CSRS_ANIM_TRACE` names a file (read once). The spy itself cannot stand in on the Rust server: loaded
//! as `csrs-server`'s game library it stopped the server at the first player's join (D38).

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::{Mutex, OnceLock};

use csrs_abi::types::Edict;

struct Trace {
    out: BufWriter<File>,
    frame: u64,
    time: f32,
}

fn trace() -> Option<&'static Mutex<Trace>> {
    static T: OnceLock<Option<Mutex<Trace>>> = OnceLock::new();
    T.get_or_init(|| {
        let path = std::env::var_os("CSRS_ANIM_TRACE")?;
        let out = BufWriter::new(File::create(&path).ok()?);
        Some(Mutex::new(Trace { out, frame: 0, time: 0.0 }))
    })
    .as_ref()
}

/// The spy's `an` object for a player (`anim_state`): origin, angles, view angles, fixangle, sequence, gait
/// sequence, frame, blending[0], health, deadflag.
fn state(e: &Edict) -> String {
    let v = &e.v;
    let v3 = |a: [f32; 3]| format!("[{:?},{:?},{:?}]", a[0], a[1], a[2]);
    format!(
        "{{\"org\":{},\"ang\":{},\"vang\":{},\"fix\":{},\"seq\":{},\"gait\":{},\"frame\":{:?},\"bl0\":{},\"hp\":{:?},\"dead\":{}}}",
        v3(v.origin),
        v3(v.angles),
        v3(v.v_angle),
        v.fixangle,
        v.sequence,
        v.gaitsequence,
        v.frame,
        v.blending[0],
        v.health,
        v.deadflag
    )
}

/// A `frame` line (`StartFrame`), with the game's time.
pub(crate) fn frame(time: f64) {
    if let Some(t) = trace() {
        let mut t = t.lock().unwrap_or_else(|p| p.into_inner());
        let n = t.frame;
        t.frame += 1;
        t.time = time as f32;
        let _ = writeln!(t.out, "{{\"k\":\"frame\",\"n\":{n},\"t\":{:?}}}", time as f32);
        let _ = t.out.flush();
    }
}

/// One call's record: `after` puts the state under `r` (`PlayerPostThink`), else under `a`; `cmd` is the command's
/// 52 bytes (`CmdStart`).
pub(crate) fn call(name: &str, p: *const Edict, tag: (u16, u32), time: f64, after: bool, cmd: Option<&[u8]>) {
    let Some(t) = trace() else { return };
    // SAFETY: a live record of the block, read between calls into C (the caller's call is not running).
    let Some(e) = (unsafe { p.as_ref() }) else { return };
    let mut a = format!("\"e\":\"{}.{}\"", tag.0, tag.1);
    let an = state(e);
    if !after {
        let _ = write!(a, ",\"an\":{an}");
    }
    if let Some(c) = cmd {
        let _ = write!(a, ",\"cmd\":\"{}\"", c.iter().map(|b| format!("{b:02x}")).collect::<String>());
    }
    let r = if after { format!(",\"r\":{{\"an\":{an}}}") } else { String::new() };
    let mut t = t.lock().unwrap_or_else(|p| p.into_inner());
    let _ = writeln!(t.out, "{{\"d\":0,\"k\":\"call\",\"fn\":\"{name}\",\"t\":{:?},\"a\":{{{a}}}{r}}}", time as f32);
}

/// The bones the game set up for entity `edict` (`blend.SetupBones`, as the spy logs them on C): the request and the
/// 3x4 matrices, row by row. Written where a hitbox trace asks for them, with the frame's time.
pub(crate) fn bones(edict: u32, seq: i32, frame: f32, ang: [f32; 3], org: [f32; 3], bl: [u8; 2], m: &[[[f32; 4]; 3]]) {
    let Some(t) = trace() else { return };
    let list = |v: &mut dyn Iterator<Item = f32>| v.map(|x| format!("{x:?}")).collect::<Vec<_>>().join(",");
    let b = list(&mut m.iter().flat_map(|r| r.iter().flatten().copied()));
    let mut t = t.lock().unwrap_or_else(|p| p.into_inner());
    let time = t.time;
    let _ = writeln!(
        t.out,
        "{{\"d\":0,\"k\":\"call\",\"fn\":\"blend.SetupBones\",\"t\":{time:?},\"a\":{{\"e\":{edict},\"seq\":{seq},\"frame\":{frame:?},\"ang\":[{}],\"org\":[{}],\"bl\":[{},{}],\"bones\":[{b}]}}}}",
        list(&mut ang.into_iter()),
        list(&mut org.into_iter()),
        bl[0],
        bl[1]
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_state_is_the_spys_an_object() {
        // SAFETY: an all-zero edict is a valid value of the plain C struct.
        let mut e: csrs_abi::types::Edict = unsafe { core::mem::zeroed() };
        e.v.angles = [0.0, 255.0, 0.0];
        e.v.fixangle = 1;
        e.v.blending[0] = 134;
        let s = super::state(&e);
        assert!(s.starts_with("{\"org\":[0.0,0.0,0.0],\"ang\":[0.0,255.0,0.0],\"vang\":[0.0,0.0,0.0],\"fix\":1,"), "{s}");
        assert!(s.contains("\"bl0\":134,"), "{s}");
    }
}
