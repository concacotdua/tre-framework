#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

case "${1:-quick}" in
    quick) set -- -p tre-compiler -p tre-bundler -p tre-cli --tests ;;
    full) set -- --workspace ;;
    *) printf 'Usage: %s [quick|full]\n' "$0" >&2; exit 2 ;;
esac

if ! command -v cargo >/dev/null && [ -x "$HOME/.cargo/bin/cargo" ]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi

if [ "$(uname -s)" = Darwin ]; then
    export GIONG_DRIVER=kqueue
fi

if [ -z "${TRE_TEST_DATABASE_URL:-}" ]; then
    unset TRE_TEST_DATABASE_URL
    printf '%s\n' 'PostgreSQL integration tests require TRE_TEST_DATABASE_URL for a disposable database.' >&2
fi

./scripts/check-public-api.sh
cargo test --locked "$@"
bun test ./packages
