#!/usr/bin/env bash
# Tre Framework Minor-Release Quality Gate (Build + Test + Fuzzing + PoW)
set -euo pipefail

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="/tmp/tre-minor-gate-$$"
trap 'rm -rf "$OUT"' EXIT

cd "$ROOT"

echo "=== [1/4] Workspace Build Check ==="
cargo check -q --workspace

echo "=== [2/4] Unit & Integration Tests (Rust + JS) ==="
cargo test -q -p tre-core island
cargo test -q -p tre-ssr zero_js_stream
cargo test -q -p tre-router --lib
cargo test -q -p tre-cli --lib
node --test packages/core/test/islands.test.mjs
node --test packages/jobs/test/jobs.test.mjs

echo "=== [3/4] Adversarial Security Fuzzing (10,000+ cases) ==="
cargo test -q -p tre-router --test fuzz_security

echo "=== [4/4] End-to-End Smoke (tre test + tre build --docker) ==="
cargo run -q -p tre-cli -- test starters/postgres/src/routes
cargo run -q -p tre-cli -- build starters/postgres/src/routes "$OUT" --docker

echo ""
echo "=== MINOR RELEASE GATE: 100% PASS ==="
