# Dependencies

Licenses read from each crate's `Cargo.toml` in the local registry cache on 2026-11-28 (`flate2` and its crates added for A0.3, same day). The repo is GPL-3.0-or-later; every entry
below is compatible with it. [verified]

| Crate | Version | License | Used by | Direct? |
|---|---|---|---|---|
| `serde` (+ `serde_core`, `serde_derive`) | 1.0.229 | MIT OR Apache-2.0 | csrs-assets | yes |
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | csrs-assets; csrs-spy; csrs-gamedll (dev-dependency: `tests/map_load.rs` reads the C call log) | yes |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | csrs-assets | yes |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | csrs-assets (`plan-upload` gzip) | yes |
| `miniz_oxide`, `crc32fast` | 0.9.1, 1.5.6 | MIT OR Zlib OR Apache-2.0, MIT OR Apache-2.0 | via `flate2` (pure-Rust backend; the optional `zlib-rs` backend is in `Cargo.lock` but not built, `cargo tree -i zlib-rs` is empty) | no |
| `adler2`, `simd-adler32` | 2.0.1, 0.3.10 | 0BSD OR MIT OR Apache-2.0, MIT | via `miniz_oxide` | no |
| `block-buffer`, `crypto-common`, `digest`, `cpufeatures`, `cfg-if`, `typenum`, `libc` | various | MIT OR Apache-2.0 | via `sha2` | no |
| `generic-array` | 0.14.7 | MIT | via `sha2` | no |
| `version_check` | 0.9.5 | MIT/Apache-2.0 | build of `generic-array` | no |
| `itoa`, `zmij` | 1.0.19, 1.0.23 | MIT OR Apache-2.0, MIT | via `serde_json` | no |
| `memchr` | 2.8.3 | Unlicense OR MIT | via `serde_json` | no |
| `proc-macro2`, `quote`, `syn` | 1.0.107, 1.0.47, 3.0.10 | MIT OR Apache-2.0 | `serde_derive` (build time) | no |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | via `proc-macro2` (build time) | no |

LGPL crates (`xash3d-protocol`, `dem`, `xash3d-sdk`) are references, not dependencies (`BUILD-PLAN.md` section 8, decision D1).

`goldsrc-rs` 2.0.0 (MIT) was evaluated for A0.2 and not adopted. It is used only by `experiments/goldsrc-rs-eval` (`docs/a0-results.md`).
