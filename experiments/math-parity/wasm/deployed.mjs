// SPDX-License-Identifier: GPL-3.0-or-later
// Calls the math functions that a deployed Emscripten engine module (xash.wasm, built with
// -sMAIN_MODULE=1, so it exports its libc) provides to the client's side module, and digests their
// outputs exactly like src/digest.rs. Nothing of the engine runs: every import is a stub, no
// constructor or main is called; only the exported pure functions are invoked.
//   node deployed.mjs <xash.wasm> <env> one [workers]      all f32 inputs: sinf cosf sincosf.sin sincosf.cos acosf
//   node deployed.mjs <xash.wasm> <env> two <log2 samples> [workers]   atan2f, powf samples
// Prints TSV lines: env func impl chunk digest n (comparison columns are "-": no anchor here).
import fs from 'fs';
import { Worker, isMainThread, parentPort, workerData } from 'worker_threads';

function instantiate(module) {
  const imports = {};
  for (const i of WebAssembly.Module.imports(module)) {
    const ns = (imports[i.module] ??= {});
    if (i.kind === 'function') ns[i.name] = () => 0;
    else if (i.kind === 'global') {
      const mutable = i.module.startsWith('GOT.') || i.name === '__stack_pointer';
      ns[i.name] = new WebAssembly.Global({ value: 'i32', mutable }, 0);
    } else if (i.kind === 'memory') ns[i.name] = new WebAssembly.Memory({ initial: 4096, maximum: 32768 });
    else if (i.kind === 'table') ns[i.name] = new WebAssembly.Table({ initial: 65536, element: 'anyfunc' });
    else if (i.kind === 'tag') ns[i.name] = new WebAssembly.Tag({ parameters: ['i32'] });
  }
  return new WebAssembly.Instance(module, imports).exports;
}

const F1 = ['sinf', 'cosf', 'sincosf.sin', 'sincosf.cos', 'acosf'];
const F2 = ['atan2f', 'powf'];
const cv = new DataView(new ArrayBuffer(4));
const f32 = (u) => { cv.setUint32(0, u, true); return cv.getFloat32(0, true); };
const u32 = (f) => { cv.setFloat32(0, f, true); return cv.getUint32(0, true); };
const canon = (o) => ((o & 0x7fffffff) >>> 0) > 0x7f800000 ? 0x7fc00000 : o;
function Digest() { this.h1 = 0x811c9dc5; this.h2 = 0x12345678; }
Digest.prototype.push = function (o) {
  o = canon(o) >>> 0;
  this.h1 = Math.imul(this.h1 ^ o, 0x01000193) >>> 0;
  const t = (this.h2 + Math.imul(o, 0x85ebca77)) >>> 0;
  this.h2 = Math.imul(((t << 13) | (t >>> 19)) >>> 0, 0x9e3779b1) >>> 0;
};
Digest.prototype.hex = function () { return this.h1.toString(16).padStart(8, '0') + this.h2.toString(16).padStart(8, '0'); };
function Gen(s) { this.s = s >>> 0; }
Gen.prototype.next = function () {
  this.s = (this.s + 0x9e3779b9) >>> 0; let z = this.s;
  z = Math.imul(z ^ (z >>> 16), 0x85ebca6b); z = Math.imul(z ^ (z >>> 13), 0xc2b2ae35); return (z ^ (z >>> 16)) >>> 0;
};
Gen.prototype.uni = function (lo, hi) {
  const k = Math.fround((this.next() >>> 8) * (1 / 16777216)); const w = Math.fround(hi - lo);
  return Math.fround(Math.fround(k * w) + lo);
};
function pair(g, i, pow) {
  switch (i % 3) {
    case 0: { const a = f32(g.next()); return [a, f32(g.next())]; }
    case 1: return pow ? [g.uni(0, 2), g.uni(-4, 4)] : [g.uni(-1024, 1024), g.uni(-1024, 1024)];
    default: return pow ? [g.uni(0.5, 1), g.uni(0, 1)] : [g.uni(-1, 1), g.uni(-1, 1)];
  }
}

function task(ex, mode, f, c, view, sp) {
  const d = new Digest();
  if (mode === 'one') {
    const name = F1[f], base = c * 16777216;
    if (f <= 1 || f === 4) {
      const fn = ex[name];
      for (let k = 0; k < 16777216; k++) d.push(u32(fn(f32(base + k))));
    } else {
      const fn = ex.sincosf, off = f === 2 ? 0 : 1;
      for (let k = 0; k < 16777216; k++) { fn(f32(base + k), sp, sp + 4); d.push(view[(sp >>> 2) + off]); }
    }
    return `${name}\t${c}\t${d.hex()}\t16777216`;
  }
  const g = new Gen(0x5eed0000 + f * 4096 + c), fn = ex[F2[f]];
  for (let k = 0; k < 4194304; k++) { const [a, b] = pair(g, k, f === 1); d.push(u32(fn(a, b))); }
  return `${F2[f]}\t${c}\t${d.hex()}\t4194304`;
}

if (isMainThread) {
  const [, , file, env, mode, a4, a5] = process.argv;
  const module = new WebAssembly.Module(fs.readFileSync(file));
  const ntasks = mode === 'one' ? 5 * 256 : 2 * (1 << (Number(a4) - 22));
  const nw = Number((mode === 'one' ? a4 : a5) ?? 4);
  const counter = new Int32Array(new SharedArrayBuffer(4));
  const lines = [];
  let done = 0;
  for (let w = 0; w < nw; w++) {
    const wk = new Worker(new URL(import.meta.url), { workerData: { module, mode, ntasks, counter, lg: Number(a4) } });
    wk.on('message', (m) => lines.push(m));
    wk.on('exit', () => {
      if (++done < nw) return;
      lines.sort((x, y) => { const [fx, cx] = x.split('\t'), [fy, cy] = y.split('\t'); return fx < fy ? -1 : fx > fy ? 1 : cx - cy; });
      for (const l of lines) { const [fn, c, dg, n] = l.split('\t'); console.log([env, fn, 'deployed', c, dg, n, '-', '-', '-', '-', '-', '-', '-', '-'].join('\t')); }
    });
  }
} else {
  const { module, mode, ntasks, counter, lg } = workerData;
  const ex = instantiate(module);
  const view = new Uint32Array(ex.memory.buffer);
  const sp = ex.memory.buffer.byteLength - 64;
  const perFunc = mode === 'one' ? 256 : 1 << (lg - 22);
  for (;;) {
    const t = Atomics.add(counter, 0, 1);
    if (t >= ntasks) break;
    parentPort.postMessage(task(ex, mode, Math.floor(t / perFunc), t % perFunc, view, sp));
  }
}
