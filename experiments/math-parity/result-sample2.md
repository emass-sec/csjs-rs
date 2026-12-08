# Sampled digests: atan2f, powf, 2^28 pairs each (analyze digests, 2026-12-07)

Same environments and labels as result-digests.md; samples from digest::pair.

### `atan2f`

| class | chunks | members (environment implementation) |
|---|---:|---|
| A | 64 | e1-i686 aor, e2-x86_64 aor, e3-wasm aor |
| B | 64 | e1-i686 dbl, e1-i686 glibc |
| C | 64 | e1-i686 rlibm, e2-x86_64 rlibm, e3-wasm musl, e4-deployed deployed, e5-rustwasm rlibm |
| D | 64 | e2-x86_64 dbl |
| E | 64 | e2-x86_64 glibc |

class B vs A: 0 of 64 chunks identical

class C vs A: 0 of 64 chunks identical

class D vs A: 0 of 64 chunks identical

class E vs A: 0 of 64 chunks identical

| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| e1-i686 aor | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 dbl | 268435456 | 69654259 | 67861957 | 1789414 | 2888 | 0 | 0 | 0 | 3 |
| e1-i686 glibc | 268435456 | 69654259 | 67861957 | 1789414 | 2888 | 0 | 0 | 0 | 3 |
| e1-i686 rlibm | 268435456 | 68519577 | 66567130 | 1926615 | 25832 | 0 | 0 | 0 | 3 |
| e2-x86_64 aor | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 dbl | 268435456 | 69654260 | 67861958 | 1789414 | 2888 | 0 | 0 | 0 | 3 |
| e2-x86_64 glibc | 268435456 | 86450724 | 84498220 | 1926673 | 25831 | 0 | 0 | 0 | 3 |
| e2-x86_64 rlibm | 268435456 | 68519577 | 66567130 | 1926615 | 25832 | 0 | 0 | 0 | 3 |
| e3-wasm aor | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e3-wasm musl | 268435456 | 68519577 | 66567130 | 1926615 | 25832 | 0 | 0 | 0 | 3 |

### `powf`

| class | chunks | members (environment implementation) |
|---|---:|---|
| A | 64 | e1-i686 aor, e1-i686 glibc, e2-x86_64 aor, e2-x86_64 glibc, e3-wasm aor, e3-wasm musl, e4-deployed deployed |
| B | 64 | e1-i686 dbl, e2-x86_64 dbl |
| C | 64 | e1-i686 rlibm, e2-x86_64 rlibm, e5-rustwasm rlibm |

class B vs A: 0 of 64 chunks identical

class C vs A: 0 of 64 chunks identical

| environment implementation | inputs | differ from the environment's Arm build | 1 ULP | 2 | 3-15 | 16-255 | >=256 | NaN vs number | max ULP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| e1-i686 aor | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 dbl | 268435456 | 124813 | 124813 | 0 | 0 | 0 | 0 | 0 | 1 |
| e1-i686 glibc | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e1-i686 rlibm | 268435456 | 15900324 | 15900324 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 aor | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 dbl | 268435456 | 124813 | 124813 | 0 | 0 | 0 | 0 | 0 | 1 |
| e2-x86_64 glibc | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e2-x86_64 rlibm | 268435456 | 15900324 | 15900324 | 0 | 0 | 0 | 0 | 0 | 1 |
| e3-wasm aor | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| e3-wasm musl | 268435456 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
