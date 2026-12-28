#!/usr/bin/env bash
set -euo pipefail

image="${1:?pass the built SaaS application image}"
: "${TRE_TEST_DATABASE_URL:?set the temporary smoke database URL}"
server=
scratch="$(mktemp -d)"
cleanup() {
  if [[ -n "$server" ]]; then
    docker logs "$server" 2>&1 || true
    docker rm -f "$server" >/dev/null 2>&1 || true
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT

read -r arch bytes uid < <(docker image inspect "$image" --format '{{.Architecture}} {{.Size}} {{.Config.User}}')
test "$arch" = amd64
test "$uid" = 65532:65532
test "$bytes" -lt 25000000

docker run --rm --network host --read-only --cap-drop ALL --security-opt no-new-privileges \
  -e "TRE_DATABASE_URL=$TRE_TEST_DATABASE_URL" --entrypoint tre "$image" migrate --file /app/migrations/001_saas.sql

origin=http://127.0.0.1:18280
server="$(docker run -d --network host --read-only --cap-drop ALL --security-opt no-new-privileges \
  -e "TRE_DATABASE_URL=$TRE_TEST_DATABASE_URL" -e TRE_WORKERS=1 \
  -e TRE_MAX_PENDING_LOADERS_PER_WORKER=96 -e TRE_DB_POOL_PER_WORKER=2 \
  --entrypoint tre "$image" serve /app/dist 127.0.0.1:18280)"
for attempt in {1..100}; do
  if curl -fsS --max-time 1 "$origin/" >"$scratch/index" 2>/dev/null; then break; fi
  sleep .1
done
grep -Fq 'giong-edge-gateway' "$scratch/index"
name="AMD64 package smoke $RANDOM-$$"
status="$(curl -sS --max-time 5 --data-urlencode "name=$name" --data-urlencode 'region=sgp1' \
  -H "Origin: $origin" -o /dev/null -w '%{http_code}' "$origin/")"
test "$status" = 303
curl -fsSG --max-time 5 --data-urlencode "q=$name" "$origin/" >"$scratch/filtered"
grep -Fq "$name" "$scratch/filtered"

printf 'PASS native %s image (%s bytes), non-root read-only serve, migrate and persistent form write\n' "$arch" "$bytes"
