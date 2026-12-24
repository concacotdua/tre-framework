#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

: "${TRE_DATABASE_URL:?Set TRE_DATABASE_URL to a PostgreSQL database for the streaming probe}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export GIONG_DRIVER="${GIONG_DRIVER:-epoll}"
export TRE_WORKERS=1 TRE_DB_POOL_PER_WORKER=2
port="${TRE_STREAMING_PORT:-8094}"
base="http://127.0.0.1:$port/"
scratch="$(mktemp -d)"
tre_pid=""
wait_for_server() {
  for _ in {1..100}; do
    if ! kill -0 "$tre_pid" 2>/dev/null; then
      local pid="$tre_pid"
      tre_pid=""
      wait "$pid"
      return
    fi
    sleep 0.1
  done
  return 1
}
cleanup() {
  if [[ -n "$tre_pid" ]]; then
    kill "$tre_pid" 2>/dev/null || true
    if ! wait_for_server && [[ -n "$tre_pid" ]]; then
      kill -KILL "$tre_pid" 2>/dev/null || true
      wait "$tre_pid" 2>/dev/null || true
    fi
  fi
  rm -r "$scratch"
}
trap cleanup EXIT

cargo build --locked --release -p tre-cli
cli="$CARGO_TARGET_DIR/release/tre-cli"
routes=examples/tre-demo/streaming/routes
"$cli" check "$routes"
"$cli" build "$routes" "$scratch/dist"
env -u TRE_MCP_ADDR "$cli" serve "$scratch/dist" "127.0.0.1:$port" >"$scratch/tre.log" 2>&1 &
tre_pid=$!

ready=false
for _ in {1..20}; do
  if ! kill -0 "$tre_pid" 2>/dev/null; then break; fi
  if curl --max-time 3 -fsS "${base}?__tre_render=full" -o "$scratch/probe.html" 2>/dev/null &&
     grep -q 'Order history loaded' "$scratch/probe.html"; then
    ready=true
    break
  fi
  sleep 0.2
done
if [[ "$ready" != true ]]; then
  printf 'Streaming fixture did not serve resolved PostgreSQL data\n' >&2
  cat "$scratch/tre.log" >&2
  exit 1
fi

printf 'target=streaming-ssr driver=%s workers=%s pool_per_worker=%s\n' "$GIONG_DRIVER" "$TRE_WORKERS" "$TRE_DB_POOL_PER_WORKER"
if ! bun bench/fixtures/streaming.mjs "$base"; then
  cat "$scratch/tre.log" >&2
  exit 1
fi

if ! python3 - "$port" "$tre_pid" <<'PY'
from http.client import HTTPConnection
import os
import signal
import sys

port, pid = map(int, sys.argv[1:])
connection = HTTPConnection("127.0.0.1", port, timeout=10)
try:
    connection.request("GET", "/", headers={"Connection": "close"})
    response = connection.getresponse()
    assert response.status == 200 and response.chunked
    shell = bytearray()
    while b"View full page" not in shell:
        chunk = response.read1(8192)
        assert chunk, "stream ended before the shell"
        shell.extend(chunk)
    assert b"Order history loaded" not in shell, "history completed before the shutdown probe"
    os.kill(pid, signal.SIGTERM)
    tail = response.read()
    assert b"Order history loaded" in tail and b"</body></html>" in tail, "SIGTERM truncated the stream"
finally:
    connection.close()
PY
then
  cat "$scratch/tre.log" >&2
  exit 1
fi
if ! wait_for_server; then
  printf 'Streaming server did not stop cleanly after SIGTERM\n' >&2
  cat "$scratch/tre.log" >&2
  exit 1
fi
printf 'SIGTERM drained the in-flight SSR response\n'

if ! python3 - "$cli" "$scratch/dist" "$port" "$scratch/tre-db-unavailable.log" <<'PY'
from http.client import HTTPConnection
import os
import socket
import subprocess
import sys
import time

cli, dist, port, logfile = sys.argv[1:]
with socket.socket() as unavailable, open(logfile, "wb") as log:
    # Hold a loopback port without listening so the database connection is refused.
    unavailable.bind(("127.0.0.1", 0))
    db_port = unavailable.getsockname()[1]
    env = {**os.environ, "TRE_DATABASE_URL": f"postgresql://probe@127.0.0.1:{db_port}/probe?sslmode=disable"}
    env.pop("TRE_MCP_ADDR", None)
    process = subprocess.Popen([cli, "serve", dist, f"127.0.0.1:{port}"], env=env, stdout=log, stderr=log)
    try:
        for _ in range(50):
            assert process.poll() is None, "server exited before serving the unavailable-database page"
            connection = HTTPConnection("127.0.0.1", int(port), timeout=5)
            try:
                connection.request("GET", "/")
                response = connection.getresponse()
                body = response.read()
            except ConnectionRefusedError:
                time.sleep(0.1)
                continue
            finally:
                connection.close()
            assert response.status == 200 and b"Streaming order board" in body, response.status
            assert body.count(b"This section is temporarily unavailable.") == 2, body
            assert body.rstrip().endswith(b"</body></html>"), "failed panels truncated the document"
            break
        else:
            raise AssertionError("server did not become ready with PostgreSQL unavailable")
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
                raise
PY
then
  cat "$scratch/tre-db-unavailable.log" >&2
  exit 1
fi
printf 'Unavailable PostgreSQL returned a complete SSR document with both panel fallbacks\n'
