#!/usr/bin/env bash
set -euo pipefail

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable PostgreSQL database}"
test "$(uname -s)" = Linux
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$(mkdir -p "${1:?Usage: bash bench/live-regions/run-linux.sh <output-dir>}" && cd "$1" && pwd)"
tre="${TRE_BINARY:-$root/target/release/tre-cli}"
port="${TRE_LIVE_BENCH_PORT:-8080}"
connections="${TRE_LIVE_BENCH_CONNECTIONS:-50000}"
if [[ ! "$connections" =~ ^[1-9][0-9]{0,5}$ ]] || ((connections > 100000)); then
  echo 'TRE_LIVE_BENCH_CONNECTIONS must be between 1 and 100000' >&2
  exit 2
fi
export GIONG_DRIVER=io_uring
export TRE_LIVE_PG_CHANNEL=tre_live
export TRE_REQUIRE_DATABASE=1
export TRE_WORKERS="${TRE_WORKERS:-6}"
limit="$((connections + 1000))"
if ((limit > 100000)); then limit=100000; fi
export TRE_LIVE_REGION_LIMIT="$limit"

required_fds="$((connections + 2048))"
soft_fds="$(ulimit -Sn)"
hard_fds="$(ulimit -Hn)"
if [[ "$soft_fds" != unlimited ]] && ((soft_fds < required_fds)); then
  if [[ "$hard_fds" != unlimited ]] && ((hard_fds < required_fds)); then
    printf 'The SSE benchmark requires at least %s open files; runner hard limit is %s.\n' \
      "$required_fds" "$hard_fds" >&2
    exit 1
  fi
  ulimit -Sn "$required_fds"
fi
printf 'Required open files: %s; runner soft limit: %s; hard limit: %s\n' \
  "$required_fds" "$(ulimit -Sn)" "$hard_fds" | tee "$out/file-limits.txt"
uname -smr > "$out/runner.txt"
sha256sum "$tre" > "$out/tre-cli.sha256"
"$tre" --version > "$out/tre-version.txt"
"$tre" migrate --file "$root/examples/tre-live-board/migrations/001_tasks.sql"
"$tre" build "$root/examples/tre-live-board/src/routes" "$out/board"
"$tre" serve "$out/board" "127.0.0.1:$port" > "$out/board-server.log" 2>&1 &
server=$!
cleanup() {
  kill "$server" 2>/dev/null || true
  wait "$server" || true
}
trap cleanup EXIT
for attempt in {1..100}; do
  if curl -fsS "http://127.0.0.1:$port/_tre/ready" >/dev/null 2>&1; then break; fi
  kill -0 "$server"
  sleep .1
done
curl -fsS "http://127.0.0.1:$port/_tre/ready" >/dev/null
if command -v rg >/dev/null; then
  rg -F 'driver=io_uring ' "$out/board-server.log"
else
  grep -F 'driver=io_uring ' "$out/board-server.log"
fi
python3 -u "$root/bench/live-regions/load.py" --server-pid "$server" --port "$port" \
  --connections "$connections" --output "$out/io-uring-$connections.json"
