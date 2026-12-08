// SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//! Enforces the crate's rules on its own sources, on every `cargo test` (clippy.toml says the same
//! for clippy, which the build images do not all have): no fused multiply-add and no platform
//! math, whose results differ by target. Native targets only: the scan is the same everywhere, and
//! the wasm test runner has no file access.
#![cfg(not(target_family = "wasm"))]

const BANNED: [&str; 14] = [
    ".mul_add(", ".sin(", ".cos(", ".sin_cos(", ".tan(", ".asin(", ".acos(", ".atan(", ".atan2(", ".powf(", ".powi(",
    ".exp(", ".ln(", "libm::",
];

#[test]
fn sources_use_no_platform_math() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut hits = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for b in BANNED {
                if code.contains(b) {
                    hits.push(format!("{}:{}: {b}", path.display(), n + 1));
                }
            }
        }
    }
    assert!(hits.is_empty(), "banned operations:\n{}", hits.join("\n"));
}
