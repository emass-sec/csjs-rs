#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# A0.5 hosting, scripted: R2 bucket, custom domain, CORS, Cache Rule, CORS header rule, staging, upload and checks.
# Plan and reasons: docs/a0-hosting.md. The owner runs this script; the agent never does.
#
# Usage: scripts/a0-hosting.sh <command>      (run with no command for the list)
# Settings come from an env file OUTSIDE this repo (default ~/.config/csjs-rs/a0-hosting.env, mode 600).
# Create it with: scripts/a0-hosting.sh env-template > ~/.config/csjs-rs/a0-hosting.env
#
# Needs: bash, curl, python3 (JSON), rclone >= 1.59, gzip, sha256sum; docker for `stage` (scripts/cargo.sh).
# Secrets stay off command lines: the API token reaches curl via a process-substitution header file, and rclone
# reads its keys from RCLONE_CONFIG_R2_* environment variables (no rclone.conf entry needed).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ENV_FILE="${A0_ENV:-$HOME/.config/csjs-rs/a0-hosting.env}"
API="${A0_API_BASE:-https://api.cloudflare.com/client/v4}"   # override only for offline tests
REF_CACHE="csjs_assets_cache"
REF_CORS="csjs_assets_cors_header"
OBJ_CC="public, max-age=31536000, immutable, no-transform"
MAN_CC="public, max-age=31536000, immutable"
PTR_CC="public, max-age=60"

die()  { printf 'error: %s\n' "$*" >&2; exit 1; }
say()  { printf '== %s\n' "$*"; }
ok()   { printf '  PASS %s\n' "$*"; }
bad()  { printf '  FAIL %s\n' "$*"; FAILS=$((FAILS + 1)); }
FAILS=0

# --- settings ------------------------------------------------------------------------------------------------
env_template() {
  cat <<'EOF'
# a0-hosting.env: keep OUTSIDE any git repo, chmod 600. Never commit or paste it.
# Cloudflare API token (My Profile > API Tokens > Create Token > Custom). Permissions: see docs/a0-hosting.md 0.2.
CF_API_TOKEN=
# Dashboard > any zone > Overview, right column ("API" box): Account ID and Zone ID.
CF_ACCOUNT_ID=
CF_ZONE_ID=
# Bucket name, the custom domain for it (a hostname in the zone above), and the client page's origin (https://host, no path).
R2_BUCKET=
ASSETS_HOST=
SITE_ORIGIN=
# R2 S3 token (R2 > Manage API tokens > Create; "Object Read & Write", scoped to the bucket). Secret is shown once.
R2_ACCESS_KEY_ID=
R2_SECRET_ACCESS_KEY=
# Local paths: game data root, and an EMPTY or previous staging folder outside any git work tree.
GAME_DATA=
STAGE=
EOF
}

load_env() {
  [ -f "$ENV_FILE" ] || die "no env file at $ENV_FILE (create it with: $0 env-template > $ENV_FILE)"
  local dir; dir="$(cd "$(dirname "$ENV_FILE")" && pwd)"
  if git -C "$dir" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    die "env file is inside a git work tree; move it outside any repo"
  fi
  local mode; mode="$(stat -c %a "$ENV_FILE")"
  [ "$mode" = 600 ] || [ "$mode" = 400 ] || die "env file mode is $mode; run: chmod 600 $ENV_FILE"
  set -a; # shellcheck disable=SC1090
  . "$ENV_FILE"; set +a
  local v
  for v in CF_API_TOKEN CF_ACCOUNT_ID CF_ZONE_ID R2_BUCKET ASSETS_HOST SITE_ORIGIN; do
    [ -n "${!v:-}" ] || die "$v is empty in $ENV_FILE"
  done
  case "$SITE_ORIGIN" in https://*/*) die "SITE_ORIGIN must have no path: https://host" ;; https://*) ;; *) die "SITE_ORIGIN must start with https://" ;; esac
  case "$ASSETS_HOST" in *://*|*/*) die "ASSETS_HOST is a bare hostname, no scheme or path" ;; esac
}

need_r2_keys() {
  [ -n "${R2_ACCESS_KEY_ID:-}" ] && [ -n "${R2_SECRET_ACCESS_KEY:-}" ] || die "R2_ACCESS_KEY_ID / R2_SECRET_ACCESS_KEY are empty"
  export RCLONE_CONFIG_R2_TYPE=s3 RCLONE_CONFIG_R2_PROVIDER=Cloudflare \
         RCLONE_CONFIG_R2_ACCESS_KEY_ID="$R2_ACCESS_KEY_ID" RCLONE_CONFIG_R2_SECRET_ACCESS_KEY="$R2_SECRET_ACCESS_KEY" \
         RCLONE_CONFIG_R2_ENDPOINT="https://$CF_ACCOUNT_ID.r2.cloudflarestorage.com" \
         RCLONE_CONFIG_R2_ACL=private RCLONE_CONFIG_R2_NO_CHECK_BUCKET=true
}

need_stage() {
  [ -n "${STAGE:-}" ] || die "STAGE is empty"
  [ -d "$STAGE/a" ] && [ -d "$STAGE/m" ] || die "$STAGE has no a/ and m/; run: $0 stage"
}

# --- small JSON helper (python3 -I, reads stdin) ---------------------------------------------------------------
# pyj '<python expression using j>'  prints the result; dicts/lists as JSON, None as empty.
pyj() {
  python3 -I -c '
import json, sys
j = json.load(sys.stdin)
r = eval(sys.argv[1], {"j": j, "json": json})
if r is None: pass
elif isinstance(r, (dict, list)): print(json.dumps(r))
elif isinstance(r, bool): print("true" if r else "false")
else: print(r)' "$1"
}

# --- Cloudflare API -----------------------------------------------------------------------------------------------
# cf METHOD PATH [JSON]: body to $CF_BODY, HTTP code to $CF_CODE. Never echoes the token.
CF_BODY=""; CF_CODE=""
cf() {
  local out; out="$(mktemp)"
  local args=(-sS -o "$out" -w '%{http_code}' -X "$1" "$API$2" -H 'Content-Type: application/json')
  [ $# -ge 3 ] && args+=(--data-binary "$3")
  # The process substitution is on the curl line itself, so its descriptor is open while curl runs.
  CF_CODE="$(curl "${args[@]}" -H @<(printf 'Authorization: Bearer %s\n' "$CF_API_TOKEN"))" \
    || { rm -f "$out"; die "curl failed for $1 $2"; }
  CF_BODY="$(cat "$out")"; rm -f "$out"
}
cf_ok() { [ "$(printf '%s' "$CF_BODY" | pyj 'j.get("success")' 2>/dev/null)" = true ]; }
cf_must() {
  cf "$@"
  cf_ok || die "$1 $2 -> HTTP $CF_CODE: $(printf '%s' "$CF_BODY" | pyj 'j.get("errors")' 2>/dev/null || printf '%s' "$CF_BODY")"
}

# --- commands: Cloudflare ----------------------------------------------------------------------------------------
cmd_check() {
  load_env
  say "tools"
  local t; for t in curl python3 rclone gzip sha256sum; do command -v "$t" >/dev/null && ok "$t" || bad "$t missing"; done
  rclone version 2>/dev/null | head -1 | sed 's/^/  /'
  say "API token"
  cf GET /user/tokens/verify                                  # user-owned token
  cf_ok || cf GET "/accounts/$CF_ACCOUNT_ID/tokens/verify"    # account-owned token
  if cf_ok; then ok "token status: $(printf '%s' "$CF_BODY" | pyj 'j["result"]["status"]')"; else bad "token verify HTTP $CF_CODE"; fi
  cf GET "/zones/$CF_ZONE_ID"
  if cf_ok; then
    local zone; zone="$(printf '%s' "$CF_BODY" | pyj 'j["result"]["name"]')"
    ok "zone readable"
    case "$ASSETS_HOST" in "$zone"|*".$zone") ok "ASSETS_HOST is in the zone" ;; *) bad "ASSETS_HOST is not in zone $zone" ;; esac
  else
    printf '  note zone read HTTP %s (fine if the token has no Zone:Read; the rule steps will still show)\n' "$CF_CODE"
  fi
  cf GET "/accounts/$CF_ACCOUNT_ID/r2/buckets"
  cf_ok && ok "R2 API reachable (bucket list)" || bad "R2 bucket list HTTP $CF_CODE (needs Workers R2 Storage: Edit)"
  for t in rulesets/phases/http_request_cache_settings/entrypoint rulesets/phases/http_response_headers_transform/entrypoint; do
    cf GET "/zones/$CF_ZONE_ID/$t"
    case "$CF_CODE" in 200|404) ok "readable: ${t#rulesets/phases/}" ;; *) bad "${t#rulesets/phases/} HTTP $CF_CODE (token permission?)" ;; esac
  done
  if [ -n "${R2_ACCESS_KEY_ID:-}" ]; then
    need_r2_keys
    say "R2 S3 keys"
    if rclone lsf "r2:$R2_BUCKET" --max-depth 1 >/dev/null 2>&1; then ok "rclone can list the bucket"
    else printf '  note rclone cannot list r2:%s yet (expected before `bucket`)\n' "$R2_BUCKET"; fi
  fi
  [ "$FAILS" -eq 0 ] || die "$FAILS check(s) failed"
}

cmd_bucket() {
  load_env
  say "bucket $R2_BUCKET"
  cf GET "/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET"
  if cf_ok; then ok "exists already (location $(printf '%s' "$CF_BODY" | pyj 'j["result"].get("location")'))"; return; fi
  [ "$CF_CODE" = 404 ] || die "GET bucket HTTP $CF_CODE: $CF_BODY"
  cf_must POST "/accounts/$CF_ACCOUNT_ID/r2/buckets" "{\"name\":\"$R2_BUCKET\"}"
  ok "created"
  echo "  note: public r2.dev access stays off (the default); the custom domain is the only public path"
}

cmd_domain() {
  load_env
  say "custom domain $ASSETS_HOST on $R2_BUCKET"
  local p="/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET/domains/custom"
  cf GET "$p/$ASSETS_HOST"
  if ! cf_ok; then
    cf_must POST "$p" "{\"domain\":\"$ASSETS_HOST\",\"zoneId\":\"$CF_ZONE_ID\",\"enabled\":true,\"minTLS\":\"1.2\"}"
    ok "attached"
  else
    ok "already attached"
  fi
  local i own ssl
  for i in $(seq 1 60); do
    cf_must GET "$p/$ASSETS_HOST"
    own="$(printf '%s' "$CF_BODY" | pyj 'j["result"].get("status",{}).get("ownership")')"
    ssl="$(printf '%s' "$CF_BODY" | pyj 'j["result"].get("status",{}).get("ssl")')"
    printf '  [%02d] ownership=%s ssl=%s\n' "$i" "$own" "$ssl"
    [ "$own" = active ] && [ "$ssl" = active ] && { ok "domain active"; return; }
    case "$own$ssl" in *error*|*blocked*) die "domain status error; see the dashboard (R2 > bucket > Settings > Custom Domains)" ;; esac
    sleep 10
  done
  die "not active after 10 min; rerun '$0 domain' later (it only polls if already attached)"
}

cmd_cors() {
  load_env
  say "bucket CORS policy"
  local body="{\"rules\":[{\"id\":\"csjs-assets\",\"allowed\":{\"origins\":[\"$SITE_ORIGIN\"],\"methods\":[\"GET\",\"HEAD\"]},\"exposeHeaders\":[\"Content-Length\",\"ETag\"],\"maxAgeSeconds\":86400}]}"
  cf GET "/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET/cors"
  if cf_ok && [ "$(printf '%s' "$CF_BODY" | pyj 'len(j["result"].get("rules") or [])')" != 0 ]; then
    echo "  current policy (will be REPLACED):"; printf '%s' "$CF_BODY" | pyj 'j["result"]["rules"]' | sed 's/^/    /'
  fi
  cf_must PUT "/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET/cors" "$body"
  cf_must GET "/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET/cors"
  ok "set: $(printf '%s' "$CF_BODY" | pyj 'j["result"]["rules"]')"
  echo "  note: propagation can take up to 30 s"
}

# upsert_rule PHASE REF RULE_JSON: adds or updates one rule by its ref; never replaces other rules in the phase.
upsert_rule() {
  local phase="$1" ref="$2" rule="$3"
  cf GET "/zones/$CF_ZONE_ID/rulesets/phases/$phase/entrypoint"
  if [ "$CF_CODE" = 404 ]; then
    local body; body="$(printf '%s' "$rule" | pyj '{"name":"default","kind":"zone","phase":"'"$phase"'","rules":[j]}')"
    cf_must POST "/zones/$CF_ZONE_ID/rulesets" "$body"
    ok "created the $phase entrypoint with rule $ref"; return
  fi
  cf_ok || die "GET $phase entrypoint HTTP $CF_CODE: $CF_BODY"
  local rs id n
  rs="$(printf '%s' "$CF_BODY" | pyj 'j["result"]["id"]')"
  n="$(printf '%s' "$CF_BODY" | pyj 'len(j["result"].get("rules") or [])')"
  id="$(printf '%s' "$CF_BODY" | pyj '"\n".join(r["id"] for r in (j["result"].get("rules") or []) if r.get("ref")=="'"$ref"'")')"
  echo "  phase $phase has $n rule(s); other rules are left as they are"
  case "$id" in
    "")  cf_must POST "/zones/$CF_ZONE_ID/rulesets/$rs/rules" "$rule"; ok "added rule $ref" ;;
    *$'\n'*) die "more than one rule with ref $ref; fix in the dashboard" ;;
    *)   cf_must PATCH "/zones/$CF_ZONE_ID/rulesets/$rs/rules/$id" "$rule"; ok "updated rule $ref" ;;
  esac
}

expr_assets() {
  printf '(http.host eq "%s" and (starts_with(http.request.uri.path, "/a/") or starts_with(http.request.uri.path, "/m/")))' "$ASSETS_HOST"
}
json_str() { python3 -I -c 'import json,sys; print(json.dumps(sys.argv[1]))' "$1"; }

cmd_cache_rule() {
  load_env
  say "Cache Rule ($REF_CACHE): eligible for cache, edge and browser TTL respect origin"
  local rule
  rule="{\"ref\":\"$REF_CACHE\",\"description\":\"csjs assets: cache a/ and m/ by origin Cache-Control\",\"enabled\":true,
\"expression\":$(json_str "$(expr_assets)"),\"action\":\"set_cache_settings\",
\"action_parameters\":{\"cache\":true,\"edge_ttl\":{\"mode\":\"respect_origin\"},\"browser_ttl\":{\"mode\":\"respect_origin\"}}}"
  upsert_rule http_request_cache_settings "$REF_CACHE" "$rule"
}

cmd_header_rule() {
  load_env
  say "Response Header Transform Rule ($REF_CORS): set Access-Control-Allow-Origin (plan section 4b)"
  local rule
  rule="{\"ref\":\"$REF_CORS\",\"description\":\"csjs assets: static CORS header, independent of the cached copy\",\"enabled\":true,
\"expression\":$(json_str "$(expr_assets)"),\"action\":\"rewrite\",
\"action_parameters\":{\"headers\":{\"Access-Control-Allow-Origin\":{\"operation\":\"set\",\"value\":$(json_str "$SITE_ORIGIN")}}}}"
  upsert_rule http_response_headers_transform "$REF_CORS" "$rule"
}

cmd_cloudflare() { cmd_bucket; cmd_domain; cmd_cors; cmd_cache_rule; cmd_header_rule; }

cmd_purge() {
  load_env
  say "purge the edge cache for $ASSETS_HOST only"
  echo "  [recalled, not read this session] POST /zones/{zone}/purge_cache {\"hosts\":[...]}; needs Cache Purge: Purge."
  echo "  If it fails: dashboard > zone > Caching > Configuration > Purge Cache > Custom Purge > Hostname."
  cf_must POST "/zones/$CF_ZONE_ID/purge_cache" "{\"hosts\":[\"$ASSETS_HOST\"]}"
  ok "purge accepted"
}

cmd_status() {
  load_env
  say "bucket";  cf GET "/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET"; echo "  HTTP $CF_CODE"
  say "domain";  cf GET "/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET/domains/custom/$ASSETS_HOST"
  cf_ok && printf '%s' "$CF_BODY" | pyj '{"enabled":j["result"].get("enabled"),"status":j["result"].get("status"),"minTLS":j["result"].get("minTLS")}' | sed 's/^/  /' || echo "  HTTP $CF_CODE"
  say "cors";    cf GET "/accounts/$CF_ACCOUNT_ID/r2/buckets/$R2_BUCKET/cors"
  cf_ok && printf '%s' "$CF_BODY" | pyj 'j["result"].get("rules")' | sed 's/^/  /' || echo "  HTTP $CF_CODE"
  local ph
  for ph in http_request_cache_settings http_response_headers_transform; do
    say "$ph"; cf GET "/zones/$CF_ZONE_ID/rulesets/phases/$ph/entrypoint"
    cf_ok && printf '%s' "$CF_BODY" | pyj '[{"ref":r.get("ref"),"enabled":r.get("enabled"),"action":r.get("action")} for r in j["result"].get("rules") or []]' | sed 's/^/  /' || echo "  HTTP $CF_CODE"
  done
}

# --- commands: stage and upload --------------------------------------------------------------------------------
cmd_stage() {
  load_env
  [ -n "${GAME_DATA:-}" ] && [ -d "$GAME_DATA" ] || die "GAME_DATA is not a directory"
  [ -n "${STAGE:-}" ] || die "STAGE is empty"
  [ -f "$ROOT/private/manifest.json" ] || die "no private/manifest.json; run the full block in docs/a0-hosting.md section 5"
  say "build csrs-assets (release)"
  "$ROOT/scripts/cargo.sh" build --release -p csrs-assets
  say "stage into \$STAGE (refuses a folder inside a git work tree; stops if a source file changed)"
  mkdir -p "$STAGE"
  "$ROOT/target/release/csrs-assets" stage "$GAME_DATA" "$ROOT/private/manifest.json" "$STAGE"
  printf '  objects: %s, bytes: %s\n' "$(find "$STAGE/a" -type f | wc -l)" "$(du -sb "$STAGE/a" | cut -f1)"
  ls "$STAGE/m" | sed 's/^/  m\//'
}

h_obj=(--header-upload "Content-Type: application/octet-stream" --header-upload "Cache-Control: $OBJ_CC")

cmd_upload_one() {
  load_env; need_r2_keys; need_stage
  local one; one="$(cd "$STAGE" && find a -type f | sort | head -1)"
  say "upload one object (7a): $one"
  rclone copyto "$STAGE/$one" "r2:$R2_BUCKET/$one" "${h_obj[@]}"
  printf '%s\n' "$one" > "$STAGE/.first-object"
  ok "uploaded; now run: $0 verify"
}

cmd_upload_all() {
  load_env; need_r2_keys; need_stage
  local dry=(); [ "${1:-}" = --dry-run ] && dry=(--dry-run)
  say "upload all objects (7b) ${dry[*]:-}"
  rclone copy "$STAGE/a" "r2:$R2_BUCKET/a" "${h_obj[@]}" --ignore-existing --transfers 16 --checkers 32 \
    --stats 30s --stats-one-line "${dry[@]}"
  say "count check"
  printf '  local %s, remote %s\n' "$(find "$STAGE/a" -type f | wc -l)" "$(rclone lsf -R --files-only "r2:$R2_BUCKET/a" | wc -l)"
}

cmd_upload_manifest() {
  load_env; need_r2_keys; need_stage
  local m n
  n="$(find "$STAGE/m" -maxdepth 1 -type f -name '*.json' ! -name latest.json | wc -l)"
  [ "$n" = 1 ] || die "expected exactly one build manifest in $STAGE/m, found $n"
  m="$(basename "$(find "$STAGE/m" -maxdepth 1 -type f -name '*.json' ! -name latest.json)")"
  local want have
  want="$(find "$STAGE/a" -type f | wc -l)"; have="$(rclone lsf -R --files-only "r2:$R2_BUCKET/a" | wc -l)"
  [ "$have" -ge "$want" ] || die "remote has $have objects, stage has $want; finish upload-all first"
  say "manifest (7c): m/$m"
  rclone copyto "$STAGE/m/$m" "r2:$R2_BUCKET/m/$m" --header-upload "Content-Type: application/json" --header-upload "Cache-Control: $MAN_CC"
  say "pointer, last (7d): m/latest.json"
  rclone copyto "$STAGE/m/latest.json" "r2:$R2_BUCKET/m/latest.json" --header-upload "Content-Type: application/json" --header-upload "Cache-Control: $PTR_CC"
  ok "published; run: $0 verify-sample 5 && $0 verify-pointer"
}

# --- commands: checks (7e). Output masks the hostname and origin so it can be pasted back. -------------------------
assets_url() { printf '%s' "${A0_ASSETS_BASE:-https://$ASSETS_HOST}"; }   # override only for offline tests
mask() { sed -e "s/$(printf '%s' "$ASSETS_HOST" | sed 's/[.]/\\./g')/<assets-host>/g" -e "s#$(printf '%s' "$SITE_ORIGIN" | sed 's/[.]/\\./g')#<site-origin>#g"; }
hdr()  { curl -s -o /dev/null -D - "$@" | tr -d '\r'; }               # a real GET, headers only
hget() { printf '%s\n' "$1" | awk -v k="$(printf '%s' "$2" | tr A-Z a-z)" -F': ' 'tolower($1)==k {sub(/^[^:]*: /,""); print; exit}'; }

verify_key() {
  local key="$1" u="$(assets_url)/$1" h1 h2 h3 v
  say "object $(basename "$key" | cut -c1-12)..."
  if [ -n "${R2_ACCESS_KEY_ID:-}" ]; then
    need_r2_keys
    local meta; meta="$(rclone lsjson --metadata "r2:$R2_BUCKET/$key")"
    v="$(printf '%s' "$meta" | pyj '(j[0].get("Metadata") or {}).get("cache-control")')"
    [ "$v" = "$OBJ_CC" ] && ok "stored cache-control" || bad "stored cache-control: '$v'"
    v="$(printf '%s' "$meta" | pyj '(j[0].get("Metadata") or {}).get("content-type") or j[0].get("MimeType")')"
    [ "$v" = application/octet-stream ] && ok "stored content-type" || bad "stored content-type: '$v'"
    v="$(printf '%s' "$meta" | pyj '(j[0].get("Metadata") or {}).get("content-encoding")')"
    [ -z "$v" ] && ok "no stored content-encoding" || bad "stored content-encoding: '$v'"
  fi
  h1="$(hdr -H 'Accept-Encoding: br, gzip, zstd' "$u")"   # no Origin on purpose: this warms the cache
  h2="$(hdr -H 'Accept-Encoding: br, gzip, zstd' "$u")"
  h3="$(hdr -H 'Accept-Encoding: br, gzip, zstd' -H "Origin: $SITE_ORIGIN" "$u")"
  printf '  --- headers, 2nd request (no Origin)\n'; printf '%s\n' "$h2" | grep -iE '^(HTTP|content-|cache-control|cf-cache-status|access-control|age|etag)' | mask | sed 's/^/  | /'
  printf '%s' "$h2" | head -1 | grep -q ' 200' && ok "HTTP 200" || bad "status: $(printf '%s' "$h2" | head -1)"
  [ "$(hget "$h2" content-type)" = application/octet-stream ] && ok "content-type" || bad "content-type: $(hget "$h2" content-type)"
  [ "$(hget "$h2" cache-control)" = "$OBJ_CC" ] && ok "cache-control from R2" || bad "cache-control: '$(hget "$h2" cache-control)' (see plan section 4, last paragraph)"
  [ -z "$(hget "$h1" content-encoding)$(hget "$h2" content-encoding)$(hget "$h3" content-encoding)" ] && ok "no content-encoding on any response" || bad "content-encoding present"
  printf '  cf-cache-status: 1st %s, 2nd %s, 3rd (Origin) %s\n' "$(hget "$h1" cf-cache-status)" "$(hget "$h2" cf-cache-status)" "$(hget "$h3" cf-cache-status)"
  [ "$(hget "$h3" cf-cache-status)" = HIT ] && ok "edge cache HIT" || bad "no HIT on the 3rd request"
  [ "$(hget "$h3" access-control-allow-origin)" = "$SITE_ORIGIN" ] && ok "CORS header on a cached copy warmed without Origin (4b)" \
    || bad "access-control-allow-origin: '$(hget "$h3" access-control-allow-origin)' (STOP before upload-all)"
  [ "$(printf '%s\n' "$h3" | grep -ci '^access-control-allow-origin:')" -le 1 ] && ok "CORS header not doubled" || bad "CORS header sent twice"
  local obj got; obj="$(mktemp)"; curl -s "$u" -o "$obj"
  if gzip -t "$obj" 2>/dev/null; then got="$(gzip -dc "$obj" | sha256sum | cut -d' ' -f1)"; v=gzip; else got="$(sha256sum < "$obj" | cut -d' ' -f1)"; v=identity; fi
  rm -f "$obj"
  [ "$got" = "$(basename "$key")" ] && ok "hash matches key ($v)" || bad "hash $got != key"
}

cmd_verify() {
  load_env; need_stage
  local key="${1:-}"; [ -n "$key" ] || key="$(cat "$STAGE/.first-object" 2>/dev/null)" || die "no key; run upload-one first"
  verify_key "$key"
  [ "$FAILS" -eq 0 ] && say "ALL PASS: go on with upload-all --dry-run, then upload-all" || die "$FAILS check(s) failed; send me this output"
}

cmd_verify_sample() {
  load_env; need_stage
  local n="${1:-5}" k
  while read -r k; do verify_key "$k"; done < <(cd "$STAGE" && find a -type f | shuf -n "$n")
  [ "$FAILS" -eq 0 ] && say "ALL PASS ($n objects)" || die "$FAILS check(s) failed; send me this output"
}

cmd_verify_pointer() {
  load_env
  local u; u="$(assets_url)/m/latest.json"; local h body m
  say "m/latest.json"
  h="$(hdr -H "Origin: $SITE_ORIGIN" "$u")"
  printf '%s\n' "$h" | grep -iE '^(HTTP|content-type|cache-control|cf-cache-status|access-control)' | mask | sed 's/^/  | /'
  [ "$(hget "$h" cache-control)" = "$PTR_CC" ] && ok "pointer cache-control" || bad "pointer cache-control: '$(hget "$h" cache-control)'"
  [ "$(hget "$h" access-control-allow-origin)" = "$SITE_ORIGIN" ] && ok "pointer CORS header" || bad "pointer CORS header missing"
  body="$(curl -s "$u")"; printf '  %s\n' "$body"
  m="$(printf '%s' "$body" | pyj 'j["manifest"]')" || die "pointer is not the expected JSON"
  h="$(hdr -H "Origin: $SITE_ORIGIN" -H 'Accept-Encoding: br, gzip' "$(assets_url)/$m")"
  printf '%s\n' "$h" | grep -iE '^(HTTP|content-type|content-encoding|cache-control|cf-cache-status|access-control)' | mask | sed 's/^/  | /'
  printf '%s' "$h" | head -1 | grep -q ' 200' && ok "manifest $m reachable" || bad "manifest status"
  [ "$(hget "$h" cache-control)" = "$MAN_CC" ] && ok "manifest cache-control" || bad "manifest cache-control: '$(hget "$h" cache-control)'"
  [ "$FAILS" -eq 0 ] && say "ALL PASS" || die "$FAILS check(s) failed; send me this output"
}

usage() {
  cat <<EOF
Usage: $0 <command>        env file: \$A0_ENV or ~/.config/csjs-rs/a0-hosting.env
  env-template            print the env file template
  check                   tools, token, permissions, zone, R2 keys
  bucket | domain | cors | cache-rule | header-rule     one Cloudflare step each (safe to rerun)
  cloudflare              all five in order
  status                  show bucket, domain, CORS and both rules
  stage                   build csrs-assets and write \$STAGE/a and \$STAGE/m
  upload-one              7a: upload one object
  verify [key]            7e on that object (all PASS before going on)
  upload-all [--dry-run]  7b
  upload-manifest         7c then 7d (pointer last)
  verify-sample [n]       7e on n random objects (default 5)
  verify-pointer          checks m/latest.json and the manifest it names
  purge                   optional: purge the edge cache for ASSETS_HOST only
EOF
}

case "${1:-}" in
  env-template) env_template ;;
  check) cmd_check ;;
  bucket) cmd_bucket ;; domain) cmd_domain ;; cors) cmd_cors ;;
  cache-rule) cmd_cache_rule ;; header-rule) cmd_header_rule ;; cloudflare) cmd_cloudflare ;;
  status) cmd_status ;; purge) cmd_purge ;;
  stage) cmd_stage ;;
  upload-one) cmd_upload_one ;; upload-all) shift; cmd_upload_all "${1:-}" ;; upload-manifest) cmd_upload_manifest ;;
  # Checks print everything through mask, so their output can be pasted back without the hostname or origin.
  verify) shift; load_env; cmd_verify "${1:-}" 2>&1 | mask ;;
  verify-sample) shift; load_env; cmd_verify_sample "${1:-5}" 2>&1 | mask ;;
  verify-pointer) load_env; cmd_verify_pointer 2>&1 | mask ;;
  ""|-h|--help|help) usage ;;
  *) usage; exit 2 ;;
esac
