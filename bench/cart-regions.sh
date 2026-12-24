#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable cart database}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
export TRE_CART_ADDR="${TRE_CART_ADDR:-127.0.0.1:8098}"
runs="${TRE_CART_BENCH_RUNS:-5}"
suite="${1:-browser}"
case "$suite" in browser|mutation|benchmark) ;; *) echo 'Expected browser, mutation or benchmark' >&2; exit 2 ;; esac
[[ "$runs" =~ ^[1-9][0-9]*$ ]] || { echo 'TRE_CART_BENCH_RUNS must be positive' >&2; exit 2; }
scratch="$(mktemp -d)"
pid=""

stop_cart() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    pid=""
  fi
}

cleanup() {
  stop_cart
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-cart
cart="$CARGO_TARGET_DIR/release/tre-cart"
"$cart" --migrate
"$cart" --manifest
base="http://$TRE_CART_ADDR"

start_cart() {
  "$cart" "$1" >"$scratch/cart.log" 2>&1 &
  pid=$!
  for ((attempt=0; attempt<100; attempt++)); do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if curl -fsS --max-time 1 "$base/_bench/queries" -o /dev/null 2>/dev/null; then return; fi
    sleep 0.05
  done
  cat "$scratch/cart.log" >&2
  exit 1
}

if [[ "$suite" == browser ]]; then
  start_cart --benchmark-tre
  cat "$scratch/cart.log"
  bun bench/fixtures/cart-regions.mjs "$base"
  exit
fi

if [[ "$suite" == mutation ]]; then
  native_cart="$("$cart" --seed-removal-fixture)"
  enhanced_cart="$("$cart" --seed-removal-fixture)"
  native_insert_cart="$("$cart" --seed-removal-fixture)"
  enhanced_insert_cart="$("$cart" --seed-removal-fixture)"
  start_cart --mutation-test
  cat "$scratch/cart.log"
  bun bench/fixtures/cart-removal.mjs "$base" "$native_cart" "$enhanced_cart"
  bun bench/fixtures/cart-insert.mjs "$base" "$native_insert_cart" "$enhanced_insert_cart"
  exit
fi

printf 'kernel=%s rust=%s bun=%s driver=%s repeats=%s workers=1 pool_limit=2\n' \
  "$(uname -srmo)" "$(rustc --version)" "$(bun --version)" "$GIONG_DRIVER" "$runs"

for ((run=1; run<=runs; run++)); do
  case "$(( (run - 1) % 3 ))" in
    0) targets=(tre direct document) ;;
    1) targets=(direct document tre) ;;
    2) targets=(document tre direct) ;;
  esac
  for target in "${targets[@]}"; do
    mode=tre
    if [[ "$target" == direct ]]; then mode=direct; fi
    start_cart "--benchmark-$mode"
    if ! bun bench/fixtures/region-save-bench.mjs "$base" "$target" cart "$run" "$pid"; then
      cat "$scratch/cart.log" >&2
      exit 1
    fi
    stop_cart
  done
done
