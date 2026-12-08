// SPDX-License-Identifier: GPL-3.0-or-later
// Builds Arm optimized-routines' scalar float functions (checkout in $AOR_DIR, default
// ../../target/ext/aor, fetched by fetch-aor.sh) into libaor.a with gcc, then renames the six
// public symbols to aor_* with objcopy, so they do not clash with glibc's. No cc crate (offline).
// Flags: as in a plain IEEE build: -O2, no contraction, no fast math, no builtins; on i686 SSE2
// arithmetic, as glibc's own i686 SSE2 variants (sysdeps/i386/i686/fpu/multiarch/Makefile).
use std::{env, path::PathBuf, process::Command};

fn run(c: &mut Command) {
    let st = c.status().unwrap_or_else(|e| panic!("{c:?}: {e}"));
    assert!(st.success(), "{c:?} failed");
}

fn main() {
    let target = env::var("TARGET").unwrap();
    if target.starts_with("wasm32") {
        return; // the wasm side builds Arm's C with emcc (wasm/build.sh)
    }
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let aor = env::var("AOR_DIR").map(PathBuf::from).unwrap_or(root.join("../../target/ext/aor"));
    let m = aor.join("math");
    let s = m.join("scalar");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let files = ["ha/sinf.c", "ha/cosf.c", "ha/sincosf.c", "sincosf_data.c", "ha/powf.c", "ha/powf_log2_data.c",
        "ha/exp2f_data.c", "pa/acosf.c", "pa/asinf_data.c", "pa/atan2f.c", "pa/atanf_data.c", "math_errf.c"];
    let mut arch: Vec<&str> = vec![];
    let (ld_emul, i686) = if target.starts_with("i686") { ("elf_i386", true) } else { ("elf_x86_64", false) };
    if i686 {
        arch = vec!["-m32", "-msse2", "-mfpmath=sse"];
    }
    let mut objs = vec![];
    for f in files {
        let o = out.join(f.replace('/', "_").replace(".c", ".o"));
        run(Command::new("gcc").args(["-std=c99", "-O2", "-ffp-contract=off", "-fno-fast-math", "-fno-builtin", "-fPIC",
            "-DWANT_EXPERIMENTAL_MATH=1"]).args(&arch)
            .arg(format!("-I{}", m.display())).arg(format!("-I{}", m.join("include").display()))
            .arg(format!("-I{}", s.display())).arg("-c").arg(s.join(f)).arg("-o").arg(&o));
        println!("cargo:rerun-if-changed={}", s.join(f).display());
        objs.push(o);
    }
    let all = out.join("aor_all.o");
    run(Command::new("ld").args(["-m", ld_emul, "-r", "-o"]).arg(&all).args(&objs));
    let mut oc = Command::new("objcopy");
    for n in ["sinf", "cosf", "sincosf", "powf", "acosf", "atan2f"] {
        oc.arg(format!("--redefine-sym={n}=aor_{n}"));
    }
    oc.args(["-L", "__ieee754_powf", "-L", "__powf_finite"]).arg(&all);
    run(&mut oc);
    let lib = out.join("libaor.a");
    let _ = std::fs::remove_file(&lib);
    run(Command::new("ar").arg("crs").arg(&lib).arg(&all));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=aor");
    println!("cargo:rustc-link-lib=m");
    println!("cargo:rerun-if-env-changed=AOR_DIR");
}
