// SPDX-License-Identifier: GPL-3.0-or-later
//! The floating-point environment of the calling thread: the x87 control word and the SSE MXCSR
//! register. The spy records both around the movement calls, and the replay tool records its own, so
//! a comparison between reference builds can show that both ran with the same rounding, precision
//! and denormal settings (`docs/float-determinism.md`).

/// (x87 control word, MXCSR) of the calling thread.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub fn read() -> (u16, u32) {
    let mut cw: u16 = 0;
    let mut mx: u32 = 0;
    // SAFETY: both instructions only store a register to the given, valid location.
    unsafe {
        core::arch::asm!("fnstcw [{0}]", in(reg) &mut cw, options(nostack, preserves_flags));
        core::arch::asm!("stmxcsr [{0}]", in(reg) &mut mx, options(nostack, preserves_flags));
    }
    (cw, mx)
}

/// WebAssembly has no floating-point environment: every operation rounds to nearest, with no
/// flush-to-zero and no precision control. Reported as (0, 0), which no x87 control word can be
/// (bit 6 always reads as 1).
#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
pub fn read() -> (u16, u32) {
    (0, 0)
}

/// What the two registers mean for floating-point results.
pub fn describe(cw: u16, mxcsr: u32) -> String {
    if cw == 0 && mxcsr == 0 {
        return "none (WebAssembly: IEEE 754 round to nearest, no flush-to-zero, no precision control)".to_string();
    }
    let pc = match (cw >> 8) & 3 {
        0 => "single (24-bit)",
        2 => "double (53-bit)",
        3 => "extended (64-bit)",
        _ => "reserved",
    };
    let rc = |r: u32| match r & 3 {
        0 => "nearest",
        1 => "down",
        2 => "up",
        _ => "toward zero",
    };
    format!(
        "x87_cw=0x{cw:04x} (precision {pc}, rounding {}, exception masks 0x{:02x}) mxcsr=0x{mxcsr:08x} (rounding {}, flush-to-zero {}, denormals-are-zero {}, exception masks 0x{:02x})",
        rc(u32::from(cw) >> 10),
        cw & 0x3f,
        rc(mxcsr >> 13),
        if mxcsr & (1 << 15) != 0 { "on" } else { "off" },
        if mxcsr & (1 << 6) != 0 { "on" } else { "off" },
        (mxcsr >> 7) & 0x3f
    )
}

/// The defaults of a Linux i386 or x86-64 process: x87 extended precision, round to nearest, all
/// exceptions masked; MXCSR round to nearest, no flush-to-zero, no denormals-are-zero, all masked.
/// MXCSR's sticky exception flags (bits 0-5) are ignored.
pub fn is_default(cw: u16, mxcsr: u32) -> bool {
    cw & 0x0f3f == 0x033f && mxcsr & !0x3f == 0x1f80
}
