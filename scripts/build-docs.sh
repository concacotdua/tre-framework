#!/bin/sh
set -eu

root="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
out="${1:?Usage: sh scripts/build-docs.sh <out-dir>}"
mkdir -p "$out"
cp "$root/docs/site/"*.html "$root/docs/site/"*.css "$root/docs/site/"*.js "$root/docs/site/install-tre.sh" "$out/"
cp -R "$root/docs/site/assets" "$root/docs/site/blog" "$out/"
cp "$root/assets/tre-logo.svg" "$root/assets/tre-logo-on-dark.svg" "$out/assets/"
sed -e 's/width="512" height="512"/width="48" height="48"/' \
    -e 's/viewBox="0 0 512 512"/viewBox="64 64 384 384"/' \
    "$root/assets/tre-logo-on-dark.svg" > "$out/assets/favicon.svg"
cp "$root/LICENSE" "$out/LICENSE"
cp "$root/packages/ui/ui.css" "$out/ui.css"
touch "$out/.nojekyll"
