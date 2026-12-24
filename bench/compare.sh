#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
driver="${TRE_BENCH_DRIVER:-epoll}"
runs="${TRE_BENCH_RUNS:-5}"
tre_port="${TRE_BENCH_TRE_PORT:-8081}"
qwik_port="${TRE_BENCH_QWIK_PORT:-8082}"
case "$driver" in epoll|io_uring) ;; *) echo "Invalid Tre driver: $driver" >&2; exit 2 ;; esac
[[ "$runs" =~ ^[1-9][0-9]*$ ]] || { echo "TRE_BENCH_RUNS must be positive" >&2; exit 2; }

scratch="$(mktemp -d)"
tre_pid=""
qwik_pid=""
cleanup() {
  for pid in "$tre_pid" "$qwik_pid"; do
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  done
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-cli
cargo build --locked --release --manifest-path bench/Cargo.toml
tre="$CARGO_TARGET_DIR/release/tre-cli"
client="$CARGO_TARGET_DIR/release/tre-bench"
"$tre" build bench/fixtures/tre "$scratch/dist"
(
  cd bench/fixtures/qwik
  bun run build
)
echo "kernel=$(uname -srmo) rust=$(rustc --version) bun=$(bun --version) tre_driver=$driver tre_workers=1 runs=$runs"

GIONG_DRIVER="$driver" TRE_WORKERS=1 "$tre" serve "$scratch/dist" "127.0.0.1:$tre_port" >"$scratch/tre.log" 2>&1 &
tre_pid=$!
PORT="$qwik_port" bun bench/fixtures/qwik/serve.mjs >"$scratch/qwik.log" 2>&1 &
qwik_pid=$!
tre_url="http://127.0.0.1:$tre_port/"
qwik_url="http://127.0.0.1:$qwik_port/"

wait_ready() {
  local url="$1" pid="$2" log="$3"
  for _ in {1..50}; do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if curl --max-time 1 -fsS "$url" -o "$scratch/probe.html" &&
       grep -q 'Resumable Counter' "$scratch/probe.html"; then return; fi
    sleep 0.2
  done
  cat "$log" >&2
  return 1
}
wait_ready "$tre_url" "$tre_pid" "$scratch/tre.log"
wait_ready "$qwik_url" "$qwik_pid" "$scratch/qwik.log"

# Behavioral parity is a gate before collecting server timing.
bun bench/fixtures/qwik/browser.mjs "$tre_url" "$qwik_url"
for ((run=1; run<=runs; run++)); do
  for pair in "1 2000" "50 10000" "200 20000"; do
    read -r concurrency requests <<<"$pair"
    targets=(tre qwik)
    if ((run % 2 == 0)); then targets=(qwik tre); fi
    for target in "${targets[@]}"; do
      url="$tre_url"
      if [[ "$target" == qwik ]]; then url="$qwik_url"; fi
      printf 'run=%s target=%s ' "$run" "$target"
      GIONG_DRIVER=epoll "$client" client "$url" "$concurrency" "$requests"
    done
  done
done
