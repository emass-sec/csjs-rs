// SPDX-License-Identifier: GPL-3.0-or-later
// The wasm digests, in the format of the native binary (without the text length): node digest.mjs <wasm> <map>...
import { readFileSync } from "node:fs";
const [wasmPath, ...maps] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(readFileSync(wasmPath), {});
const { memory, alloc, digest_at } = instance.exports;
for (const path of maps) {
  const bytes = readFileSync(path);
  const ptr = alloc(bytes.length);
  new Uint8Array(memory.buffer, ptr, bytes.length).set(bytes);
  const d = BigInt.asUintN(64, digest_at(ptr, bytes.length));
  console.log(`${d.toString(16).padStart(16, "0")}\t${path}`);
}
