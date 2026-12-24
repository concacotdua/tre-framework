#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable catalog database}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
export TRE_CATALOG_PORT="${TRE_CATALOG_PORT:-8104}"
repeats="${TRE_CATALOG_REPEATS:-5}"
[[ "$repeats" =~ ^[1-9][0-9]*$ ]] || { echo 'TRE_CATALOG_REPEATS must be positive' >&2; exit 2; }
scratch="$(mktemp -d)"
pid=""

stop_catalog() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    pid=""
  fi
}

cleanup() {
  stop_catalog
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-catalog
catalog="$CARGO_TARGET_DIR/release/tre-catalog"
"$catalog" --migrate
"$catalog" --manifest
base="http://127.0.0.1:$TRE_CATALOG_PORT"

start_catalog() {
  "$catalog" "--bench-$1" >"$scratch/catalog.log" 2>&1 &
  pid=$!
  for ((attempt=0; attempt<100; attempt++)); do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if curl -fsS --max-time 1 "$base/_bench/catalog" -o /dev/null 2>/dev/null; then return; fi
    sleep 0.05
  done
  cat "$scratch/catalog.log" >&2
  exit 1
}

start_catalog cache
cat "$scratch/catalog.log"
bun bench/fixtures/catalog-cache-browser.mjs "$base"
stop_catalog

start_catalog shared
curl --retry 10 --retry-connrefused --retry-delay 1 --max-time 2 -fsS \
  "http://127.0.0.1:$((TRE_CATALOG_PORT + 1))/_bench/catalog" -o /dev/null
bun bench/fixtures/catalog-cache-workers.mjs "$base" "http://127.0.0.1:$((TRE_CATALOG_PORT + 1))"
stop_catalog

if [[ "${1:-}" == correctness ]]; then exit 0; fi

printf 'kernel=%s rust=%s bun=%s driver=%s repeats=%s workers=1 pool_limit=2\n' \
  "$(uname -srmo)" "$(rustc --version)" "$(bun --version)" "$GIONG_DRIVER" "$repeats"

for ((repeat=1; repeat<=repeats; repeat++)); do
  if ((repeat % 2)); then modes=(direct cache); else modes=(cache direct); fi
  for mode in "${modes[@]}"; do
    start_catalog "$mode"
    if ! bun bench/fixtures/catalog-cache-load.mjs "$base" "$mode" "$repeat" "$pid"; then
      cat "$scratch/catalog.log" >&2
      exit 1
    fi
    stop_catalog
  done
done
