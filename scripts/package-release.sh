#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 2 || "$(uname -s)" != Linux ]]; then
  echo 'Usage on Linux: bash scripts/package-release.sh <built-tre-cli> <output-dir>' >&2
  exit 2
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
binary="$(realpath "$1")"
version="$("$binary" --version)"
if [[ ! "$version" =~ ^tre\ ((0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-preview\.[1-9][0-9]*)?)$ ]]; then
  echo 'Could not read the release version from tre --version' >&2
  exit 1
fi
number="${BASH_REMATCH[1]}"
case "$(uname -m)" in
  aarch64|arm64) arch=arm64 ;;
  x86_64) arch=amd64 ;;
  *) echo 'Unsupported Linux architecture' >&2; exit 2 ;;
esac

name="tre-$number-linux-$arch"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name" "$2"
install -m 0755 "$binary" "$stage/$name/tre"
install -m 0644 "$root/docs/INSTALL.md" "$stage/$name/INSTALL.md"
install -m 0644 "$root/LICENSE" "$stage/$name/LICENSE"
install -D -m 0644 "$root/Giong/LICENSE-MIT" "$stage/$name/licenses/Giong/LICENSE-MIT"
install -D -m 0644 "$root/Giong/LICENSE-APACHE" "$stage/$name/licenses/Giong/LICENSE-APACHE"
{
  printf '%s\n' "$version"
  printf 'tre_revision=%s\n' "$(git -C "$root" -c safe.directory="$root" rev-parse HEAD)"
  printf 'giong_revision=%s\n' "$(git -C "$root" -c safe.directory="$root" rev-parse HEAD:Giong)"
} > "$stage/$name/BUILD_INFO"
tar -czf "$2/$name.tar.gz" -C "$stage" "$name"
(cd "$2" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
