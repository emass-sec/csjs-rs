// SPDX-License-Identifier: GPL-3.0-or-later
//! How many recorded `PM_Move` calls feed `sin`/`cos` an input on which the C library and the
//! `libm` crate disagree? The movement code calls `AngleVectors` (ReGameDLL `pm_shared/pm_math.cpp:12-50`)
//! with the final view angles at `pm_shared.cpp:3146`; each angle is multiplied by 2*pi/360 in double
//! and rounded to float (the SSE2 build's `cvtss2sd`, `mulsd`, `cvtsd2ss`), then passed to `sincosf`.
//! The recorded view vectors cannot be checked directly: the walk, air, water and ladder code zeroes
//! their z and normalises them in place, and the step code reuses `up` as scratch (`:1096-1101`,
//! `:1231`, `:1503-1508`, `:1902`, `:2565`). So this counts inputs, not outputs.
//! A: the angles in the state after the call (those used at :3146 unless a later branch changes them).
//! B: A plus the command's view angles plus the punch angle before the call (an approximation of
//!    the angles `PM_CalcRoll` passes to `AngleVectors` at :2970).
//! Usage: angle-vectors <pmove-v2.bin>...
use csrs_spy::record::pm;
use csrs_spy::stream::{self, Event};

extern "C" {
    fn sinf(x: f32) -> f32;
    fn cosf(x: f32) -> f32;
}

fn f(h: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(h[off..off + 4].try_into().unwrap())
}

fn rad(deg: f32) -> f32 {
    (deg as f64 * (std::f64::consts::PI * 2.0 / 360.0)) as f32
}

/// True when glibc and the libm crate give a different sin or cos for this input.
fn differs(x: f32) -> bool {
    let (gs, gc) = unsafe { (sinf(x), cosf(x)) };
    gs.to_bits() != libm::sinf(x).to_bits() || gc.to_bits() != libm::cosf(x).to_bits()
}

fn main() {
    println!("| Recording | PM_Move calls | A: a differing input | A or B | distinct differing inputs |");
    println!("|---|---:|---:|---:|---:|");
    let (mut ta, mut tab, mut tc) = (0u64, 0u64, 0u64);
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("read stream");
        let (mut calls, mut a_n, mut ab_n) = (0u64, 0u64, 0u64);
        let mut inputs = std::collections::BTreeSet::new();
        for ev in stream::events(&data) {
            let Event::Call(c) = ev else { continue };
            if c.entry != 1 {
                continue; // PM_Init
            }
            calls += 1;
            let h = &c.after.head;
            let a: Vec<f32> = (0..3).map(|i| rad(f(h, 68 + 4 * i))).collect();
            let (b0, cmd) = (&c.before.head, &c.before.cmd);
            let b: Vec<f32> = (0..3).map(|i| rad(f(cmd, 4 + 4 * i) + f(b0, 160 + 4 * i))).collect();
            let da: Vec<f32> = a.iter().copied().filter(|&x| differs(x)).collect();
            let db: Vec<f32> = b.iter().copied().filter(|&x| differs(x)).collect();
            a_n += !da.is_empty() as u64;
            ab_n += (!da.is_empty() || !db.is_empty()) as u64;
            inputs.extend(da.iter().chain(db.iter()).map(|x| x.to_bits()));
        }
        let _ = pm::HEAD;
        let name = path.rsplit('/').nth(1).unwrap_or(&path).to_string();
        println!("| {name} | {calls} | {a_n} | {ab_n} | {} |", inputs.len());
        ta += calls;
        tab += ab_n;
        tc += a_n;
    }
    println!("| total | {ta} | {tc} | {tab} | |");
}
