#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
export TRE_MARKETPLACE_PORT="${TRE_MARKETPLACE_PORT:-8112}"
base="http://127.0.0.1:$TRE_MARKETPLACE_PORT"
scratch="$(mktemp -d)"
pid=""
cleanup() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-catalog --bin tre-marketplace
"$CARGO_TARGET_DIR/release/tre-marketplace" >"$scratch/app.log" 2>&1 &
pid=$!
for ((attempt=0; attempt<100; attempt++)); do
  kill -0 "$pid" 2>/dev/null || break
  if curl -fsS --max-time 1 "$base/marketplace" -o /dev/null 2>/dev/null; then
    cat "$scratch/app.log"
    printf 'kernel=%s rust=%s bun=%s driver=%s\n' "$(uname -srmo)" "$(rustc --version)" "$(bun --version)" "$GIONG_DRIVER"
    bun bench/fixtures/marketplace-resume.mjs "$base"
    exit
  fi
  sleep 0.05
done
cat "$scratch/app.log" >&2
exit 1
