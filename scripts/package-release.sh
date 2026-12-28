#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 2 ]]; then
  echo 'Usage: bash scripts/package-release.sh <built-tre-cli> <output-dir>' >&2
  exit 2
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
binary="$(realpath "$1")"
version="$("$binary" --version)"
if [[ ! "$version" =~ ^tre\ ((0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(preview|rc)\.[1-9][0-9]*)?)$ ]]; then
  echo 'Could not read the release version from tre --version' >&2
  exit 1
fi
number="${BASH_REMATCH[1]}"
case "$(uname -s)/$(uname -m)" in
  Linux/aarch64|Linux/arm64) platform=linux; arch=arm64 ;;
  Linux/x86_64) platform=linux; arch=amd64 ;;
  Darwin/arm64) platform=darwin; arch=arm64 ;;
  *) echo 'Unsupported build host for a Tre archive' >&2; exit 2 ;;
esac

name="tre-$number-$platform-$arch"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/licenses/Giong" "$2"
install -m 0755 "$binary" "$stage/$name/tre"
install -m 0644 "$root/docs/INSTALL.md" "$stage/$name/INSTALL.md"
install -m 0644 "$root/LICENSE" "$stage/$name/LICENSE"
install -m 0644 "$root/Giong/LICENSE-MIT" "$stage/$name/licenses/Giong/LICENSE-MIT"
install -m 0644 "$root/Giong/LICENSE-APACHE" "$stage/$name/licenses/Giong/LICENSE-APACHE"
{
  printf '%s\n' "$version"
  printf 'tre_revision=%s\n' "$(git -C "$root" -c safe.directory="$root" rev-parse HEAD)"
  printf 'giong_revision=%s\n' "$(git -C "$root" -c safe.directory="$root" rev-parse HEAD:Giong)"
} > "$stage/$name/BUILD_INFO"
tar -czf "$2/$name.tar.gz" -C "$stage" "$name"
(
  cd "$2"
  if [[ "$platform" == darwin ]]; then
    shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256"
  else
    sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
  fi
)
