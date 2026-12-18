# Exhaustive digests: one-argument functions, all 2^32 inputs (analyze digests, 2026-12-07)

Environments: e1-i686 and e2-x86_64 in the server image (glibc 2.36-9+deb12u14), e3-wasm Emscripten 4.0.23, e4-deployed the deployed xash.wasm (sha256 92c10274...), e5-rustwasm wasm32-unknown-unknown. Implementations: aor (Arm optimized-routines 414526d7, built here), glibc, rlibm (libm crate 0.2.16), port (src/port.rs), dbl (glibc double function rounded to float; tiebreaker), musl (Emscripten's libc), deployed. Comparison columns are against the same environment's aor build; '-' where no anchor exists (e4, e5: digests only).

### `acosf`

| class | chunks | members (environment implementation) |
|---|---:|---|
| A | 256 | e1-i686 aor, e2-x86_64 aor, e3-wasm aor |
| B | 256 | e1-i686 dbl, e1-i686 glibc |
| C | 256 | e1-i686 rlibm, e2-x86_64 rlibm, e3-wasm musl, e4-deployed deployed, e5-rustwasm rlibm |
| D | 256 | e2-x86_64 dbl |
| E | 256 | e2-x86_64 glibc |

class B vs A: 229 of 256 chunks identical

class C vs A: 128 of 256 chunks identical

class D vs A: 229 of 256 chunks identical

class E vs A: 229 of 256 chunks identical

| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| e1-i686 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 dbl | 4294967296 | 162362544 | 162362544 | 0 | 0 | 0 | 0 | 0 | 1 |
| e1-i686 glibc | 4294967296 | 162362544 | 162362544 | 0 | 0 | 0 | 0 | 0 | 1 |
| e1-i686 rlibm | 4294967296 | 1856733095 | 1856733095 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 dbl | 4294967296 | 162362546 | 162362546 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 glibc | 4294967296 | 162345012 | 162345012 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 rlibm | 4294967296 | 1856733095 | 1856733095 | 0 | 0 | 0 | 0 | 0 | 1 |
| e3-wasm aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e3-wasm musl | 4294967296 | 1856733095 | 1856733095 | 0 | 0 | 0 | 0 | 0 | 1 |

### `cosf`

| class | chunks | members (environment implementation) |
|---|---:|---|
| A | 256 | e1-i686 aor, e1-i686 glibc, e1-i686 port, e2-x86_64 aor, e2-x86_64 port, e3-wasm aor, e5-rustwasm port |
| B | 256 | e1-i686 dbl, e2-x86_64 dbl |
| C | 256 | e1-i686 rlibm, e2-x86_64 rlibm, e3-wasm musl, e4-deployed deployed, e5-rustwasm rlibm |
| D | 256 | e2-x86_64 glibc |

class B vs A: 116 of 256 chunks identical

class C vs A: 126 of 256 chunks identical

class D vs A: 252 of 256 chunks identical

| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| e1-i686 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 dbl | 4294967296 | 28209648 | 28209648 | 0 | 0 | 0 | 0 | 0 | 1 |
| e1-i686 glibc | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 rlibm | 4294967296 | 27587082 | 27587082 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 dbl | 4294967296 | 28209648 | 28209648 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 glibc | 4294967296 | 22 | 22 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 rlibm | 4294967296 | 27587082 | 27587082 | 0 | 0 | 0 | 0 | 0 | 1 |
| e3-wasm aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e3-wasm musl | 4294967296 | 27587082 | 27587082 | 0 | 0 | 0 | 0 | 0 | 1 |

### `sincosf.cos`

| class | chunks | members (environment implementation) |
|---|---:|---|
| A | 256 | e1-i686 aor, e1-i686 glibc, e1-i686 port, e2-x86_64 aor, e2-x86_64 port, e3-wasm aor, e5-rustwasm port |
| B | 256 | e1-i686 dbl, e2-x86_64 dbl |
| C | 256 | e1-i686 rlibm, e2-x86_64 rlibm, e3-wasm musl, e4-deployed deployed, e5-rustwasm rlibm |
| D | 256 | e2-x86_64 glibc |

class B vs A: 116 of 256 chunks identical

class C vs A: 126 of 256 chunks identical

class D vs A: 252 of 256 chunks identical

| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| e1-i686 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 dbl | 4294967296 | 28209648 | 28209648 | 0 | 0 | 0 | 0 | 0 | 1 |
| e1-i686 glibc | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 rlibm | 4294967296 | 27587082 | 27587082 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 dbl | 4294967296 | 28209648 | 28209648 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 glibc | 4294967296 | 22 | 22 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 rlibm | 4294967296 | 27587082 | 27587082 | 0 | 0 | 0 | 0 | 0 | 1 |
| e3-wasm aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e3-wasm musl | 4294967296 | 27587082 | 27587082 | 0 | 0 | 0 | 0 | 0 | 1 |

### `sincosf.sin`

| class | chunks | members (environment implementation) |
|---|---:|---|
| A | 256 | e1-i686 aor, e1-i686 glibc, e1-i686 port, e2-x86_64 aor, e2-x86_64 port, e3-wasm aor, e5-rustwasm port |
| B | 256 | e1-i686 dbl, e2-x86_64 dbl |
| C | 256 | e1-i686 rlibm, e2-x86_64 rlibm, e3-wasm musl, e4-deployed deployed, e5-rustwasm rlibm |
| D | 256 | e2-x86_64 glibc |

class B vs A: 114 of 256 chunks identical

class C vs A: 114 of 256 chunks identical

class D vs A: 254 of 256 chunks identical

| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| e1-i686 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 dbl | 4294967296 | 29362802 | 29362802 | 0 | 0 | 0 | 0 | 0 | 1 |
| e1-i686 glibc | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 rlibm | 4294967296 | 28763206 | 28763206 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 dbl | 4294967296 | 29362802 | 29362802 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 glibc | 4294967296 | 12 | 12 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 rlibm | 4294967296 | 28763206 | 28763206 | 0 | 0 | 0 | 0 | 0 | 1 |
| e3-wasm aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e3-wasm musl | 4294967296 | 28763206 | 28763206 | 0 | 0 | 0 | 0 | 0 | 1 |

### `sinf`

| class | chunks | members (environment implementation) |
|---|---:|---|
| A | 256 | e1-i686 aor, e1-i686 glibc, e1-i686 port, e2-x86_64 aor, e2-x86_64 port, e3-wasm aor, e5-rustwasm port |
| B | 256 | e1-i686 dbl, e2-x86_64 dbl |
| C | 256 | e1-i686 rlibm, e2-x86_64 rlibm, e3-wasm musl, e4-deployed deployed, e5-rustwasm rlibm |
| D | 256 | e2-x86_64 glibc |

class B vs A: 114 of 256 chunks identical

class C vs A: 114 of 256 chunks identical

class D vs A: 254 of 256 chunks identical

| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| e1-i686 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 dbl | 4294967296 | 29362802 | 29362802 | 0 | 0 | 0 | 0 | 0 | 1 |
| e1-i686 glibc | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 rlibm | 4294967296 | 28763206 | 28763206 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 dbl | 4294967296 | 29362802 | 29362802 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 glibc | 4294967296 | 12 | 12 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 port | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 rlibm | 4294967296 | 28763206 | 28763206 | 0 | 0 | 0 | 0 | 0 | 1 |
| e3-wasm aor | 4294967296 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e3-wasm musl | 4294967296 | 28763206 | 28763206 | 0 | 0 | 0 | 0 | 0 | 1 |
