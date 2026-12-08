// SPDX-License-Identifier: GPL-3.0-or-later
// The wasm side of math-parity, built with Emscripten (build.sh) and run under Node.
// Same digest, generator and output format as src/digest.rs, src/bin/exhaust.rs and sample2.rs.
//   node exhaust.js one <out-dir> <env> <chunk-lo> <chunk-hi>   all f32 inputs of chunks [lo, hi)
//   node exhaust.js two <out-dir> <env> <log2 samples>           atan2f and powf samples
// Implementations: "musl" is Emscripten's own libc (the functions the client's side module
// imports from the engine), "aor" is Arm optimized-routines compiled by emcc with renamed symbols.
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void sincosf(float, float *, float *); /* GNU extension, provided by musl */
float aor_sinf(float), aor_cosf(float), aor_acosf(float), aor_atan2f(float, float), aor_powf(float, float);
void aor_sincosf(float, float *, float *);

static uint32_t bits(float f) { uint32_t u; memcpy(&u, &f, 4); return u; }
static float fl(uint32_t u) { float f; memcpy(&f, &u, 4); return f; }
static uint32_t canon(uint32_t o) { return (o & 0x7fffffffu) > 0x7f800000u ? 0x7fc00000u : o; }
static int isnan_b(uint32_t o) { return (o & 0x7fffffffu) > 0x7f800000u; }

typedef struct { uint32_t h1, h2; } Digest;
static void dpush(Digest *d, uint32_t o) {
  o = canon(o);
  d->h1 = (d->h1 ^ o) * 0x01000193u;
  uint32_t t = d->h2 + o * 0x85ebca77u;
  d->h2 = ((t << 13) | (t >> 19)) * 0x9e3779b1u;
}
typedef struct { uint64_t n, differ, b[5], nan, max; } Cmp;
static uint64_t ulp(uint32_t a, uint32_t b) {
  int64_t x = (a >> 31) ? -(int64_t)(a & 0x7fffffff) : (int64_t)a;
  int64_t y = (b >> 31) ? -(int64_t)(b & 0x7fffffff) : (int64_t)b;
  return (uint64_t)(x > y ? x - y : y - x);
}
static int cpush(Cmp *c, uint32_t a, uint32_t o) {
  c->n++; a = canon(a); o = canon(o);
  if (a == o) return 0;
  c->differ++;
  if (isnan_b(a) || isnan_b(o)) { c->nan++; return 1; }
  uint64_t u = ulp(a, o); if (u > c->max) c->max = u;
  c->b[u == 1 ? 0 : u == 2 ? 1 : u < 16 ? 2 : u < 256 ? 3 : 4]++;
  return 1;
}

#define DIFF_CAP 4096
static const char *F1[5] = {"sinf", "cosf", "sincosf.sin", "sincosf.cos", "acosf"};
static float e1(int f, int imp, float x) {
  float s, c;
  switch (f) {
  case 0: return imp ? sinf(x) : aor_sinf(x);
  case 1: return imp ? cosf(x) : aor_cosf(x);
  case 2: if (imp) sincosf(x, &s, &c); else aor_sincosf(x, &s, &c); return s;
  case 3: if (imp) sincosf(x, &s, &c); else aor_sincosf(x, &s, &c); return c;
  default: return imp ? acosf(x) : aor_acosf(x);
  }
}
static const char *IMPL[2] = {"aor", "musl"};

typedef struct { uint32_t s; } Gen;
static uint32_t gnext(Gen *g) {
  g->s += 0x9e3779b9u; uint32_t z = g->s;
  z = (z ^ (z >> 16)) * 0x85ebca6bu; z = (z ^ (z >> 13)) * 0xc2b2ae35u; return z ^ (z >> 16);
}
static float uni(Gen *g, float lo, float hi) {
  volatile float k = (float)(gnext(g) >> 8) * (1.0f / 16777216.0f);
  volatile float w = hi - lo; volatile float m = k * w; return m + lo;
}
static void pair(Gen *g, uint64_t i, int pow, float *a, float *b) {
  switch (i % 3) {
  case 0: *a = fl(gnext(g)); *b = fl(gnext(g)); break;
  case 1: if (pow) { *a = uni(g, 0, 2); *b = uni(g, -4, 4); } else { *a = uni(g, -1024, 1024); *b = uni(g, -1024, 1024); } break;
  default: if (pow) { *a = uni(g, 0.5f, 1); *b = uni(g, 0, 1); } else { *a = uni(g, -1, 1); *b = uni(g, -1, 1); } break;
  }
}

static void line(FILE *t, const char *env, const char *fn, const char *imp, unsigned c, Digest d, Cmp m) {
  fprintf(t, "%s\t%s\t%s\t%u\t%08x%08x\t%llu\t%llu\t%llu\t%llu\t%llu\t%llu\t%llu\t%llu\t%llu\n", env, fn, imp, c, d.h1, d.h2,
          (unsigned long long)m.n, (unsigned long long)m.differ, (unsigned long long)m.b[0], (unsigned long long)m.b[1],
          (unsigned long long)m.b[2], (unsigned long long)m.b[3], (unsigned long long)m.b[4], (unsigned long long)m.nan,
          (unsigned long long)m.max);
}

int main(int argc, char **argv) {
  if (argc < 5) { fprintf(stderr, "usage: one|two <out> <env> ...\n"); return 2; }
  const char *out = argv[2], *env = argv[3];
  char path[512];
  if (!strcmp(argv[1], "one")) {
    unsigned lo = atoi(argv[4]), hi = atoi(argv[5]);
    snprintf(path, sizeof path, "%s/chunks-%03u.tsv", out, lo);
    FILE *t = fopen(path, "w");
    for (int f = 0; f < 5; f++) {
      snprintf(path, sizeof path, "%s/diff/%s.musl.%03u.bin", out, F1[f], lo);
      FILE *df = fopen(path, "wb");
      for (unsigned c = lo; c < hi; c++) {
        Digest d[2] = {{0x811c9dc5u, 0x12345678u}, {0x811c9dc5u, 0x12345678u}};
        Cmp m[2]; memset(m, 0, sizeof m);
        unsigned nd = 0;
        for (uint32_t k = 0; k < (1u << 24); k++) {
          uint32_t xb = (c << 24) | k; float x = fl(xb);
          uint32_t a = bits(e1(f, 0, x)), o = bits(e1(f, 1, x));
          dpush(&d[0], a); cpush(&m[0], a, a);
          dpush(&d[1], o);
          if (cpush(&m[1], a, o) && nd < DIFF_CAP) { uint32_t r[3] = {xb, a, o}; fwrite(r, 4, 3, df); nd++; }
        }
        for (int i = 0; i < 2; i++) line(t, env, F1[f], IMPL[i], c, d[i], m[i]);
      }
      fclose(df);
    }
    fclose(t);
  } else {
    unsigned lg = atoi(argv[4]), nch = 1u << (lg - 22);
    snprintf(path, sizeof path, "%s/sample2.tsv", out);
    FILE *t = fopen(path, "w");
    const char *F2[2] = {"atan2f", "powf"};
    for (int f = 0; f < 2; f++) {
      snprintf(path, sizeof path, "%s/diff/%s.musl.bin", out, F2[f]);
      FILE *df = fopen(path, "wb");
      for (unsigned c = 0; c < nch; c++) {
        Gen g = {0x5eed0000u + (unsigned)f * 4096u + c};
        Digest d[2] = {{0x811c9dc5u, 0x12345678u}, {0x811c9dc5u, 0x12345678u}};
        Cmp m[2]; memset(m, 0, sizeof m);
        unsigned nd = 0;
        for (uint64_t k = 0; k < (1u << 22); k++) {
          float x, y; pair(&g, k, f == 1, &x, &y);
          uint32_t a = bits(f ? aor_powf(x, y) : aor_atan2f(x, y));
          uint32_t o = bits(f ? powf(x, y) : atan2f(x, y));
          dpush(&d[0], a); cpush(&m[0], a, a); dpush(&d[1], o);
          if (cpush(&m[1], a, o) && nd < DIFF_CAP) { uint32_t r[4] = {bits(x), bits(y), a, o}; fwrite(r, 4, 4, df); nd++; }
        }
        for (int i = 0; i < 2; i++) line(t, env, F2[f], IMPL[i], c, d[i], m[i]);
      }
      fclose(df);
    }
    fclose(t);
  }
  return 0;
}
