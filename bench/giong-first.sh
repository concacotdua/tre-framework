#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable PostgreSQL benchmark database}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
export TRE_WORKERS="${TRE_WORKERS:-1}"
export TRE_DB_POOL_PER_WORKER="${TRE_DB_POOL_PER_WORKER:-2}"
port="${TRE_GIONG_FIRST_PORT:-8093}"
base="http://127.0.0.1:$port/"

scratch="$(mktemp -d)"
tre_pid=""
cleanup() {
  if [[ -n "$tre_pid" ]]; then
    kill "$tre_pid" 2>/dev/null || true
    wait "$tre_pid" 2>/dev/null || true
  fi
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-cli
cli="$CARGO_TARGET_DIR/release/tre-cli"
"$cli" build examples/tre-demo/giong-first/routes "$scratch/dist"
"$cli" migrate task-board
env -u TRE_MCP_ADDR "$cli" serve "$scratch/dist" "127.0.0.1:$port" >"$scratch/tre.log" 2>&1 &
tre_pid=$!

ready=false
for _ in {1..50}; do
  if ! kill -0 "$tre_pid" 2>/dev/null; then break; fi
  if curl --max-time 1 -fsS "$base" -o "$scratch/probe.html" 2>/dev/null &&
     grep -q 'Publish release notes' "$scratch/probe.html"; then
    ready=true
    break
  fi
  sleep 0.2
done
if [[ "$ready" != true ]]; then
  cat "$scratch/tre.log" >&2
  exit 1
fi

printf 'target=giong-first-tsx driver=%s workers=%s pool_per_worker=%s\n' "$GIONG_DRIVER" "$TRE_WORKERS" "$TRE_DB_POOL_PER_WORKER"
if ! bun bench/fixtures/giong-first.mjs "$base"; then
  cat "$scratch/tre.log" >&2
  exit 1
fi

if [[ "${TRE_GIONG_FIRST_WRK:-0}" == 1 ]]; then
  wrk --latency -t "${TRE_WRK_THREADS:-2}" -c "${TRE_WRK_CONNECTIONS:-50}" -d "${TRE_WRK_DURATION:-10s}" "$base" | tee "$scratch/wrk.log"
  if grep -Eq 'Socket errors:|Non-2xx or 3xx responses:' "$scratch/wrk.log"; then
    exit 1
  fi
fi
