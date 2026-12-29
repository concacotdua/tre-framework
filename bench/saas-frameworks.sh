#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
case "${1:-}" in
  ""|--smoke) ;;
  *) echo 'Usage: bash bench/saas-frameworks.sh [--smoke]' >&2; exit 2 ;;
esac

if [[ "$OSTYPE" == darwin* ]]; then default_driver=kqueue; else default_driver=epoll; fi
driver="${TRE_SAAS_DRIVER:-$default_driver}"
case "$driver:$(uname -s)" in
  kqueue:Darwin|epoll:Linux|io_uring:Linux) ;;
  *) echo "Invalid Tre driver for this host: $driver" >&2; exit 2 ;;
esac
tre_port="${TRE_SAAS_TRE_PORT:-18971}"
qwik_port="${TRE_SAAS_QWIK_PORT:-18972}"
for port in "$tre_port" "$qwik_port"; do
  [[ "$port" =~ ^[1-9][0-9]{3,4}$ ]] && (( port <= 65535 )) || { echo 'Use a port from 1000 to 65535' >&2; exit 2; }
done
[[ "$tre_port" != "$qwik_port" ]] || { echo 'Tre and Qwik need different ports' >&2; exit 2; }
for cmd in bun curl; do command -v "$cmd" >/dev/null; done
app_affinity=()
if [[ -n "${TRE_SAAS_APP_CPUSET:-}" || -n "${TRE_SAAS_LOAD_CPU:-}" ]]; then
  [[ "$OSTYPE" == linux* && "${TRE_SAAS_APP_CPUSET:-}" =~ ^[0-9,-]+$ && "${TRE_SAAS_LOAD_CPU:-}" =~ ^[0-9]+$ ]] || {
    echo 'Set a dedicated Linux load CPU and a separate app CPU set together' >&2; exit 2;
  }
  command -v taskset >/dev/null
  app_affinity=(taskset -c "$TRE_SAAS_APP_CPUSET")
fi
tre_db="${TRE_SAAS_DATABASE_URL:-}"
qwik_db="${TRE_SAAS_QWIK_DATABASE_URL:-}"
if [[ -n "$tre_db" || -n "$qwik_db" ]]; then
  [[ -n "$tre_db" && -n "$qwik_db" && "$tre_db" != "$qwik_db" ]] || {
    echo 'Set both SaaS database URLs to separate empty databases' >&2; exit 2;
  }
else
  command -v docker >/dev/null
fi
if [[ -z "${TRE_SAAS_CLI:-}" ]] && ! command -v cargo >/dev/null; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

output="${TRE_SAAS_OUTPUT_DIR:-$root/target/saas-benchmark/$(date -u +%Y%m%dT%H%M%SZ)-$$}"
mkdir -p "$(dirname "$output")"
mkdir "$output"
output="$(cd "$output" && pwd)"
scratch="$(mktemp -d)"
tre_pid=
qwik_pid=
postgres=
cleanup() {
  local pid
  for pid in "$tre_pid" "$qwik_pid"; do
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  done
  if [[ -n "$postgres" ]]; then docker stop -t 3 "$postgres" >/dev/null || true; fi
  rm -r "$scratch"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

echo "Evidence: $output"
if [[ -z "${TRE_SAAS_CLI:-}" ]]; then
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
  cargo build --locked --release -p tre-cli >"$output/tre-compile.log" 2>&1 || {
    tail -40 "$output/tre-compile.log" >&2; exit 1;
  }
  cli="$CARGO_TARGET_DIR/release/tre-cli"
else
  cli="$(realpath "$TRE_SAAS_CLI")"
fi
[[ -x "$cli" ]]
"$cli" init --template saas "$scratch/app" >"$output/tre-init.log"
mkdir -p "$scratch/qwik/src"
base="$root/bench/fixtures/qwik-city"
cp "$base/"{bun.lock,package.json,vite.config.ts} "$scratch/qwik/"
cp "$base/src/"{entry.server.ts,entry.ssr.tsx} "$scratch/qwik/src/"
cp -R "$root/bench/fixtures/qwik-saas/src/." "$scratch/qwik/src/"
cp "$root/packages/ui/ui.css" "$scratch/qwik/src/tre-ui.css"
cp "$scratch/app/src/routes/saas.css" "$scratch/qwik/src/saas.css"
sed 's/Qwik City Task Board/Qwik City SaaS/' "$base/src/entry.server.ts" >"$scratch/qwik/src/entry.server.ts"
(
  cd "$scratch/qwik"
  bun install --frozen-lockfile >"$output/qwik-install.log" 2>&1 || {
    tail -40 "$output/qwik-install.log" >&2; exit 1;
  }
  if [[ "${TRE_SAAS_BROWSERS_READY:-0}" != 1 ]]; then
    if [[ "${1:-}" == --smoke ]]; then set -- chromium; else set -- chromium firefox webkit; fi
    ./node_modules/.bin/playwright install "$@" >"$output/playwright-install.log" 2>&1 || {
      tail -40 "$output/playwright-install.log" >&2; exit 1;
    }
  fi
)
"$cli" doctor --no-js "$scratch/app/src/routes" >"$output/tre-doctor.log" 2>&1 || {
  cat "$output/tre-doctor.log" >&2; exit 1;
}
{ time -p "$cli" build "$scratch/app/src/routes" "$scratch/tre"; } >"$output/tre-build.log" 2>&1 || {
  cat "$output/tre-build.log" >&2; exit 1;
}
(
  cd "$scratch/qwik"
  { time -p bun run build; } >"$output/qwik-build.log" 2>&1 || {
    tail -60 "$output/qwik-build.log" >&2; exit 1;
  }
)

if [[ -z "$tre_db" ]]; then
  postgres="$(docker run --rm -d -e POSTGRES_USER=trebench -e POSTGRES_HOST_AUTH_METHOD=trust \
    -p 127.0.0.1::5432 postgres:17-alpine)"
  for _ in {1..60}; do
    if docker exec "$postgres" pg_isready -q -h 127.0.0.1 -U trebench; then break; fi
    sleep .2
  done
  db_host="$(docker port "$postgres" 5432/tcp)"
  for db in tre_saas qwik_saas; do
    docker exec "$postgres" createdb -U trebench "$db"
  done
  tre_db="postgresql://trebench@$db_host/tre_saas?sslmode=disable"
  qwik_db="postgresql://trebench@$db_host/qwik_saas?sslmode=disable"
fi

TRE_SEED_TRE_DB="$tre_db" TRE_SEED_QWIK_DB="$qwik_db" bun - >"$output/postgres.txt" <<'JS'
import { SQL } from "bun";
const facts = [];
for (const value of [process.env.TRE_SEED_TRE_DB, process.env.TRE_SEED_QWIK_DB]) {
  const url = new URL(value);
  const db = new SQL(value, { max: 1, connectionTimeout: 4 });
  try {
    const [row] = await db`SELECT current_database() AS database, version() AS version,
      (to_regclass('saas_projects') IS NOT NULL OR to_regclass('saas_activity') IS NOT NULL) AS seeded`;
    if (row.seeded) throw new Error("Benchmark requires fresh SaaS databases");
    facts.push({ instance: url.host, ...row });
  } finally {
    await db.close();
  }
}
if (facts[0].instance !== facts[1].instance || facts[0].database === facts[1].database ||
    facts[0].version !== facts[1].version) {
  throw new Error("Use two empty databases on the same PostgreSQL instance");
}
console.log(facts[0].version);
JS
for url in "$tre_db" "$qwik_db"; do
  TRE_DATABASE_URL="$url" GIONG_DRIVER="$driver" "$cli" migrate --file "$scratch/app/migrations/001_saas.sql" >>"$output/seed.log"
  TRE_DATABASE_URL="$url" GIONG_DRIVER="$driver" "$cli" migrate --file bench/fixtures/qwik-saas/seed.sql >>"$output/seed.log"
done
export TRE_DB_POOL_PER_WORKER="${TRE_SAAS_POOL:-2}"
loader_limit="${TRE_SAAS_LOADER_LIMIT:-${TRE_MAX_PENDING_LOADERS_PER_WORKER:-32}}"
tre="http://127.0.0.1:$tre_port"
qwik="http://127.0.0.1:$qwik_port"
env -u TRE_MCP_ADDR -u TRE_LIVE_PG_CHANNEL -u TRE_PROFILE_ROUTES -u TRE_ROUTE_PROFILE TRE_WORKERS=1 GIONG_DRIVER="$driver" \
  TRE_DATABASE_URL="$tre_db" TRE_MAX_PENDING_LOADERS_PER_WORKER="$loader_limit" \
  ${app_affinity[@]+"${app_affinity[@]}"} "$cli" serve "$scratch/tre" "127.0.0.1:$tre_port" >"$output/tre-server.log" 2>&1 &
tre_pid=$!
(
  cd "$scratch/qwik"
  exec env PORT="$qwik_port" ORIGIN="$qwik" TRE_QWIK_DATABASE_URL="$qwik_db" \
    ${app_affinity[@]+"${app_affinity[@]}"} bun server/entry.server.js
) >"$output/qwik-server.log" 2>&1 &
qwik_pid=$!

wait_ready() {
  local base="$1" pid="$2"
  for _ in {1..80}; do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if curl --max-time 1 -fsS "$base/" -o "$scratch/probe.html" 2>/dev/null && grep -Fq 'bench-app-0240' "$scratch/probe.html"; then return; fi
    sleep .25
  done
  echo "No seeded dashboard from $base" >&2
  tail -30 "$output/"{tre,qwik}-server.log >&2
  return 1
}
wait_ready "$tre" "$tre_pid"
grep -Fq "driver=$driver " "$output/tre-server.log" || { echo "Tre did not start with $driver" >&2; exit 1; }
wait_ready "$qwik" "$qwik_pid"

{
  printf 'host=%s\n' "$(uname -smr)"
  printf 'tre=%s\n' "$("$cli" --version)"
  printf 'tre_binary_sha256=%s\n' "$(bun -e 'console.log(new Bun.CryptoHasher("sha256").update(await Bun.file(process.argv[1]).arrayBuffer()).digest("hex"))' "$cli")"
  printf 'tre_checkout=%s\n' "$(git rev-parse HEAD)"
  printf 'giong_checkout=%s\n' "$(git -C Giong rev-parse HEAD)"
  printf 'dirty_tre=%s\n' "$([[ -n "$(git status --porcelain)" ]] && echo true || echo false)"
  printf 'dirty_giong=%s\n' "$([[ -n "$(git -C Giong status --porcelain)" ]] && echo true || echo false)"
  printf 'tre_driver=%s\n' "$driver"
  printf 'bun=%s\n' "$(bun --version)"
  printf 'qwik_city=%s\n' "$(bun -e 'console.log((await Bun.file(process.argv[1]).json()).version)' "$scratch/qwik/node_modules/@builder.io/qwik-city/package.json")"
  printf 'pool_per_worker=%s\n' "$TRE_DB_POOL_PER_WORKER"
  printf 'loader_limit=%s\n' "$loader_limit"
  printf 'pair_order=%s\n' "${TRE_SAAS_PAIR_ORDER:-alternate}"
  printf 'app_cpuset=%s\n' "${TRE_SAAS_APP_CPUSET:-default}"
  printf 'load_cpu=%s\n' "${TRE_SAAS_LOAD_CPU:-default}"
} >"$output/environment.txt"
bun bench/saas-frameworks.mjs "$tre" "$qwik" "$tre_pid" "$qwik_pid" "$scratch" "$output" "${1:-full}"
