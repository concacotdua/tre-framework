#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

mode="${1:-full}"
case "$mode" in full|correctness|smoke|capacity) ;; *) echo 'Expected full, correctness, smoke or capacity' >&2; exit 2 ;; esac

migration_url="${TRE_TEST_DATABASE_URL:-${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable pilot database}}"
export TRE_DATABASE_URL="${TRE_PILOT_RUNTIME_DATABASE_URL:-$migration_url}"
export TRE_REQUIRE_DATABASE=1
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
unset TRE_SPIN_BEFORE_PARK_US
port="${TRE_PILOT_STAGING_PORT:-8120}"
[[ "$port" =~ ^[1-9][0-9]*$ && "$port" -lt 65531 ]] || { echo 'Invalid TRE_PILOT_STAGING_PORT' >&2; exit 2; }
current=$((port + 1))
candidate=$((port + 2))
fault=$((port + 3))
bridge=$((port + 4))
duration="${TRE_PILOT_SOAK_SECONDS:-300}"
[[ "$duration" =~ ^[1-9][0-9]{0,4}$ && "$duration" -le 86400 ]] || { echo 'Invalid TRE_PILOT_SOAK_SECONDS' >&2; exit 2; }
previous="${TRE_PILOT_PREVIOUS_DIR:-}"
output="${TRE_PILOT_ARTIFACT_DIR:-}"
if [[ ( "$mode" == capacity || "$mode" == smoke ) && -z "$output" ]]; then
  echo 'Set TRE_PILOT_ARTIFACT_DIR for the candidate archive' >&2
  exit 2
fi
scratch="$(mktemp -d)"
pids=()
cleanup() {
  local status=$?
  if [[ "$status" != 0 ]]; then
    for name in current candidate fault proxy; do
      if [[ -f "$scratch/$name.log" ]]; then tail -10 "$scratch/$name.log" >&2; fi
    done
  fi
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  chmod -R u+w "$scratch" || true
  rm -rf "$scratch"
}
trap cleanup EXIT

wait_ready() {
  local pid="$1" origin_port="$2"
  for ((attempt=0; attempt<100; attempt++)); do
    kill -0 "$pid" 2>/dev/null || break
    if curl -fsS --max-time 1 "http://127.0.0.1:$origin_port/_tre/ready" -o /dev/null 2>/dev/null; then return 0; fi
    sleep .05
  done
  return 1
}

if [[ "$mode" != correctness && -n "$output" ]]; then
  if [[ "${TRE_PILOT_REQUIRE_CLEAN:-0}" == 1 ]]; then
    [[ -z "$(git -c safe.directory="$PWD" status --porcelain --untracked-files=all)" ]]
    [[ -z "$(git -C Giong -c safe.directory="$PWD/Giong" status --porcelain --untracked-files=all)" ]]
    [[ "$(git -C Giong -c safe.directory="$PWD/Giong" rev-parse HEAD)" == \
       "$(git -c safe.directory="$PWD" rev-parse HEAD:Giong)" ]]
  fi
  git -c safe.directory="$PWD" ls-files -z --cached --others --exclude-standard -- \
    Cargo.lock Cargo.toml crates packages apps/giong-catalog | LC_ALL=C sort -zu | xargs -0 sha256sum > "$scratch/SOURCE_SHA256SUMS"
  {
    printf 'tre_head=%s\n' "$(git -c safe.directory="$PWD" rev-parse HEAD)"
    printf 'giong_revision=%s\n' "$(git -C Giong -c safe.directory="$PWD/Giong" rev-parse HEAD)"
    printf 'driver=%s\n' "$GIONG_DRIVER"
    git -c safe.directory="$PWD" status --porcelain --untracked-files=all
  } > "$scratch/BUILD_INFO"
fi

if [[ -n "${TRE_PILOT_CLI_ARCHIVE_DIR:-}" ]]; then
  cli_dir="$TRE_PILOT_CLI_ARCHIVE_DIR"
  cli_archives=("$cli_dir"/tre-*-linux-*.tar.gz)
  [[ ${#cli_archives[@]} == 1 && -f "${cli_archives[0]}" ]]
  cli_name="$(basename "${cli_archives[0]}" .tar.gz)"
  (cd "$cli_dir" && sha256sum --strict -c "$cli_name.tar.gz.sha256")
  tar -xzf "${cli_archives[0]}" -C "$scratch" --no-same-owner --no-same-permissions
  installed="$scratch/$cli_name"
  grep -Fx "tre_revision=$(git -c safe.directory="$PWD" rev-parse HEAD)" "$installed/BUILD_INFO"
  grep -Fx "giong_revision=$(git -C Giong -c safe.directory="$PWD/Giong" rev-parse HEAD)" "$installed/BUILD_INFO"
  tre="$installed/tre"
  if [[ -f "$scratch/BUILD_INFO" ]]; then
    printf 'cli_archive_sha256=%s\n' "$(sha256sum "${cli_archives[0]}" | cut -d ' ' -f 1)" >> "$scratch/BUILD_INFO"
  fi
else
  cargo build --locked --release -p tre-cli
  tre="$CARGO_TARGET_DIR/release/tre-cli"
  if [[ -f "$scratch/BUILD_INFO" ]]; then rustc --version >> "$scratch/BUILD_INFO"; fi
fi
app="$scratch/app"
mkdir "$app"
cp -R apps/giong-catalog/src apps/giong-catalog/migrations apps/giong-catalog/slo.json apps/giong-catalog/preflight.sh "$app"
legacy="$scratch/legacy"
mkdir "$legacy"
read -r TRE_WORKERS TRE_DB_POOL_PER_WORKER < <(bun -e '
const {server} = await Bun.file(process.argv[1]).json();
console.log(server.workers, server.connectionsPerWorker);
' "$app/slo.json")
export TRE_WORKERS TRE_DB_POOL_PER_WORKER
if [[ "$mode" == capacity ]]; then
  total_pool=$((TRE_DB_POOL_PER_WORKER * TRE_WORKERS))
  if (( total_pool < 2 || total_pool % 2 != 0 )); then
    echo 'Capacity needs an even connection budget across two replicas' >&2
    exit 2
  fi
  export TRE_WORKERS=1 TRE_DB_POOL_PER_WORKER=$((total_pool / 2))
  printf 'replicas=2 workers_per_replica=1 pool_per_replica=%s pool_total=%s\n' "$TRE_DB_POOL_PER_WORKER" "$total_pool"
fi
"$tre" check "$app/src/routes"
"$tre" build "$app/src/routes" "$app/dist"
if [[ "$mode" == smoke && "${TRE_PILOT_VERIFY_MISSING_SCHEMA:-0}" == 1 ]]; then
  "$tre" serve "$app/dist" "127.0.0.1:$fault" >"$scratch/fault.log" 2>&1 &
  empty_schema_pid=$!
  pids+=("$empty_schema_pid")
  wait_ready "$empty_schema_pid" "$fault"
  if bash "$app/preflight.sh" "http://127.0.0.1:$fault" >"$scratch/preflight-failure.log" 2>&1; then
    echo 'Catalog preflight accepted an unmigrated database' >&2
    exit 1
  fi
  grep -F 'Catalog preflight failed: / returned HTTP' "$scratch/preflight-failure.log"
  kill "$empty_schema_pid"
  wait "$empty_schema_pid" || true
  pids=()
fi
TRE_DATABASE_URL="$migration_url" "$tre" migrate --file "$app/migrations/001_catalog.sql"
current_binary="$scratch/tre"
current_dist="$legacy/dist"
export TRE_PILOT_PREVIOUS_KIND=synthetic
if [[ "$mode" == capacity || "$mode" == smoke ]]; then
  current_dist="$app/dist"
  export TRE_PILOT_PREVIOUS_KIND=same-candidate
elif [[ -n "$previous" ]]; then
  archives=("$previous"/tre-pilot-*-linux-"$(uname -m)".tar.gz)
  [[ ${#archives[@]} == 1 && -f "${archives[0]}" ]]
  (cd "$previous" && sha256sum --strict -c SHA256SUMS)
  tar -xzf "${archives[0]}" -C "$legacy" --no-same-owner --no-same-permissions
  (cd "$legacy" && sha256sum --strict -c SHA256SUMS && ./tre --version)
  current_binary="$legacy/tre"
  current_dist="$legacy/app/dist"
  export TRE_PILOT_PREVIOUS_KIND=archive
  if cmp -s "$tre" "$current_binary"; then echo 'Previous CLI is identical to candidate' >&2; exit 1; fi
  sha256sum "${archives[0]}"
else
  cp -R "$app/src" "$legacy/src"
  bun -e '
    const file = Bun.file(process.argv[1]);
    const original = await file.text();
    const updated = original.replace("noteHidden.value = !noteHidden.value", "noteHidden.value = false");
    if (updated === original) throw new Error("Previous-generation QRL was not changed");
    await Bun.write(file, updated);
  ' "$legacy/src/routes/modules/[slug].tsx"
  "$tre" build "$legacy/src/routes" "$current_dist"
fi

current_generation="$(basename "$current_dist/_tre/releases/"*)"
candidate_generation="$(basename "$app/dist/_tre/releases/"*)"
mkdir "$scratch/assets"
cp -R "$current_dist/_tre/releases/"* "$scratch/assets/"
export TRE_PILOT_DISTINCT_ASSETS=1
if [[ "$current_generation" == "$candidate_generation" ]]; then
  diff -qr "$current_dist/_tre/releases/$current_generation" "$app/dist/_tre/releases/$candidate_generation"
  export TRE_PILOT_DISTINCT_ASSETS=0
else
  cp -R "$app/dist/_tre/releases/"* "$scratch/assets/"
fi
candidate_checksums="$scratch/SHA256SUMS"
cp "$tre" "$scratch/tre"
(cd "$scratch"; find app/dist app/migrations -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum; sha256sum tre app/slo.json app/preflight.sh) > "$candidate_checksums"
chmod -R a-w "$current_dist" "$app/dist" "$scratch/assets" "$scratch/tre" "$current_binary"

candidate_binary="$scratch/tre"
candidate_dist="$app/dist"
preflight="$app/preflight.sh"
if [[ "$mode" != correctness && -n "$output" ]]; then
  mkdir -p "$output"
  sha256sum --quiet -c "$scratch/SOURCE_SHA256SUMS"
  printf 'candidate_generation=%s\n' "$candidate_generation" >> "$scratch/BUILD_INFO"
  ldd --version | sed -n '1p' >> "$scratch/BUILD_INFO"
  archive="tre-pilot-0.1.0-rc-linux-$(uname -m).tar.gz"
  tar -czf "$output/$archive" -C "$scratch" \
    tre app/dist app/slo.json app/migrations app/preflight.sh SHA256SUMS BUILD_INFO SOURCE_SHA256SUMS
  (cd "$output"; sha256sum "$archive" | tee SHA256SUMS)
  mkdir "$scratch/verify"
  tar -xzf "$output/$archive" -C "$scratch/verify"
  (cd "$scratch/verify"; sha256sum --strict -c SHA256SUMS; ./tre --version)
  candidate_binary="$scratch/verify/tre"
  candidate_dist="$scratch/verify/app/dist"
  preflight="$scratch/verify/app/preflight.sh"
  chmod -R a-w "$candidate_binary" "$candidate_dist"
  printf 'pilot_archive_frozen=%s\n' "$output/$archive"
fi

export TRE_PILOT_CA="$scratch/pilot.crt"
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=tre-pilot-local \
  -addext subjectAltName=IP:127.0.0.1 -keyout "$scratch/pilot.key" -out "$TRE_PILOT_CA" \
  2>"$scratch/tls.log" || { cat "$scratch/tls.log" >&2; exit 1; }
export TRE_PILOT_CERT_SPKI="$(openssl x509 -in "$TRE_PILOT_CA" -pubkey -noout | \
  openssl pkey -pubin -outform DER | openssl dgst -sha256 -binary | openssl base64 -A)"

start_origin() {
  local name="$1" origin_port="$2" profile="$3" database_url="$4" dist="$5" binary="${6:-$scratch/tre}" pid
  TRE_DATABASE_URL="$database_url" TRE_PROFILE_ROUTES="$profile" \
    "$binary" serve "$dist" "127.0.0.1:$origin_port" >"$scratch/$name.log" 2>&1 &
  pid=$!
  pids+=("$pid")
  wait_ready "$pid" "$origin_port" || return 1
  if [[ "$name" != fault ]]; then bash "$preflight" "http://127.0.0.1:$origin_port" || return 1; fi
  origin_pid="$pid"
  head -1 "$scratch/$name.log"
}

profile=0
if [[ "$mode" == full ]]; then profile=1; fi
if [[ "$mode" == capacity || "$mode" == smoke ]]; then
  current_binary="$candidate_binary"
  current_dist="$candidate_dist"
fi
start_origin current "$current" 0 "$TRE_DATABASE_URL" "$current_dist" "$current_binary"
current_pid="$origin_pid"
control="$scratch/control.sock"
bun bench/fixtures/pilot-staging-proxy.mjs "$port" "$control" "$bridge" "$current" "$candidate" "$fault" \
  "$TRE_PILOT_CA" "$scratch/pilot.key" "$scratch/assets" >"$scratch/proxy.log" 2>&1 &
pids+=("$!")
base="https://127.0.0.1:$port"
for ((attempt=0; attempt<100; attempt++)); do
  if [[ -S "$control" ]] && curl --cacert "$TRE_PILOT_CA" -fsS --max-time 1 "$base/_tre/ready" -o /dev/null 2>/dev/null; then break; fi
  sleep .05
done
[[ -S "$control" ]]
curl --cacert "$TRE_PILOT_CA" -fsS --max-time 1 "$base/_tre/ready" -o /dev/null
start_origin candidate "$candidate" 0 "$TRE_DATABASE_URL" "$candidate_dist" "$candidate_binary"
candidate_pid="$origin_pid"
if [[ "$mode" == capacity || "$mode" == smoke ]]; then
  curl -fsS --unix-socket "$control" -X POST http://localhost/origin/pool -o /dev/null
  bash "$preflight" "$base"
  if [[ "$mode" == capacity ]]; then
    bun bench/fixtures/pilot-capacity.mjs "$base" "$scratch/verify/app/slo.json" "$current_pid" "$candidate_pid"
  fi
  (cd "$scratch/verify" && sha256sum --quiet -c SHA256SUMS)
  printf 'pilot_archive_verified=%s\n' "$output/$archive"
  exit 0
fi
bridged_database="$(bun -e 'const url = new URL(process.env.TRE_DATABASE_URL); url.hostname = "127.0.0.1"; url.port = process.argv[1]; console.log(url.href);' "$bridge")"
start_origin fault "$fault" "$profile" "$bridged_database" "$app/dist"
fault_pid="$origin_pid"

# Each origin lacks the other release locally. The front-door asset store retains both.
for pair in "$current:$candidate_generation" "$candidate:$current_generation"; do
  origin="${pair%%:*}"
  generation="${pair#*:}"
  if [[ "$TRE_PILOT_DISTINCT_ASSETS" == 1 ]]; then
    [[ "$(curl -sS -w '%{http_code}' -o /dev/null "http://127.0.0.1:$origin/_tre/releases/$generation/kernel.js")" == 404 ]]
  fi
  curl --cacert "$TRE_PILOT_CA" -fsS "$base/_tre/releases/$generation/kernel.js" -o /dev/null
done

printf 'kernel=%s rust=%s bun=%s driver=%s soak_seconds=%s\n' "$(uname -srmo)" "$(rustc --version)" "$(bun --version)" "$GIONG_DRIVER" "$duration"
sha256sum "$app/slo.json"
printf 'previous=%s distinct_assets=%s current=%s candidate=%s tls=true\n' "$TRE_PILOT_PREVIOUS_KIND" "$TRE_PILOT_DISTINCT_ASSETS" "$current_generation" "$candidate_generation"
if [[ "$mode" == full ]]; then
  curl -fsS --unix-socket "$control" -X POST http://localhost/origin/fault -o /dev/null
  bun bench/fixtures/pilot-catalog.mjs "$base" "$app/slo.json" profile-load "$fault_pid" 3
  bun bench/fixtures/pilot-staging-check.mjs profile "$scratch/fault.log"
fi
bun bench/fixtures/pilot-staging-check.mjs outage "$base" "$control"
bun bench/fixtures/pilot-staging-check.mjs blackhole "$base" "$control"
bun bench/fixtures/pilot-staging-check.mjs rollout "$base" "$control"
curl -fsS --unix-socket "$control" -X POST http://localhost/origin/candidate -o /dev/null
if [[ "$mode" == full ]]; then
  bun bench/fixtures/pilot-catalog.mjs "$base" "$app/slo.json" browser
  bun bench/fixtures/pilot-catalog.mjs "$base" "$app/slo.json" soak "$candidate_pid" "$duration"
else
  bun bench/fixtures/pilot-catalog.mjs "$base" "$app/slo.json" browser-correctness
  bun bench/fixtures/pilot-catalog.mjs "$base" "$app/slo.json" profile-load "$candidate_pid" 1
fi
(cd "$scratch" && sha256sum --quiet -c SHA256SUMS)

if [[ "$mode" == full && -n "${TRE_PILOT_ARTIFACT_DIR:-}" ]]; then
  (cd "$scratch/verify" && sha256sum --quiet -c SHA256SUMS)
  printf 'pilot_archive_verified=%s\n' "$output/$archive"
fi
