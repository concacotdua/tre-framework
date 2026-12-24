#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 5 ]]; then
  echo 'Usage: epoll-tail.sh <baseline-tre> <candidate-tre> <tre-bench> <server-cpu> <client-cpu>' >&2
  exit 2
fi
baseline=$(realpath "$1")
candidate=$(realpath "$2")
client=$(realpath "$3")
server_cpu=$4
client_cpu=$5
port=${TRE_TAIL_PORT:-18081}
runs=${TRE_TAIL_RUNS:-9}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
server_pid=""

stop_server() {
  if [[ -n "$server_pid" ]]; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    server_pid=""
  fi
}
trap 'stop_server; rm -rf "$work"' EXIT

"$baseline" build "$root/bench/fixtures/tre" "$work/baseline" >&2
"$candidate" build "$root/bench/fixtures/tre" "$work/candidate" >&2
diff -qr "$work/baseline" "$work/candidate"
url="http://127.0.0.1:$port/"
echo "driver=epoll workers=1 server_cpu=$server_cpu client_cpu=$client_cpu ticks_per_second=$(getconf CLK_TCK)"

for ((run=1; run<=runs; run++)); do
  variants=(baseline candidate spin50)
  for ((position=0; position<3; position++)); do
    variant="${variants[(run+position)%3]}"
    binary="$candidate"
    spin=0
    if [[ $variant == baseline ]]; then binary="$baseline"; fi
    if [[ $variant == spin50 ]]; then spin=50; fi
    env -u TRE_DATABASE_URL -u TRE_REQUIRE_DATABASE -u TRE_MCP_ADDR GIONG_DRIVER=epoll TRE_WORKERS=1 \
      TRE_SPIN_BEFORE_PARK_US="$spin" taskset -c "$server_cpu" "$binary" serve "$work/baseline" "127.0.0.1:$port" >"$work/server.log" 2>&1 &
    server_pid=$!
    ready=false
    for _ in {1..50}; do
      if curl -fsS --max-time 1 "$url" >"$work/index" 2>/dev/null && grep -q 'Resumable Counter' "$work/index"; then ready=true; break; fi
      if ! kill -0 "$server_pid" 2>/dev/null; then break; fi
      sleep 0.1
    done
    if [[ $ready != true ]]; then cat "$work/server.log" >&2; exit 1; fi

    before=$(awk '{print $14+$15}' "/proc/$server_pid/stat")
    result=$(GIONG_DRIVER=epoll taskset -c "$client_cpu" "$client" client "$url" 50 10000)
    after=$(awk '{print $14+$15}' "/proc/$server_pid/stat")
    printf 'round=%d variant=%s spin_us=%d server_cpu_ticks=%d %s\n' "$run" "$variant" "$spin" "$((after-before))" "$result"
    stop_server
  done
done
