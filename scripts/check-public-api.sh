#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

case "${1:-}" in
  ""|--update) ;;
  *) printf 'Usage: %s [--update]\n' "$0" >&2; exit 2 ;;
esac

snapshot=docs/api
temporary="$(mktemp -d)"
trap 'rm -rf "$temporary"' EXIT
bunx --package typescript@5.9.3 tsc --project scripts/public-api/tsconfig.json \
  --outDir "$temporary" --pretty false
bun - "$temporary" <<'JS'
import { mkdir, writeFile } from "node:fs/promises";
const out = process.argv[2];
const modules = ["auth", "headless", "icons", "live", "motion", "params", "ui"];
const exports = {};
for (const name of modules) {
  const pkg = await Bun.file(`packages/${name}/package.json`).json();
  exports[pkg.name] = pkg.exports;
}
await mkdir(out, { recursive: true });
await writeFile(`${out}/exports.json`, JSON.stringify(exports, null, 2) + "\n");
const glyphs = await Bun.file("packages/icons/glyphs.json").json();
await writeFile(`${out}/icons/names.json`, JSON.stringify(Object.keys(glyphs).sort(), null, 2) + "\n");
JS

if [ "${1:-}" = "--update" ]; then
  mkdir -p "$snapshot"
  # The declarations and export map are generated as a unit.
  find "$snapshot" -type f \( -name '*.d.ts' -o -name 'exports.json' -o -name 'names.json' \) -delete
  cp -R "$temporary/." "$snapshot/"
else
  if ! diff -ru "$snapshot" "$temporary"; then
    printf '%s\n' 'Tre public API changed. Review the compatibility impact before updating docs/api.' >&2
    exit 1
  fi
  printf '%s\n' 'Tre public API declarations and package exports match.'
fi
