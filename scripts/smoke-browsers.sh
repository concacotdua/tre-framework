#!/usr/bin/env bash
set -euo pipefail

: "${TRE_TEST_DATABASE_URL:?}" "${TRE_BROWSER_MODULES:?}"
archive="$(realpath "$1")"
driver="${TRE_SMOKE_DRIVER:-epoll}"
scratch="$(mktemp -d)"
server=
cleanup() {
  if [[ -n "$server" ]]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
  fi
  cd /
  rm -rf "$scratch"
}
trap cleanup EXIT
cd "$scratch"
filename="$(basename "$archive")"
case "$(uname -s)" in
  Darwin) (cd "$(dirname "$archive")" && shasum -a 256 -c "$filename.sha256") ;;
  Linux) (cd "$(dirname "$archive")" && sha256sum -c "$filename.sha256") ;;
  *) exit 2 ;;
esac
tar -xzf "$archive"
tre="$scratch/${filename%.tar.gz}/tre"
export TRE_DATABASE_URL="$TRE_TEST_DATABASE_URL" TRE_AUTH_LOCAL_HTTP=1 TRE_AUTH_AFTER_LOGIN=/notes
export GIONG_DRIVER="$driver"
"$tre" init app
cd app
ln -s "$(realpath "$TRE_BROWSER_MODULES")" node_modules
"$tre" migrate --file migrations/001_notes.sql
"$tre" migrate --file migrations/002_sessions.sql

label="browser-$(date +%s)-$$"
export TRE_TEST_EMAIL="$label-owner@example.test" TRE_TEST_SECOND_EMAIL="$label-other@example.test"
export TRE_TEST_PASSWORD="$(openssl rand -hex 18)" TRE_TEST_SECOND_PASSWORD="$(openssl rand -hex 18)"
printf '%s\n' "$TRE_TEST_PASSWORD" | "$tre" auth create "$TRE_TEST_EMAIL" --password-stdin
printf '%s\n' "$TRE_TEST_SECOND_PASSWORD" | "$tre" auth create "$TRE_TEST_SECOND_EMAIL" --password-stdin
python3 - <<'PY'
import os
from pathlib import Path

fixtures = Path("test/fixtures.sql").read_text()
fixtures = fixtures.replace(":'first_email'", repr(os.environ["TRE_TEST_EMAIL"]))
fixtures = fixtures.replace(":'second_email'", repr(os.environ["TRE_TEST_SECOND_EMAIL"]))
Path("browser-fixtures.sql").write_text(fixtures)
PY
"$tre" migrate --file browser-fixtures.sql
"$tre" doctor --no-js src/routes
"$tre" build src/routes dist
origin=http://127.0.0.1:18181
"$tre" serve dist 127.0.0.1:18181 >"$scratch/browser-server.log" 2>&1 &
server=$!
for attempt in {1..80}; do
  kill -0 "$server" || { cat "$scratch/browser-server.log" >&2; exit 1; }
  if curl -fsS --max-time 1 "$origin/_tre/ready" -o /dev/null 2>/dev/null; then break; fi
  sleep .1
done
curl -fsS --max-time 2 "$origin/_tre/ready" -o /dev/null
node test/browser.mjs "$origin" "$label"
