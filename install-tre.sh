#!/bin/sh
set -eu

case "$(uname -s)/$(uname -m)" in
  Linux/x86_64) target=linux-amd64; download_checksum=sha256sum ;;
  Linux/aarch64|Linux/arm64) target=linux-arm64; download_checksum=sha256sum ;;
  Darwin/arm64) target=darwin-arm64; download_checksum=shasum ;;
  *) printf '%s\n' 'Tre 0.3.0 has archives for Linux AMD64/ARM64 and Apple Silicon macOS.' >&2; exit 1 ;;
esac

version=0.3.0
name="tre-$version-$target"
archive="$name.tar.gz"
base="https://github.com/concacotdua/tre-framework/releases/download/v$version"
destination="${TRE_INSTALL_DIR:-$HOME/.local/bin}"
case "$destination" in /*) ;; *) destination="$PWD/$destination" ;; esac
scratch="$(mktemp -d)"
trap 'rm -r "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

cd "$scratch"
curl -q -fsSL "$base/$archive" -o "$archive"
curl -q -fsSL "$base/$archive.sha256" -o "$archive.sha256"
if [ "$download_checksum" = sha256sum ]; then
  sha256sum -c "$archive.sha256"
else
  shasum -a 256 -c "$archive.sha256"
fi
tar -xzf "$archive"
mkdir -p "$destination"
install -m 0755 "$name/tre" "$destination/tre"
"$destination/tre" --version
printf 'Installed at %s/tre\n' "$destination"
case ":$PATH:" in
  *":$destination:"*) ;;
  *) printf 'Add the install directory to PATH if needed.\n' ;;
esac
