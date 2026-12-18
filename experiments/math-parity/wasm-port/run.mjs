// SPDX-License-Identifier: GPL-3.0-or-later
// Runs math-parity-wasm's digests under Node with worker threads.
//   node run.mjs <module.wasm> <env> one [workers]   |   node run.mjs <module.wasm> <env> two <log2> [workers]
// TSV lines as deployed.mjs; implementations "port" and "rlibm".
import fs from 'fs';
import { Worker, isMainThread, parentPort, workerData } from 'worker_threads';
const F1 = ['sinf', 'cosf', 'sincosf.sin', 'sincosf.cos', 'acosf'], F2 = ['atan2f', 'powf'];
const hex = (v) => (BigInt.asUintN(64, v)).toString(16).padStart(16, '0');
if (isMainThread) {
  const [, , file, env, mode, a4, a5] = process.argv;
  const module = new WebAssembly.Module(fs.readFileSync(file));
  // one: (func, imp, chunk) for port on funcs 0-3 and rlibm on 0-4; two: rlibm (func, chunk)
  const tasks = [];
  if (mode === 'one') { for (let f = 0; f < 5; f++) for (const i of f < 4 ? [0, 1] : [1]) for (let c = 0; c < 256; c++) tasks.push([f, i, c]); }
  else { const n = 1 << (Number(a4) - 22); for (let f = 0; f < 2; f++) for (let c = 0; c < n; c++) tasks.push([f, 1, c]); }
  const nw = Number((mode === 'one' ? a4 : a5) ?? 4), counter = new Int32Array(new SharedArrayBuffer(4)), out = [];
  let done = 0;
  for (let w = 0; w < nw; w++) {
    const wk = new Worker(new URL(import.meta.url), { workerData: { module, mode, tasks, counter } });
    wk.on('message', (m) => out.push(m));
    wk.on('exit', () => {
      if (++done < nw) return;
      out.sort((x, y) => x[0] - y[0] || x[1] - y[1] || x[2] - y[2]);
      for (const [f, i, c, d] of out) console.log([env, (mode === 'one' ? F1 : F2)[f], i ? 'rlibm' : 'port', c, d, mode === 'one' ? 16777216 : 4194304, '-', '-', '-', '-', '-', '-', '-', '-'].join('\t'));
    });
  }
} else {
  const { module, mode, tasks, counter } = workerData;
  const ex = new WebAssembly.Instance(module, {}).exports;
  for (;;) {
    const t = Atomics.add(counter, 0, 1); if (t >= tasks.length) break;
    const [f, i, c] = tasks[t];
    parentPort.postMessage([f, i, c, hex(mode === 'one' ? ex.digest1(f, i, c) : ex.digest2(f, c))]);
  }
}
