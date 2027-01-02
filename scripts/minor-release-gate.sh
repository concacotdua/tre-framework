#!/usr/bin/env bash
# Tre Framework Minor-Release Quality Gate (Build + Test + Fuzzing + PoW)
set -euo pipefail

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="/tmp/tre-minor-gate-$$"
trap 'rm -rf "$OUT"' EXIT

cd "$ROOT"

echo "=== [1/4] Workspace Build Check ==="
cargo check --locked -q --workspace

echo "=== [2/4] Unit & Integration Tests (Rust + JS) ==="
cargo test --locked -q -p tre-core island
cargo test --locked -q -p tre-ssr zero_js_stream
cargo test --locked -q -p tre-router --lib
cargo test --locked -q -p tre-cli --lib --test cli
cmp packages/core/src/islands.ts crates/tre-bundler/embedded/packages/core/src/islands.ts
node --test packages/core/test/islands.test.mjs
node --test packages/jobs/test/jobs.test.mjs

echo "=== [3/4] Adversarial Security Fuzzing (10,000+ cases) ==="
cargo test --locked -q -p tre-router --test fuzz_security

echo "=== [4/4] End-to-End Smoke (tre test + tre build --docker) ==="
mkdir -p "$OUT"
cargo run --locked -q -p tre-cli -- init "$OUT/minimal" --template minimal
cargo run --locked -q -p tre-cli -- build "$OUT/minimal/src/routes" "$OUT/minimal/dist"
cargo run --locked -q -p tre-cli -- init "$OUT/dots" --template postgres
cargo run --locked -q -p tre-cli -- test "$OUT/dots/src/routes"
cargo run --locked -q -p tre-cli -- build "$OUT/dots/src/routes" "$OUT/dots/dist" --docker

echo ""
echo "=== MINOR RELEASE GATE: 100% PASS ==="
