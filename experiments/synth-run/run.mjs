// SPDX-License-Identifier: GPL-3.0-or-later
// node run.mjs <wasm> <map.bsp> <materials.txt> <ticks> <seed>: the wasm build's output, in the native format.
import { readFileSync } from "node:fs";
const [wasmPath, mapPath, matPath, ticks, seed] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(readFileSync(wasmPath), {});
const { memory, alloc, run_at, out_ptr } = instance.exports;
const put = (bytes) => {
  const p = alloc(bytes.length);
  new Uint8Array(memory.buffer, p, bytes.length).set(bytes);
  return p;
};
const bsp = readFileSync(mapPath);
let mat = new Uint8Array(0);
try { mat = readFileSync(matPath); } catch {}
const bp = put(bsp);
const mp = mat.length ? put(mat) : 0;
const n = run_at(bp, bsp.length, mp, mat.length, Number(ticks), Number(seed));
process.stdout.write(Buffer.from(new Uint8Array(memory.buffer, out_ptr(), n)).toString("utf8"));
