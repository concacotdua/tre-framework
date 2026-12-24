#!/bin/sh
set -eu

root="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
out="${1:?Usage: sh scripts/build-docs.sh <out-dir>}"
mkdir -p "$out"
cp "$root/docs/site/"*.html "$root/docs/site/docs.css" "$out/"
cp "$root/packages/ui/ui.css" "$out/ui.css"
touch "$out/.nojekyll"
