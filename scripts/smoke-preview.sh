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
export TRE_DATABASE_URL="$TRE_TEST_DATABASE_URL" TRE_REQUIRE_DATABASE=1 GIONG_DRIVER="$driver"
tre --version
tre init tre-dots
cd tre-dots
tre migrate --file migrations/001_notes.sql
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
title="Preview smoke $BASHPID"
curl -fsS --max-time 2 --data-urlencode "title=$title" -H "Origin: $origin" \
  -D "$scratch/headers" -o /dev/null "$origin/notes"
grep -Eq '^HTTP/[0-9.]+ 303( |$)' "$scratch/headers"
curl -fsS --max-time 2 "$origin/notes" | grep -F "$title"
printf 'PASS install, migrate, serve, and persisted PostgreSQL form write\n'
