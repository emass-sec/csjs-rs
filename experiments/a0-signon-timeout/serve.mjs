// SPDX-License-Identifier: GPL-3.0-or-later
// Minimal static server for the probe page: /, /client/*, /zipjs/*, /valve.zip.
import { createServer } from "node:http";
import { createReadStream, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";

const roots = { "/client/": "/work/client", "/zipjs/": "/work/zipjs" };
const types = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm", ".zip": "application/zip" };

export function serve(port) {
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    let file;
    if (path === "/") file = "/probe/page.html";
    else if (path === "/valve.zip") file = "/assets/valve.zip";
    else for (const [prefix, dir] of Object.entries(roots)) if (path.startsWith(prefix)) file = join(dir, normalize(path.slice(prefix.length)));
    try {
      if (!file || file.includes("..")) throw new Error("not found");
      const size = statSync(file).size;
      res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream", "content-length": size });
      createReadStream(file).pipe(res);
    } catch { res.writeHead(404).end(); }
  });
  return new Promise(resolve => server.listen(port, () => resolve(server)));
}
