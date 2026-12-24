#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable PostgreSQL database}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
export TRE_NOTES_ADDR="${TRE_NOTES_ADDR:-127.0.0.1:8094}"
scratch="$(mktemp -d)"
pid=""
cleanup() {
  if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-demo --bin tre-notes-regions
notes="$CARGO_TARGET_DIR/release/tre-notes-regions"
"$notes" --migrate
"$notes" >"$scratch/notes.log" 2>&1 &
pid=$!

ready=false
for ((attempt=0; attempt<50; attempt++)); do
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  if curl --max-time 1 -fsS "http://$TRE_NOTES_ADDR/notes" -o "$scratch/probe.html" 2>/dev/null; then
    ready=true
    break
  fi
  sleep 0.2
done
cat "$scratch/notes.log"
[[ "$ready" == true ]]
bun bench/fixtures/notes-regions.mjs "http://$TRE_NOTES_ADDR"
