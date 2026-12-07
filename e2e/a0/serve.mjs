// SPDX-License-Identifier: GPL-3.0-or-later
// Static server for the test page: /, /client/*, /zipjs/*, /valve.zip (the D6 fallback).
// Logs bytes sent for valve.zip so a run can show whether the fallback was used.
import { createServer } from "node:http";
import { createReadStream, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";

const roots = { "/client/": "/work/client", "/zipjs/": "/work/zipjs" };
const types = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm", ".zip": "application/zip" };

export function serve(port, onZip) {
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    let file;
    if (path === "/") file = "/harness/page.html";
    else if (path === "/valve.zip") file = "/zip/valve.zip";
    else for (const [prefix, dir] of Object.entries(roots)) if (path.startsWith(prefix)) file = join(dir, normalize(path.slice(prefix.length)));
    try {
      if (!file || file.includes("..")) throw new Error("not found");
      const size = statSync(file).size;
      res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream", "content-length": size });
      if (path === "/valve.zip") onZip?.(size);
      createReadStream(file).pipe(res);
    } catch { res.writeHead(404).end(); }
  });
  return new Promise(resolve => server.listen(port, () => resolve(server)));
}
