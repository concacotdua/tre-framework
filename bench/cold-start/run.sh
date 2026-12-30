#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../.."
output="$(mkdir -p "$1" && cd "$1" && pwd)"
revision="$(git rev-parse HEAD)"
giong_revision="$(git rev-parse HEAD:Giong)"
version="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')"
test -z "$(git status --porcelain)"
test "$(git -C Giong rev-parse HEAD)" = "$giong_revision"

python3 - <<'PY'
from pathlib import Path
import re
import tomllib

def read(path):
    return tomllib.loads(Path(path).read_text())

version = read('Giong/Cargo.toml')['package']['version']
pins = read('Cargo.toml')['workspace']['dependencies']
assert all(pins[name]['version'] == f'={version}' for name in pins if name == 'giong' or name.startswith('giong-'))
locked = [crate['version'] for crate in read('Cargo.lock')['package']
          if crate['name'] == 'giong' or crate['name'].startswith('giong-')]
assert locked and set(locked) == {version}, locked
cli_version = re.search(r'RUNTIME_VERSION: &str = "([^"]+)"', Path('crates/tre-cli/src/pin.rs').read_text())[1]
assert cli_version == version, (cli_version, version)
print(f'Gióng {version}: manifest, CLI, submodule and lockfile agree')
PY

scratch="$(mktemp -d)"
image_name="tre-cold-${revision:0:12}"
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch/source/Giong" "$scratch/cli/usr/local/bin" "$scratch/app"
git archive "$revision" | tar -x -C "$scratch/source"
git -C Giong archive "$giong_revision" | tar -x -C "$scratch/source/Giong"
printf 'tre=%s\ngiong=%s\n%s\n' "$revision" "$giong_revision" "$(uname -smr)" > "$output/revision.txt"
docker info --format '{{.OSType}}/{{.Architecture}} {{.ServerVersion}}' >> "$output/revision.txt"

docker build --progress plain --target slim-files --build-arg "TRE_IMAGE_VERSION=$version" \
  -f "$scratch/source/docker/Dockerfile.release" -t "$image_name-cli" "$scratch/source" \
  2>&1 | tee "$output/tre-cli.build.log"
cid="$(docker create "$image_name-cli")"
trap 'docker rm "$cid" >/dev/null; rm -rf "$scratch"' EXIT
docker cp "$cid:/rootfs/usr/local/bin/tre" "$scratch/cli/usr/local/bin/tre"
shasum -a 256 "$scratch/cli/usr/local/bin/tre" | cut -d ' ' -f1 > "$output/tre-cli.sha256"
cp -R "$scratch/source/starters/saas/." "$scratch/app/"
docker run --rm --user "$(id -u):$(id -g)" --volume "$scratch/app:/app" --workdir /app \
  --entrypoint /rootfs/usr/local/bin/tre "$image_name-cli" build --docker \
  2>&1 | tee "$output/tre-app.build.log"
docker build --progress plain --build-context "tre_cli=$scratch/cli" -t "$image_name-tre" "$scratch/app/dist" \
  2>&1 | tee "$output/tre-image.build.log"
docker build --progress plain -t "$image_name-next" bench/cold-start/next-saas \
  2>&1 | tee "$output/next-image.build.log"

python3 bench/cold-start/compare.py "$output" "$image_name-tre" "$image_name-next"
