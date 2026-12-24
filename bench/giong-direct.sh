#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a disposable PostgreSQL benchmark database}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export GIONG_DRIVER="${TRE_BENCH_DRIVER:-epoll}"
export TRE_WORKERS=1 TRE_DB_POOL_PER_WORKER=2 TRE_SPIN_BEFORE_PARK_US=0
unset TRE_MCP_ADDR
scratch="$(mktemp -d)"
tre_pid=""
native_pid=""
cleanup() {
  local pid
  for pid in "$tre_pid" "$native_pid"; do
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  done
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-cli -p tre-demo --bin tre-cli --bin giong-direct-bench
cargo build --locked --release --manifest-path bench/Cargo.toml --bin tre-bench
cli="$CARGO_TARGET_DIR/release/tre-cli"
cp -R examples/tre-demo/giong-first/routes "$scratch/routes"
cp -R bench/fixtures/giong-direct/memory "$scratch/routes/memory"
"$cli" build "$scratch/routes" "$scratch/dist"
"$cli" migrate task-board

tre="127.0.0.1:${TRE_DIRECT_TRE_PORT:-8095}"
native="127.0.0.1:${TRE_DIRECT_NATIVE_PORT:-8096}"
"$cli" serve "$scratch/dist" "$tre" >"$scratch/tre.log" 2>&1 &
tre_pid=$!
for ((attempt=0; attempt<50; attempt++)); do
  if curl --max-time 1 -fsS "http://$tre/memory/1" -o "$scratch/reference.html" 2>/dev/null; then break; fi
  if ! kill -0 "$tre_pid" 2>/dev/null; then cat "$scratch/tre.log"; exit 1; fi
  sleep 0.2
done
test -s "$scratch/reference.html"
"$CARGO_TARGET_DIR/release/giong-direct-bench" "$native" "$scratch/reference.html" >"$scratch/native.log" 2>&1 &
native_pid=$!

for target in tre native; do
  pid="$tre_pid"
  if [[ "$target" == native ]]; then pid="$native_pid"; fi
  for ((attempt=0; attempt<50; attempt++)); do
    if curl --max-time 1 -fsS "http://${!target}/tasks/1" -o "$scratch/probe.html" 2>/dev/null; then break; fi
    if ! kill -0 "$pid" 2>/dev/null; then cat "$scratch/$target.log"; exit 1; fi
    sleep 0.2
  done
  cat "$scratch/$target.log"
  for path in /memory/1 /tasks/1; do
    curl --max-time 2 -fsS "http://${!target}$path" -o "$scratch/probe.html"
    for marker in 'Publish release notes' 'Task #' 'Back to tasks' 'href="/"'; do
      if ! grep -qF "$marker" "$scratch/probe.html"; then
        echo "Missing $marker in $target $path" >&2; exit 1
      fi
    done
    echo "target=$target path=$path html_bytes=$(wc -c < "$scratch/probe.html" | tr -d ' ')"
  done
done

for path in /memory/1 /memory/2 /tasks/1 /tasks/2 /tasks/2147483647; do
  for encoding in identity gzip; do
    for target in tre native; do
      curl --max-time 2 -fsS -H "Accept-Encoding: $encoding" -D "$scratch/$target.headers" \
        "http://${!target}$path" -o "$scratch/$target.html"
      awk -F ': ' 'tolower($1) == "content-encoding" {print tolower($2)}' "$scratch/$target.headers" >"$scratch/$target.encoding"
    done
    cmp "$scratch/tre.html" "$scratch/native.html"
    cmp "$scratch/tre.encoding" "$scratch/native.encoding"
    printf 'matched_body=true path=%s accept_encoding=%s sha256=%s\n' "$path" "$encoding" \
      "$(sha256sum "$scratch/tre.html" | cut -d ' ' -f1)"
  done
done

echo "kernel=$(uname -srmo) rust=$(rustc --version) workers=$TRE_WORKERS pool=$TRE_DB_POOL_PER_WORKER"
for run in {1..5}; do
  targets=(tre native)
  if ((run % 2 == 0)); then targets=(native tre); fi
  for path in /memory/1 /tasks/1; do
    for pair in '1 5000' '32 20000'; do
      read -r connections requests <<<"$pair"
      for target in "${targets[@]}"; do
        printf 'run=%s target=%s path=%s ' "$run" "$target" "$path"
        GIONG_DRIVER=epoll "$CARGO_TARGET_DIR/release/tre-bench" client \
          "http://${!target}$path" "$connections" "$requests"
      done
    done
  done
done

for target in tre native; do
  pid="$tre_pid"
  if [[ "$target" == native ]]; then pid="$native_pid"; fi
  awk -v target="$target" '$1 == "VmHWM:" {print "target=" target " peak_server_rss_kib=" $2}' "/proc/$pid/status"
done
