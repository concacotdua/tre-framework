#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

export TRE_DATABASE_URL="${TRE_TEST_DATABASE_URL:-${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable pilot database}}"
export TRE_REQUIRE_DATABASE=1
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
unset TRE_SPIN_BEFORE_PARK_US
port="${TRE_PILOT_CATALOG_PORT:-8115}"
source_app="$PWD/apps/giong-catalog"
scratch="$(mktemp -d)"
pid=""
cleanup() {
  if [[ -n "$pid" ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-cli
tre="$CARGO_TARGET_DIR/release/tre-cli"
mkdir "$scratch/app"
cp -R "$source_app/src" "$source_app/migrations" "$source_app/slo.json" "$scratch/app"
export TRE_WORKERS="$(bun -e 'console.log(JSON.parse(await Bun.file(process.argv[1]).text()).server.workers)' "$scratch/app/slo.json")"
export TRE_DB_POOL_PER_WORKER="$(bun -e 'console.log(JSON.parse(await Bun.file(process.argv[1]).text()).server.connectionsPerWorker)' "$scratch/app/slo.json")"
"$tre" check "$scratch/app/src/routes"
"$tre" build "$scratch/app/src/routes" "$scratch/app/dist"
"$tre" migrate --file "$scratch/app/migrations/001_catalog.sql"
"$tre" migrate --file "$scratch/app/migrations/001_catalog.sql"
printf 'kernel=%s rust=%s bun=%s driver=%s\n' "$(uname -srmo)" "$(rustc --version)" "$(bun --version)" "$GIONG_DRIVER"
sha256sum "$scratch/app/slo.json"

base="http://127.0.0.1:$port"
"$tre" serve "$scratch/app/dist" "127.0.0.1:$port" >"$scratch/app.log" 2>&1 &
pid=$!
for ((attempt=0; attempt<100; attempt++)); do
  kill -0 "$pid" 2>/dev/null || break
  if curl -fsS --max-time 1 "$base/_tre/ready" -o /dev/null 2>/dev/null; then
    cat "$scratch/app.log"
    result=0
    bun bench/fixtures/pilot-catalog.mjs "$base" "$scratch/app/slo.json" browser || result=1
    bun bench/fixtures/pilot-catalog.mjs "$base" "$scratch/app/slo.json" load "$pid" || result=1
    exit "$result"
  fi
  sleep 0.05
done
cat "$scratch/app.log" >&2
exit 1
