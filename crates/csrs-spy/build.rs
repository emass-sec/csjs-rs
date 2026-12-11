// SPDX-License-Identifier: GPL-3.0-or-later
//! For the i686 Linux target only:
//! 1. Generates one counting trampoline per `enginefuncs_t` slot (AT&T assembly, included by
//!    `src/ffi.rs`). Each stub adds 1 to its counter and jumps to the engine's function. It does
//!    not touch the arguments or the stack, so it works for every signature, variadic ones too.
//!    Addressing is PC-relative (call/pop), so the library needs no text relocations.
//!    Also generated: the console stubs of format v2 and the call log's logging trampolines and
//!    `pfnAlertMessage` stub (see the comments below).
//! 2. Builds an empty placeholder named `cs_server.so` and links against it, so the spy gets a
//!    `DT_NEEDED` entry for the real ReGameDLL, found at run time through the rpath
//!    (`CSRS_SPY_GAMEDLL_DIR`, default `/csjs`, where the server image keeps it). The engine resolves
//!    entity class names with `dlsym` on the game library's handle (`sv_game.c:1064`); with the
//!    dependency, those lookups reach ReGameDLL's exports. No game binary is copied or needed to build.
use std::{env, fmt::Write as _, fs, path::PathBuf, process::Command};

const SLOTS: usize = 159;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CSRS_SPY_GAMEDLL_DIR");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if arch != "x86" || os != "linux" {
        return;
    }

    let mut asm = String::new();
    asm.push_str("    .text\n");
    for i in 0..SLOTS {
        let off = i * 4;
        write!(
            asm,
            "    .p2align 4\ncsrs_spy_tramp_{i}:\n    call 1f\n1:  popl %eax\n    lock incl (csrs_spy_counts - 1b + {off})(%eax)\n    jmp *(csrs_spy_orig - 1b + {off})(%eax)\n"
        )
        .unwrap();
    }
    asm.push_str("    .section .data.rel.ro,\"aw\"\n    .p2align 2\n    .globl csrs_spy_tramps\n    .hidden csrs_spy_tramps\ncsrs_spy_tramps:\n");
    for i in 0..SLOTS {
        writeln!(asm, "    .long csrs_spy_tramp_{i}").unwrap();
    }
    for name in ["csrs_spy_counts", "csrs_spy_orig"] {
        write!(asm, "    .bss\n    .p2align 2\n    .globl {name}\n    .hidden {name}\n{name}:\n    .zero {}\n", SLOTS * 4).unwrap();
    }
    // Console stubs for the variadic playermove_t callbacks Con_NPrintf, Con_DPrintf, Con_Printf (format
    // v2 ids 4-6). Rust cannot define a C-variadic function, so each stub calls the recorder with
    // (id, format string) on a 16-byte aligned stack, through a pointer slot (no PLT, no GOT), then
    // restores the frame and jumps to the engine's function with the caller's stack untouched.
    // Argument offsets from %ebp: 8 = first argument, 12 = second (Con_NPrintf's format).
    asm.push_str("    .text\n");
    for (i, (id, fmt_off)) in [(4u32, 12u32), (5, 8), (6, 8)].iter().enumerate() {
        let off = i * 4;
        write!(
            asm,
            "    .p2align 4\n    .globl csrs_spy_con_{i}\n    .hidden csrs_spy_con_{i}\ncsrs_spy_con_{i}:\n    pushl %ebp\n    movl %esp, %ebp\n    andl $-16, %esp\n    subl $8, %esp\n    pushl {fmt_off}(%ebp)\n    pushl ${id}\n    call 2f\n2:  popl %eax\n    call *(csrs_spy_con_hook - 2b)(%eax)\n    movl %ebp, %esp\n    popl %ebp\n    call 3f\n3:  popl %eax\n    jmp *(csrs_spy_con_orig - 3b + {off})(%eax)\n"
        )
        .unwrap();
    }
    asm.push_str("    .bss\n    .p2align 2\n    .globl csrs_spy_con_hook\n    .hidden csrs_spy_con_hook\ncsrs_spy_con_hook:\n    .zero 4\n    .globl csrs_spy_con_orig\n    .hidden csrs_spy_con_orig\ncsrs_spy_con_orig:\n    .zero 12\n");
    // Call log (S4 task 2b, src/ffi_calllog.rs), installed only when it is on:
    // - one logging trampoline per slot, for the slots without a typed hook: it counts like the counting
    //   trampoline, calls the hook with the slot number on a 16-byte aligned stack, restores the frame and
    //   jumps to the engine's function with the caller's stack untouched (so every signature works);
    // - pfnAlertMessage (slot 61, variadic): the hook gets (type, format, pointer to the first variadic
    //   argument), which is an i386 `va_list`, so it can format the text with vsnprintf.
    asm.push_str("    .text\n");
    for i in 0..SLOTS {
        let off = i * 4;
        write!(
            asm,
            "    .p2align 4\ncsrs_spy_ltramp_{i}:\n    call 1f\n1:  popl %eax\n    lock incl (csrs_spy_counts - 1b + {off})(%eax)\n    pushl %ebp\n    movl %esp, %ebp\n    andl $-16, %esp\n    subl $12, %esp\n    pushl ${i}\n    call *(csrs_spy_untyped_hook - 1b)(%eax)\n    movl %ebp, %esp\n    popl %ebp\n    call 2f\n2:  popl %eax\n    jmp *(csrs_spy_orig - 2b + {off})(%eax)\n"
        )
        .unwrap();
    }
    let alert = 61 * 4;
    write!(
        asm,
        "    .p2align 4\n    .globl csrs_spy_alert\n    .hidden csrs_spy_alert\ncsrs_spy_alert:\n    call 1f\n1:  popl %eax\n    lock incl (csrs_spy_counts - 1b + {alert})(%eax)\n    pushl %ebp\n    movl %esp, %ebp\n    andl $-16, %esp\n    subl $4, %esp\n    leal 16(%ebp), %ecx\n    pushl %ecx\n    pushl 12(%ebp)\n    pushl 8(%ebp)\n    call *(csrs_spy_alert_hook - 1b)(%eax)\n    movl %ebp, %esp\n    popl %ebp\n    call 2f\n2:  popl %eax\n    jmp *(csrs_spy_orig - 2b + {alert})(%eax)\n"
    )
    .unwrap();
    asm.push_str("    .section .data.rel.ro,\"aw\"\n    .p2align 2\n    .globl csrs_spy_ltramps\n    .hidden csrs_spy_ltramps\ncsrs_spy_ltramps:\n");
    for i in 0..SLOTS {
        writeln!(asm, "    .long csrs_spy_ltramp_{i}").unwrap();
    }
    for name in ["csrs_spy_untyped_hook", "csrs_spy_alert_hook"] {
        write!(asm, "    .bss\n    .p2align 2\n    .globl {name}\n    .hidden {name}\n{name}:\n    .zero 4\n").unwrap();
    }
    fs::write(out.join("tramps.s"), asm).unwrap();

    // Empty placeholder: only its file name matters (no SONAME, so DT_NEEDED = "cs_server.so").
    let status = Command::new("cc")
        .args(["-m32", "-shared", "-nostdlib", "-x", "c", "/dev/null", "-o"])
        .arg(out.join("cs_server.so"))
        .status()
        .expect("cc (gcc-multilib) is needed to build the i686 spy");
    assert!(status.success(), "building the cs_server.so placeholder failed");
    let dir = env::var("CSRS_SPY_GAMEDLL_DIR").unwrap_or_else(|_| "/csjs".into());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-cdylib-link-arg=-Wl,--no-as-needed");
    println!("cargo:rustc-cdylib-link-arg=-l:cs_server.so");
    println!("cargo:rustc-cdylib-link-arg=-Wl,-rpath,{dir}");
}
