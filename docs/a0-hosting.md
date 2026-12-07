# A0.5 Hosting plan: R2 behind a custom domain (prepared 2026-11-28; you run every Cloudflare and R2 step)

Placeholders only. Fill them in locally and never commit them: `<bucket>`, `<assets-host>` (the custom domain on the bucket),
`<site-origin>` (the origin of the page that runs the client, `https://host`, no path), `<accountid>`, and `$STAGE`, a local folder
**outside any git work tree** (`stage` refuses one inside a repo). Docs sources and read dates are in `sources.md` (A0.3/A0.4 and
A0.5 sections). Tags: **[verified docs]** read in Cloudflare or rclone docs this session; **[verified]** ran here;
**[check]** not settled by the docs, so a step below tests it; **[inferred]**.

## 0. Scripted path (recommended; added 2026-11-29)
`scripts/a0-hosting.sh` does sections 2 to 7 through the Cloudflare REST API (`curl`, JSON via `python3`) and rclone.
Sections 1 to 8 below stay the reference for what each step does and why, and their dashboard steps are the fallback.
Only the two tokens in 0.2 and 0.3 need the dashboard.

What the script guarantees [verified: offline run against a local mock of the API, 2026-11-29]:
- Every Cloudflare step is safe to rerun.
  - It reads before it writes.
  - Rules are found by their `ref` (`csjs_assets_cache`, `csjs_assets_cors_header`), then added or updated one at a time with
    `POST .../rules` or `PATCH .../rules/{id}`.
  - It never `PUT`s a phase entrypoint, because that would replace your zone's other Cache or Transform Rules.
  - The bucket CORS policy is replaced; the old one is printed first.
- Secrets stay off command lines.
  - The API token reaches `curl` through a process-substitution header file.
  - rclone reads the R2 keys from `RCLONE_CONFIG_R2_*` environment variables, so you don't need an `rclone.conf` entry. The
    naming rule is from the rclone docs.
  - The env file must sit outside any git work tree with mode 600, or the script refuses to run.
- `verify*` output masks `ASSETS_HOST` and `SITE_ORIGIN`, so you can paste it back to me as is.
- Not tested against the real API (only the owner runs that). The endpoints and body fields come from the Cloudflare API reference
  read 2026-11-29 (`sources.md`). Two items are not from docs read this session [recalled]: the purge body `{"hosts":[...]}` (only
  the optional `purge` command uses it) and the `POST /zones/{id}/rulesets` create body beyond `kind` and `phase`.

### 0.1 Env file (outside the repo)
```sh
mkdir -p ~/.config/csjs-rs && chmod 700 ~/.config/csjs-rs
scripts/a0-hosting.sh env-template > ~/.config/csjs-rs/a0-hosting.env
chmod 600 ~/.config/csjs-rs/a0-hosting.env
"${EDITOR:-nano}" ~/.config/csjs-rs/a0-hosting.env     # fill everything except the R2_* keys (they come in 0.3)
```
- **Account ID** and **Zone ID**: open the zone in the dashboard. Both are on its Overview page, in the right column under **API**
  [recalled: dashboard layout]. The Account ID is also on the R2 Overview page under **Account Details**.
- `ASSETS_HOST` is a new hostname in that zone, e.g. `assets.<your zone>`. Use a name with no DNS record yet. Attaching it to the
  bucket creates the record [recalled; not re-read this session].
- `STAGE` is a folder outside any repo with about 0.5 GB free.

### 0.2 Cloudflare API token (dashboard, once)
1. Dashboard, profile icon (top right) > **My Profile** > **API Tokens** > **Create Token** > **Custom token** > **Get started**.
2. **Token name:** `csjs-a0-hosting`.
3. **Permissions** (one row each; **+ Add more**) [verified docs: names as written on the API pages, 2026-11-29]:
   | Scope | Item | Level | Used by |
   |---|---|---|---|
   | Account | Workers R2 Storage | Edit | `bucket`, `domain`, `cors` |
   | Zone | Zone | Read | `check` (zone name check; optional) |
   | Zone | Cache Rules | Edit | `cache-rule` |
   | Zone | Transform Rules | Edit | `header-rule` |
   | Zone | Cache Purge | Purge | `purge` only (optional) |
   If `header-rule` fails with HTTP 403, also add **Account > Account Rulesets > Read**. The Transform Rules API page lists it
   next to Transform Rules Edit.
4. **Account Resources:** Include > your account. **Zone Resources:** Include > Specific zone > your zone.
5. **TTL:** set an end date a few days out. The token is only needed for this stage.
6. **Continue to summary** > **Create Token**. Copy the token into `CF_API_TOKEN` (it is shown once), then run:
   ```sh
   scripts/a0-hosting.sh check        # every line PASS (the R2 key note is expected at this point)
   ```

### 0.3 Cloudflare side, then the R2 S3 token
```sh
scripts/a0-hosting.sh cloudflare     # bucket, domain (waits for ownership and SSL "active", up to 10 min), cors, cache-rule, header-rule
scripts/a0-hosting.sh status         # shows all five
```
Each step also runs alone (`bucket`, `domain`, `cors`, `cache-rule`, `header-rule`). If `domain` times out, rerun it later; it
only polls when the domain is already attached.

The R2 S3 token for rclone (dashboard; create it after `bucket`, so you can scope it) [verified docs: R2 API tokens page]:
1. **R2 Object Storage** > **Overview** > **Account Details** > **API Tokens** > **Manage**.
2. **Create Account API token** (or **Create User API token**).
3. **Permissions:** **Object Read & Write**. **Specify bucket(s):** only `csrs-assets`. TTL: as in 0.2.
4. **Create**. Copy **Access Key ID** to `R2_ACCESS_KEY_ID` and **Secret Access Key** to `R2_SECRET_ACCESS_KEY`. The secret is
   shown only once.
5. Run `scripts/a0-hosting.sh check` again. It must show `PASS rclone can list the bucket`.

### 0.4 Stage, upload, check
```sh
scripts/a0-hosting.sh stage                 # build + stage (section 5 shortcut; stops if a game file changed)
scripts/a0-hosting.sh upload-one            # 7a
scripts/a0-hosting.sh verify                # 7e on that object: must end in "ALL PASS". On FAIL, stop and send me the output
scripts/a0-hosting.sh upload-all --dry-run  # 7b, look first
scripts/a0-hosting.sh upload-all            # 7b, about 408 MB; rerun after an interruption (already uploaded keys are skipped)
scripts/a0-hosting.sh upload-manifest       # 7c then 7d; refuses while the remote has fewer objects than the stage
scripts/a0-hosting.sh verify-sample 5       # 7e on 5 random objects
scripts/a0-hosting.sh verify-pointer        # m/latest.json and the manifest it names
```
Send me the output of `verify`, `verify-sample` and `verify-pointer`. It is already masked.

What `verify` decides on its own:
- the stored metadata (`rclone lsjson --metadata`): `cache-control`, `content-type`, no `content-encoding`;
- a GET without `Origin` (which warms the cache), then a second one: status 200, `content-type`, `cache-control` from R2, no
  `content-encoding`;
- a third GET with `Origin`: `cf-cache-status: HIT`, and `Access-Control-Allow-Origin` equal to `SITE_ORIGIN`, sent once;
- the downloaded body, gunzipped if it is gzip, hashes to its key.

Afterwards: delete or let expire both tokens if you won't need them soon. `purge` is needed only if you change CORS or the rules
after the domain has served traffic.

**If the first `verify` fails:**
- `cache-control from R2` fails: R2 does not pass the stored metadata on as the header. That is the open [check] in section 4.
- The HIT or CORS line fails: the Cache Rule or the section 4b rule is not doing what it should.

In both cases, send me the output before uploading more. Don't work around it by hand.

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

## 4b. CORS through the shared cache (required when `<site-origin>` differs from `<assets-host>`; added 2026-11-29)
The problem, from the docs [verified docs, read 2026-11-29]:
- R2 sends CORS headers only when the request has an `Origin` header. A request without one gets none.
- Cloudflare's cache ignores `Vary` by default. It honours `Vary` only when the Cache Rules Vary setting is configured.

So the first request for an object that has no `Origin` header (a curl, a crawler, a direct link, or the checks in 7e as written
before this fix) can put a copy without `Access-Control-Allow-Origin` in the edge cache. Browsers on `<site-origin>` would then be
refused that object until it is purged [inferred from the two statements; the docs do not describe this case]. Purging once is not
enough, because any later request without `Origin` causes it again.

Fix (recommended): make the header independent of the request. Rules > Transform Rules > **Response Header Transform Rules** >
Create rule:
- **Expression:** the same as the Cache Rule in section 4.
- **Then:** Modify response header > **Set static** > `Access-Control-Allow-Origin` = `<site-origin>`. Choose "Set", not "Add", so a
  header that R2 also sends is replaced and not doubled.

The loader sends only plain `GET` requests with no custom headers, so the browser makes no preflight request [inferred from the
fetch spec, not checked here]. Keep the R2 CORS policy from section 3 anyway; it costs nothing and covers `HEAD`.
[check, step 7e]: that a response served from cache (`cf-cache-status: HIT`) still carries the header after the transform rule
runs, after a request without `Origin` warmed the cache. Alternatives if the check fails: serve the client page from
`<assets-host>` (same origin, no CORS at all), or the Cache Rules Vary setting (not read; it is not known whether it covers `Origin`).

## 5. Build and stage (local; this repo's CLI)
**Shortcut for this run:** the outputs of A0.4 in `private/` are current (`private/manifest.json`, build `2026-11-29T01:19:14Z`,
format 1) and the release binary is built. If the game data has not changed since then, run only the `build` and `stage` lines.
`stage` checks every source file against the manifest and stops if one has changed. In that case run the whole block.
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
hdr() { curl -s -o /dev/null -D - "$@"; }              # a real GET, headers only (HEAD may be cached differently)
hdr -H "Accept-Encoding: br, gzip, zstd" "$u"          # 1st, NO Origin on purpose: 200, octet-stream, cache-control as set,
hdr -H "Accept-Encoding: br, gzip, zstd" "$u"          #   NO content-encoding; cf-cache-status MISS (or EXPIRED) then HIT
hdr -H "Origin: <site-origin>" "$u" | grep -iE 'cf-cache-status|access-control-allow-origin'
                                                       # must show HIT *and* access-control-allow-origin: <site-origin> (4b)
obj=$(mktemp); curl -s "$u" -o "$obj"                  # decoded hash must equal the key's last part:
{ gzip -t "$obj" 2>/dev/null && gzip -dc "$obj" || cat "$obj"; } | sha256sum; basename "$one"; rm -f "$obj"
curl -s "https://<assets-host>/m/latest.json"
hdr -H "Origin: <site-origin>" "https://<assets-host>/m/latest.json" | grep -iE 'cache-control|access-control-allow-origin'
```
What the checks settle [check]:
- `--header-upload` sets `Content-Type` and `Cache-Control` on R2 objects. The rclone docs say backend support varies. If
  `lsjson` lacks them, use `--metadata --metadata-set content-type=... --metadata-set cache-control=...` instead.
- R2 returns the stored `Cache-Control`, and the edge caches it (`cf-cache-status: HIT`).
- The edge adds no `Content-Encoding` to objects, even when the request offers `br, gzip, zstd`.
- A cached copy that was warmed by a request without `Origin` still reaches `<site-origin>` with `Access-Control-Allow-Origin`
  (section 4b). If it does not, stop there and send me the output before running 7b.

Send me the header output (not the domain), and I'll record the results in `a0-results.md`.

## 8. Later builds and rollback
- A new build: run `stage` again into a fresh `$STAGE`, then 7b-7d. Unchanged files keep their keys, so 7b uploads only new
  content. Old objects can stay (storage costs little; 0.41 GB per full build [verified]).
- Rollback: upload an older `m/<build-id>.json` pointer as `m/latest.json`. It takes effect within its 60 s lifetime.

## 9. Not part of A0.5
- The loader (A0.6) reads `m/latest.json`, then the manifest. It fetches `a/<xx>/<sha256>`, decompresses when `stored` is `gzip`,
  checks SHA-256, and caches in IndexedDB by hash.
- Still to decide before A0.6 (from `BUILD-PLAN.md`): whether the loader keeps the `.zip` path as a fallback.
