#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$(mkdir -p "${1:?Usage: bash bench/giong-idle/run.sh <output-dir>}" && realpath "$1")"
baseline=76eee11f1376191247337ab3fd85bc8777066611
candidate=d7791af9d869fe096fcc0c8b627dec8c9cb44956
runtime="$root/Giong"
test "$(uname -s)" = Linux
test "$(git -C "$runtime" rev-parse HEAD)" = "$candidate"
ulimit -Sn 32768

scratch="$(mktemp -d)"
trap 'git -C "$runtime" worktree remove --force "$scratch/baseline" 2>/dev/null || true; rm -rf "$scratch"' EXIT
if ! git -C "$runtime" cat-file -e "$baseline^{commit}" 2>/dev/null; then
  git -C "$runtime" fetch --depth=1 origin "$baseline"
fi
git -C "$runtime" worktree add --detach "$scratch/baseline" "$baseline"
fixture="$runtime/bench/results/long-waits/raw"
mkdir -p "$scratch/baseline/bench/results/long-waits/raw/src"
baseline_fixture="$scratch/baseline/bench/results/long-waits/raw"
cp "$fixture/Cargo.toml" "$baseline_fixture/"
cp "$fixture/src/main.rs" "$baseline_fixture/src/"
# Hold the fixture and its external dependencies fixed across both builds.
sed 's/^version = "1\.6\.36"$/version = "1.6.35"/' "$fixture/Cargo.lock" > "$baseline_fixture/Cargo.lock"
cargo build --locked --release --manifest-path "$baseline_fixture/Cargo.toml" --target-dir "$scratch/before"
cargo build --locked --release --manifest-path "$fixture/Cargo.toml" --target-dir "$scratch/after"
cp "$scratch/before/release/bench-raw-wait" "$scratch/giong-1.6.35"
cp "$scratch/after/release/bench-raw-wait" "$scratch/giong-1.6.36"
{
  printf 'tre=%s\nbaseline=%s\ncandidate=%s\n' "$(git -C "$root" rev-parse HEAD)" "$baseline" "$candidate"
  uname -smr
  rustc --version
  (cd "$scratch" && sha256sum giong-1.6.35 giong-1.6.36)
  (cd "$fixture" && sha256sum src/main.rs Cargo.lock)
} > "$out/build-info.txt"

python3 "$root/bench/giong-idle/measure.py" "$scratch/giong-1.6.35" "$scratch/giong-1.6.36" "$out"
