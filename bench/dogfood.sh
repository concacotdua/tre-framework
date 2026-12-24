#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
driver="${TRE_BENCH_DRIVER:-epoll}"
runs="${TRE_BENCH_RUNS:-5}"
offered_rps="${TRE_BENCH_OFFERED_RPS:-}"
tre_port="${TRE_DOGFOOD_TRE_PORT:-8091}"
qwik_port="${TRE_DOGFOOD_QWIK_PORT:-8092}"
case "$driver" in epoll|io_uring) ;; *) echo "Invalid driver: $driver" >&2; exit 2 ;; esac
[[ "$runs" =~ ^[1-9][0-9]*$ ]] || { echo "TRE_BENCH_RUNS must be positive" >&2; exit 2; }
if [[ -n "$offered_rps" ]]; then
  [[ "$offered_rps" =~ ^[1-9][0-9]*([[:blank:]]+[1-9][0-9]*)*$ ]] || {
    echo "TRE_BENCH_OFFERED_RPS must be a space-separated list of positive integers" >&2
    exit 2
  }
  read -r -a offered_rates <<<"$offered_rps"
fi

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

if [[ -z "${TRE_DATABASE_URL:-}" || -z "${TRE_QWIK_DATABASE_URL:-}" || "$TRE_DATABASE_URL" == "$TRE_QWIK_DATABASE_URL" ]]; then
  echo "Set TRE_DATABASE_URL and TRE_QWIK_DATABASE_URL to separate benchmark databases" >&2
  exit 2
fi
cargo build --locked --release -p tre-cli
cli="$CARGO_TARGET_DIR/release/tre-cli"
"$cli" build examples/tre-demo/dogfood/routes "$scratch/dist"
GIONG_DRIVER="$driver" "$cli" migrate task-board
GIONG_DRIVER="$driver" TRE_DATABASE_URL="$TRE_QWIK_DATABASE_URL" "$cli" migrate task-board
cargo build --locked --release --manifest-path bench/Cargo.toml
(cd bench/fixtures/qwik-city && bun run build)
echo "kernel=$(uname -srmo) rust=$(rustc --version) bun=$(bun --version) qwik_city=1.20.2 tre_driver=$driver tre_workers=1 runs=$runs"

tre="http://127.0.0.1:$tre_port"
qwik="http://127.0.0.1:$qwik_port"
start_tre() {
  GIONG_DRIVER="$driver" TRE_WORKERS=1 \
    "$cli" serve "$scratch/dist" "127.0.0.1:$tre_port" task-board >"$scratch/tre.log" 2>&1 &
  tre_pid=$!
}
start_tre
(
  cd bench/fixtures/qwik-city
  exec env PORT="$qwik_port" ORIGIN="$qwik" bun server/entry.server.js
) >"$scratch/qwik.log" 2>&1 &
qwik_pid=$!

wait_ready() {
  local base="$1" pid="$2" log="$3"
  for _ in {1..50}; do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if curl --max-time 1 -fsS "$base/" -o "$scratch/probe.html" &&
       grep -q 'Publish release notes' "$scratch/probe.html"; then return; fi
    sleep 0.2
  done
  cat "$log" >&2
  return 1
}

wait_ready "$tre" "$tre_pid" "$scratch/tre.log"
wait_ready "$qwik" "$qwik_pid" "$scratch/qwik.log"
bun bench/fixtures/qwik-city/parity.mjs "$tre/" "$qwik/"
curl --max-time 10 -fsS "$tre/" | grep -F '&lt;task&gt; &amp; review' >/dev/null
kill "$tre_pid"
wait "$tre_pid" || true
tre_pid=""
start_tre
wait_ready "$tre" "$tre_pid" "$scratch/tre.log"
curl --max-time 10 -fsS "$tre/" | grep -F '&lt;task&gt; &amp; review' >/dev/null

for ((run=1; run<=runs; run++)); do
  targets=(tre qwik)
  if ((run % 2 == 0)); then targets=(qwik tre); fi
  for path in / /tasks/1; do
    if [[ -n "$offered_rps" ]]; then
      for rate in "${offered_rates[@]}"; do
        for target in "${targets[@]}"; do
          base="$tre"
          if [[ "$target" == qwik ]]; then base="$qwik"; fi
          printf 'run=%s target=%s route=%s ' "$run" "$target" "$path"
          bun bench/open-loop.mjs "$base$path" "$rate" "${TRE_BENCH_LOAD_SECONDS:-10}" \
            "${TRE_BENCH_MAX_INFLIGHT:-256}" "${TRE_BENCH_TIMEOUT_MS:-2000}"
        done
      done
      continue
    fi
    for pair in "1 2000" "50 10000" "200 20000"; do
      read -r concurrency requests <<<"$pair"
      for target in "${targets[@]}"; do
        base="$tre"
        if [[ "$target" == qwik ]]; then base="$qwik"; fi
        printf 'run=%s target=%s route=%s ' "$run" "$target" "$path"
        GIONG_DRIVER=epoll "$CARGO_TARGET_DIR/release/tre-bench" client "$base$path" "$concurrency" "$requests"
      done
    done
  done
done
