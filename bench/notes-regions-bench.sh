#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable PostgreSQL benchmark database}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
export TRE_NOTES_ADDR="${TRE_NOTES_BENCH_ADDR:-127.0.0.1:8097}"
runs="${TRE_NOTES_BENCH_RUNS:-5}"
[[ "$runs" =~ ^[1-9][0-9]*$ ]] || { echo 'TRE_NOTES_BENCH_RUNS must be positive' >&2; exit 2; }
scratch="$(mktemp -d)"
pid=""

stop_notes() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    pid=""
  fi
}

cleanup() {
  stop_notes
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-demo --bin tre-notes-regions
notes="$CARGO_TARGET_DIR/release/tre-notes-regions"
"$notes" --seed-benchmark
base="http://$TRE_NOTES_ADDR"
printf 'kernel=%s rust=%s bun=%s driver=%s repeats=%s workers=1 pool_limit=2\n' \
  "$(uname -srmo)" "$(rustc --version)" "$(bun --version)" "$GIONG_DRIVER" "$runs"

for ((run=1; run<=runs; run++)); do
  case "$(( (run - 1) % 3 ))" in
    0) targets=(tre direct document) ;;
    1) targets=(direct document tre) ;;
    2) targets=(document tre direct) ;;
  esac
  screens=(list detail)
  if (( run % 2 == 0 )); then screens=(detail list); fi
  for screen in "${screens[@]}"; do
    for target in "${targets[@]}"; do
      mode=tre
      if [[ "$target" == direct ]]; then mode=direct; fi
      "$notes" "--benchmark-$mode" >"$scratch/notes.log" 2>&1 &
      pid=$!
      ready=false
      for ((attempt=0; attempt<100; attempt++)); do
        if ! kill -0 "$pid" 2>/dev/null; then break; fi
        if curl -fsS --max-time 1 "$base/_bench/queries" -o /dev/null 2>/dev/null; then
          ready=true
          break
        fi
        sleep 0.05
      done
      if [[ "$ready" != true ]] || ! bun bench/fixtures/region-save-bench.mjs "$base" "$target" "$screen" "$run" "$pid"; then
        cat "$scratch/notes.log" >&2
        exit 1
      fi
      stop_notes
    done
  done
done
