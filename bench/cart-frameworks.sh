#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable cart database}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export TRE_CART_SQL_DIR="$root/examples/tre-cart"
export NEXT_TELEMETRY_DISABLED=1
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-io_uring}"
fixture="$root/bench/fixtures/cart-frameworks"
repeats="${TRE_CART_FRAMEWORK_REPEATS:-5}"
duration="${TRE_CART_FRAMEWORK_SECONDS:-5}"
read -r -a rates <<<"${TRE_CART_FRAMEWORK_RATES:-300 900}"
export TRE_BENCH_CLK_TCK="$(getconf CLK_TCK)"
read -r app_cpu load_cpu < <(python3 -c 'import os; p=sorted(os.sched_getaffinity(0)); print(p[0], p[min(1,len(p)-1)])')
[[ "$repeats" =~ ^[1-9][0-9]*$ && "$duration" =~ ^[1-9][0-9]*$ ]]
for rate in "${rates[@]}"; do [[ "$rate" =~ ^[1-9][0-9]*$ ]]; done

printf 'kernel=%s node=%s bun=%s driver=%s app_cpu=%s client_cpu=%s\n' \
  "$(uname -srmo)" "$(node --version)" "$(bun --version)" "$GIONG_DRIVER" "$app_cpu" "$load_cpu"
(
  cd "$fixture"
  if [[ -f bun.lock ]]; then bun install --frozen-lockfile; else bun install; fi
)
cargo build --locked --release -p tre-cart
(
  cd "$fixture/next"
  node ../node_modules/next/dist/bin/next build
)
(
  cd "$fixture/tanstack"
  node ../node_modules/vite/bin/vite.js build
)

cart="$CARGO_TARGET_DIR/release/tre-cart"
"$cart" --migrate
scratch="$(mktemp -d)"
pid=""

stop_server() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    for ((attempt=0; attempt<20; attempt++)); do
      if ! kill -0 "$pid" 2>/dev/null; then break; fi
      sleep 0.05
    done
    if kill -0 "$pid" 2>/dev/null; then kill -KILL "$pid" 2>/dev/null || true; fi
    wait "$pid" 2>/dev/null || true
    pid=""
  fi
}

cleanup() {
  stop_server
  rm -r "$scratch"
}
trap cleanup EXIT

start_server() {
  local target="$1" port=8101 metrics=/bench-queries
  case "$target" in
    tre)
      port=8100
      metrics=/_bench/queries
      TRE_CART_ADDR="127.0.0.1:$port" taskset -c "$app_cpu" "$cart" --benchmark-tre >"$scratch/server.log" 2>&1 &
      ;;
    next)
      (
        cd "$fixture/next"
        export TRE_CART_PUBLIC_ORIGIN="http://127.0.0.1:$port"
        exec taskset -c "$app_cpu" node ../node_modules/next/dist/bin/next start --hostname 127.0.0.1 --port "$port"
      ) >"$scratch/server.log" 2>&1 &
      ;;
    tanstack)
      port=8102
      TRE_CART_PUBLIC_ORIGIN="http://127.0.0.1:$port" HOST=127.0.0.1 PORT="$port" NODE_ENV=production taskset -c "$app_cpu" \
        node "$fixture/tanstack/.output/server/index.mjs" >"$scratch/server.log" 2>&1 &
      ;;
    *) return 2 ;;
  esac
  pid=$!
  base="http://127.0.0.1:$port"
  for ((attempt=0; attempt<150; attempt++)); do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if curl -fsS --max-time 1 "$base$metrics" -o /dev/null 2>/dev/null; then return; fi
    sleep 0.1
  done
  cat "$scratch/server.log" >&2
  return 1
}

for target in tre next tanstack; do
  start_server "$target"
  if ! bun bench/fixtures/cart-frameworks-browser.mjs "$target" "$base" "$scratch/$target.json" | tee -a "$scratch/samples.jsonl"; then
    cat "$scratch/server.log" >&2
    exit 1
  fi
  stop_server
done

for rate in "${rates[@]}"; do
  for ((repeat=1; repeat<=repeats; repeat++)); do
    case "$(( (repeat - 1) % 3 ))" in
      0) targets=(tre next tanstack) ;;
      1) targets=(next tanstack tre) ;;
      2) targets=(tanstack tre next) ;;
    esac
    for target in "${targets[@]}"; do
      start_server "$target"
      if ! taskset -c "$load_cpu" bun bench/fixtures/cart-frameworks-load.mjs \
        "$target" "$base" "$scratch/$target.json" "$pid" "$repeat" "$rate" "$duration" | tee -a "$scratch/samples.jsonl"; then
        cat "$scratch/server.log" >&2
        exit 1
      fi
      stop_server
    done
  done
done
python3 bench/cart-frameworks-summary.py "$scratch/samples.jsonl" | sed 's/^/summary /'
