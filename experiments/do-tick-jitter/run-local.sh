#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Local only: runs the Durable Object under `wrangler dev` (workerd) in a throwaway
# node:22-slim container (--rm). No Cloudflare account is used. Wrangler is
# installed inside the container only. Local timers do NOT behave like the edge
# (see README), so this checks the code path and local scheduling only.
set -e
docker run --rm -v "$PWD":/src:ro node:22-slim sh -c '
  set -e; apt-get update -qq >/dev/null && apt-get install -y -qq ca-certificates >/dev/null 2>&1; cp -r /src /w; cd /w
  npm i -s --no-audit --no-fund wrangler@4 >/dev/null 2>&1
  (npx wrangler dev --port 8787 --ip 127.0.0.1 --log-level error >/tmp/wr.log 2>&1 &)
  i=0; until node -e "fetch(\"http://127.0.0.1:8787/?hz=1&seconds=1\").then(()=>process.exit(0),()=>process.exit(1))" 2>/dev/null; do i=$((i+1)); [ $i -gt 90 ] && { cat /tmp/wr.log; exit 1; }; sleep 1; done
  for m in interval timeout alarm; do node -e "fetch(\"http://127.0.0.1:8787/?hz=100&seconds=10&mode=$m\").then(r=>r.text()).then(console.log)"; done
  node -e "fetch(\"http://127.0.0.1:8787/?hz=20&seconds=10&mode=interval\").then(r=>r.text()).then(console.log)"'
