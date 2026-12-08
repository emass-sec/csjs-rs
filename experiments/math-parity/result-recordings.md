# The recorded inputs (analyze log, 2026-12-07)

Shim log of the SSE2 library replaying sse2full-cov-{basics,ladders,oilrig,shallow-water} with glibc; every implementation evaluated on the logged sincosf inputs in the server image (i686). rlibm equals Emscripten's musl and the deployed engine's exports on all 2^32 inputs (result-digests.md).

calls: sinf 0 cosf 0 sincosf 130050 acosf 0 atan2f 0 powf 0; distinct sincosf inputs 4976
input range [-3.1398978, 6.279654] radians
| implementation | sin differs from glibc | cos differs | inputs with either | max ULP |
|---|---:|---:|---:|---:|
| aor | 0 | 0 | 0 | 0 |
| rlibm | 55 | 66 | 121 | 1 |
| port | 0 | 0 | 0 | 0 |
| dbl | 59 | 68 | 127 | 1 |
