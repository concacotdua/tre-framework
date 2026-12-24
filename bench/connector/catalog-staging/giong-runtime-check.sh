#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../../.."
root="$PWD"
log_dir="${TRE_RUNTIME_CHECK_LOG_DIR:-$root/target-linux/catalog-staging}"
mkdir -p "$log_dir"
log=$(mktemp "$log_dir/giong-runtime.XXXXXXXX.log")
printf 'Gióng runtime evidence: %s\n' "$log"
exec > >(tee "$log") 2>&1

cd Giong
revision=$(git -c safe.directory="$PWD" rev-parse HEAD)
expected=$(sed -n 's/^giong_revision=//p' "$root/target-linux/catalog-staging/candidate/BUILD_INFO")
[[ "$revision" == "$expected" ]]
[[ -z "$(git -c safe.directory="$PWD" status --porcelain)" ]]
printf 'giong_release=%s\n' "$revision"
uname -smr
rustc --version

failed=0
for driver in epoll io_uring; do
  export GIONG_DRIVER="$driver"
  printf 'runtime_driver=%s\n' "$driver"
  if cargo test --locked --release -p giong --test driver --test blocked --test cancel --test shutdown --test observe \
      -- --test-threads=1; then
    printf 'runtime_result driver=%s pass=true\n' "$driver"
  else
    printf 'runtime_result driver=%s pass=false\n' "$driver"
    failed=1
  fi
  if cargo test --locked --release -p giong-http --all-features --test server --test streaming --test tls \
      -- --test-threads=1; then
    printf 'http_result driver=%s pass=true\n' "$driver"
  else
    printf 'http_result driver=%s pass=false\n' "$driver"
    failed=1
  fi
done
exit "$failed"
