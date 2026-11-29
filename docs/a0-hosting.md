# A0.5 Hosting plan: R2 behind a custom domain (prepared 2026-11-28; you run every Cloudflare and R2 step)

Placeholders only. Fill them in locally and never commit them: `<bucket>`, `<assets-host>` (the custom domain on the bucket),
`<site-origin>` (the origin of the page that runs the client, `https://host`, no path), `<accountid>`, and `$STAGE`, a local folder
**outside any git work tree** (`stage` refuses one inside a repo). Docs sources and read dates are in `sources.md` (A0.3/A0.4 and
A0.5 sections). Tags: **[verified docs]** read in Cloudflare or rclone docs this session; **[verified]** ran here;
**[check]** not settled by the docs, so a step below tests it; **[inferred]**.

## 1. Object layout (fixed by manifest format 1)
| Key | Body | `Content-Type` | `Cache-Control` | `Content-Encoding` |
|---|---|---|---|---|
| `a/<sha256[0..2]>/<sha256>` | the file, or a gzip member when the manifest says `"stored": "gzip"` | `application/octet-stream` | `public, max-age=31536000, immutable, no-transform` | **never set** |
| `m/<build-id>.json` | the manifest (`build-id` = `build` without `-` and `:`, e.g. `20261129T011914Z`) | `application/json` | `public, max-age=31536000, immutable` | not set |
| `m/latest.json` | `{"format", "build", "manifest": "m/<build-id>.json"}` | `application/json` | `public, max-age=60` | not set |

Why:
- **No `Content-Encoding: gzip` on gzipped objects.** The loader decompresses them itself with `DecompressionStream("gzip")` and
  checks SHA-256 on the result. With the header set, the browser's `fetch` would already have decompressed them, and the loader
  would decompress twice [inferred]. The rclone R2 notes also say R2 may decompress `Content-Encoding: gzip` uploads [check: read
  in a summary, not verbatim]. Without the header, neither can happen.
- **`no-transform` on objects.** Cloudflare does not compress `application/octet-stream` by default, and a compression rule does not
  touch a response that carries `no-transform` [verified docs]. So the stored bytes are always the bytes delivered.
- **Manifests are not `no-transform`.** `application/json` is in Cloudflare's default compression list [verified docs], so the
  roughly 800 KB manifest travels compressed for free.
- **Content-addressed keys never change**, so a year of `immutable` caching is safe. Only `m/latest.json` is short-lived. It is
  the one object that switches builds, and it is uploaded last.
- Sizes: the largest object is under 40 MB, far below R2's 5 GiB single-PUT limit and Cloudflare's 512 MB cacheable-file limit
  (Free/Pro/Business) [verified docs].

## 2. Bucket and custom domain (dashboard; owner)
1. R2 > create `<bucket>` (or reuse one). Keep public `r2.dev` access **off**: it is rate-limited (HTTP 429) and meant for development,
   and caching, WAF and access rules need a custom domain [verified docs].
2. R2 > `<bucket>` > Settings > Custom Domains > Add > `<assets-host>` > Continue > Connect Domain. Wait for **Active**. The domain's
   zone must be in the **same Cloudflare account** as the bucket [verified docs].

## 3. CORS (needed when `<site-origin>` differs from `<assets-host>`)
Dashboard (R2 > `<bucket>` > Settings > CORS Policy > Add CORS policy > JSON tab) [verified docs: field names and shape]:
```json
[
  {
    "AllowedOrigins": ["<site-origin>"],
    "AllowedMethods": ["GET", "HEAD"],
    "ExposeHeaders": ["Content-Length", "ETag"],
    "MaxAgeSeconds": 86400
  }
]
```
Wrangler uses a **different shape** [verified docs]: save `{"rules":[{"allowed":{"origins":["<site-origin>"],"methods":["GET","HEAD"]}}]}`
as `cors.json`, then `npx wrangler r2 bucket cors set <bucket> --file cors.json` and check with `npx wrangler r2 bucket cors list <bucket>`.
After any CORS change, purge the cache for `<assets-host>` [verified docs].

## 4. Cache Rule (required: our keys have no file extension)
Cloudflare's default cache works by **file extension only**, from a fixed list (BMP, MP3 and BIN are on it; BSP, WAD, TGA, WAV and
extensionless paths are not). It does not cache JSON by default [verified docs]. Without a rule, the CDN would pass every object
through to R2.

Caching > Cache Rules > Create rule (the hostname must be proxied) [verified docs: field names, setting names]:
- **Expression:** `(http.host eq "<assets-host>" and (starts_with(http.request.uri.path, "/a/") or starts_with(http.request.uri.path, "/m/")))`.
  The field names are from the docs. The `starts_with` function is what the UI's "starts with" operator writes [inferred]. Use the
  builder if unsure.
- **Cache eligibility:** Eligible for cache.
- **Edge TTL:** "Use cache-control header if present, use default Cloudflare caching behavior if not".
- **Browser TTL:** Respect origin.

Cloudflare honours origin `Cache-Control` (`public` with `max-age > 0` is cacheable) unless an Edge TTL rule overrides it
[verified docs]. Whether R2 sends the object's stored `Cache-Control` metadata as that origin header is not stated in the pages read
[check: step 7]. If it does not, switch Edge TTL to "Ignore cache-control header and use this TTL" (1 year) for `/a/`, and use a second
rule for `/m/latest.json` with 60 s.

## 5. Build and stage (local; this repo's CLI)
```sh
G=~/path/to/game-data; B=target/release/csrs-assets
scripts/cargo.sh build --release -p csrs-assets
$B scan $G -o private/manifest.scan.json
$B trace $G --all -o private/traces                 # about 11 min; needs docker
$B sets $G private/manifest.scan.json private/traces -o private/manifest.sets.json
$B plan-upload $G private/manifest.sets.json -o private/upload-plan.tsv -m private/manifest.json
$B stage $G private/manifest.json "$STAGE"           # writes $STAGE/a, $STAGE/m (about 408 MB)
```
On today's data, `stage` writes 4,887 objects and 407,712,337 B in 40 s. An independent check (`gzip -dc` / `sha256sum` on every
object) found 0 mismatches [verified]. A rerun keeps complete objects.

## 6. rclone remote (your machine; secrets never in this repo)
rclone v1.59 or newer [verified docs]. In `~/.config/rclone/rclone.conf` (or with `rclone config`), using an R2 API token scoped
to `<bucket>` [verified docs: keys and values]:
```ini
[r2]
type = s3
provider = Cloudflare
access_key_id = <from the R2 API token>
secret_access_key = <from the R2 API token>
endpoint = https://<accountid>.r2.cloudflarestorage.com
acl = private
no_check_bucket = true
```
`no_check_bucket = true` is needed with object-level tokens [verified docs].

## 7. Upload (order matters: objects, then the manifest, then the pointer)
Run in bash (the header list is a bash array).
```bash
H_OBJ=(--header-upload "Content-Type: application/octet-stream"
       --header-upload "Cache-Control: public, max-age=31536000, immutable, no-transform")
# 7a. One object first, then check its headers (see 7e) before the bulk upload.
one=$(cd "$STAGE" && find a -type f | head -1)
rclone copyto "$STAGE/$one" "r2:<bucket>/$one" "${H_OBJ[@]}"
# 7b. All objects. --ignore-existing is safe because a key is its content's hash.
rclone copy "$STAGE/a" "r2:<bucket>/a" "${H_OBJ[@]}" --ignore-existing --transfers 16 --checkers 32 --dry-run   # look first
rclone copy "$STAGE/a" "r2:<bucket>/a" "${H_OBJ[@]}" --ignore-existing --transfers 16 --checkers 32
# 7c. The manifest of this build.
M=$(cd "$STAGE" && ls m | grep -v latest)
rclone copyto "$STAGE/m/$M" "r2:<bucket>/m/$M" \
  --header-upload "Content-Type: application/json" --header-upload "Cache-Control: public, max-age=31536000, immutable"
# 7d. The pointer, last.
rclone copyto "$STAGE/m/latest.json" "r2:<bucket>/m/latest.json" \
  --header-upload "Content-Type: application/json" --header-upload "Cache-Control: public, max-age=60"
```
No command sets `Content-Encoding`. Do not add `--header-upload "Content-Encoding: ..."`, and do not use `--s3-...gzip` options.

**7e. Checks** (run after 7a, then again on a few objects after 7d):
```sh
rclone lsjson --metadata "r2:<bucket>/$one"            # content-type, cache-control stored; no content-encoding
u="https://<assets-host>/$one"
curl -sI -H "Accept-Encoding: br, gzip, zstd" "$u"     # 200, content-type octet-stream, cache-control as set,
curl -sI -H "Accept-Encoding: br, gzip, zstd" "$u"     #   NO content-encoding; cf-cache-status MISS then HIT
obj=$(mktemp); curl -s "$u" -o "$obj"                  # decoded hash must equal the key's last part:
{ gzip -t "$obj" 2>/dev/null && gzip -dc "$obj" || cat "$obj"; } | sha256sum; basename "$one"; rm -f "$obj"
curl -sI -H "Origin: <site-origin>" "$u" | grep -i access-control-allow-origin
curl -s "https://<assets-host>/m/latest.json"
```
What the checks settle [check]:
- `--header-upload` sets `Content-Type` and `Cache-Control` on R2 objects. The rclone docs say backend support varies. If
  `lsjson` lacks them, use `--metadata --metadata-set content-type=... --metadata-set cache-control=...` instead.
- R2 returns the stored `Cache-Control`, and the edge caches it (`cf-cache-status: HIT`).
- The edge adds no `Content-Encoding` to objects, even when the request offers `br, gzip, zstd`.

Send me the header output (not the domain), and I'll record the results in `a0-results.md`.

## 8. Later builds and rollback
- A new build: run `stage` again into a fresh `$STAGE`, then 7b-7d. Unchanged files keep their keys, so 7b uploads only new
  content. Old objects can stay (storage costs little; 0.41 GB per full build [verified]).
- Rollback: upload an older `m/<build-id>.json` pointer as `m/latest.json`. It takes effect within its 60 s lifetime.

## 9. Not part of A0.5
- The loader (A0.6) reads `m/latest.json`, then the manifest. It fetches `a/<xx>/<sha256>`, decompresses when `stored` is `gzip`,
  checks SHA-256, and caches in IndexedDB by hash.
- Still to decide before A0.6 (from `BUILD-PLAN.md`): whether the loader keeps the `.zip` path as a fallback.
