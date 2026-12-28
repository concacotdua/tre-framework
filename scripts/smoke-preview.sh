#!/usr/bin/env bash
set -euo pipefail

: "$TRE_TEST_DATABASE_URL"
archive="$(realpath "$1")"
filename="$(basename "$archive")"
case "$(uname -s)" in
  Darwin) driver=kqueue; (cd "$(dirname "$archive")" && shasum -a 256 -c "$filename.sha256") ;;
  Linux) driver=epoll; (cd "$(dirname "$archive")" && sha256sum -c "$filename.sha256") ;;
  *) echo 'Unsupported Tre smoke-test host' >&2; exit 2 ;;
esac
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
tar -xzf "$archive"
mkdir -p bin
install -m 0755 "$(basename "$archive" .tar.gz)/tre" bin/tre
export PATH="$scratch/bin:$PATH"
export TRE_AUTH_LOCAL_HTTP=1 TRE_AUTH_AFTER_LOGIN=/notes
export TRE_DATABASE_URL="$TRE_TEST_DATABASE_URL" TRE_REQUIRE_DATABASE=1 GIONG_DRIVER="${TRE_SMOKE_DRIVER:-$driver}"
tre --version
tre init tre-dots
cd tre-dots
tre migrate --file migrations/001_notes.sql
tre migrate --file migrations/002_sessions.sql
email="preview-$(date +%s)-$$@example.test"
password="$(openssl rand -hex 18)"
printf '%s\n' "$password" | tre auth create "$email" --password-stdin
tre doctor --no-js src/routes
tre check src/routes
tre build src/routes dist
tre serve dist 127.0.0.1:18180 > "$scratch/server.log" 2>&1 &
server=$!
origin=http://127.0.0.1:18180
for attempt in {1..80}; do
  kill -0 "$server" || { cat "$scratch/server.log" >&2; exit 1; }
  if curl -fsS --max-time 1 "$origin/_tre/ready" -o /dev/null 2>/dev/null; then break; fi
  sleep .1
done
curl -fsS --max-time 2 "$origin/_tre/ready" -o /dev/null
extract_hidden() {
  python3 - "$1" "$2" <<'PYTHON'
import re
import sys
from pathlib import Path

html = Path(sys.argv[1]).read_text()
for form in re.findall(r'<form\b[^>]*>(.*?)</form>', html, flags=re.S):
    if f'name="{sys.argv[2]}"' in form:
        form_id = re.search(r'name="__tre_form" value="([^"]+)"', form)
        csrf = re.search(r'name="__tre_csrf" value="([^"]+)"', form)
        if form_id and csrf:
            print(form_id.group(1), csrf.group(1))
            break
else:
    raise SystemExit("Tre form metadata missing")
PYTHON
}
jar="$scratch/cookies"
curl -fsS --max-time 2 -c "$jar" "$origin/login" > "$scratch/login"
read -r form csrf < <(extract_hidden "$scratch/login" email)
login_status="$(curl -sS --max-time 4 -b "$jar" -c "$jar" -H "Origin: $origin" \
  --data-urlencode "email=$email" --data-urlencode "password=$password" \
  --data-urlencode "__tre_form=$form" --data-urlencode "__tre_csrf=$csrf" \
  -o /dev/null -w '%{http_code}' "$origin/login")"
test "$login_status" = 303
curl -fsS --max-time 2 -b "$jar" "$origin/notes" > "$scratch/notes"
read -r form csrf < <(extract_hidden "$scratch/notes" title)
title="Preview smoke $$"
body="Persisted by the installed Tre Dots starter"
invalid_status="$(curl -sS --max-time 2 -b "$jar" --data-urlencode "title= " --data-urlencode "body=$body" \
  --data-urlencode "__tre_form=$form" --data-urlencode "__tre_csrf=$csrf" \
  -H "Origin: $origin" -o "$scratch/invalid" -w '%{http_code}' "$origin/notes")"
test "$invalid_status" = 422
grep -Fq 'Enter a title with 1–80 characters.' "$scratch/invalid"
grep -Fq "$body" "$scratch/invalid"
curl -fsS --max-time 2 -b "$jar" --data-urlencode "title=$title" --data-urlencode "body=$body" \
  --data-urlencode "__tre_form=$form" --data-urlencode "__tre_csrf=$csrf" -H "Origin: $origin" \
  -D "$scratch/headers" -o /dev/null "$origin/notes"
grep -Eq '^HTTP/[0-9.]+ 303( |$)' "$scratch/headers"
curl -fsS --max-time 2 -b "$jar" -G --data-urlencode "q=$title" --data-urlencode "sort=oldest" "$origin/notes" > "$scratch/filtered"
grep -Fq "$title" "$scratch/filtered"
detail="$(python3 - "$scratch/filtered" <<'PY'
import re
import sys
from pathlib import Path

links = re.findall(r'href="(/notes/[0-9]+)"', Path(sys.argv[1]).read_text())
assert len(links) == 1, "DataTable did not return exactly the filtered note"
print(links[0])
PY
)"
curl -fsS --max-time 2 -b "$jar" "$origin$detail" > "$scratch/detail"
grep -Fq "$body" "$scratch/detail"
test "$(curl -sS --max-time 2 -b "$jar" -o /dev/null -w '%{http_code}' "$origin/notes/0")" = 404
grep -Fq "driver=$GIONG_DRIVER " "$scratch/server.log"
printf 'PASS %s install, migrate, serve, sign-in, PostgreSQL write, DataTable filter, SmartForm draft recovery and route 404\n' "$GIONG_DRIVER"
