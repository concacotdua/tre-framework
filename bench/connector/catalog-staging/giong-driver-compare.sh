#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../../.."
export TRE_VERIFICATION_LOG_DIR="$PWD/target-linux/catalog-staging/driver-comparison"
export TRE_PILOT_CAPACITY_RATES=200,1200
export TRE_PILOT_CAPACITY_SECONDS=10
mkdir -p "$TRE_VERIFICATION_LOG_DIR"
[[ -d target-linux/pilot-candidate ]]

fail=0
for driver in epoll io_uring io_uring epoll epoll io_uring; do
  bash bench/connector/run-linux.sh pilot-capacity "$driver" || fail=1
done
(
  cd Giong
  GIONG_DRIVER=epoll cargo test --locked --release -p giong-http --all-features --lib -- --test-threads=1
) 2>&1 | tee "$TRE_VERIFICATION_LOG_DIR/http-unit.log" || fail=1
exit "$fail"
