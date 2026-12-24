#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 3 || $# -gt 4 ]]; then
  echo "Usage: $0 <catalog-archive> <cli-archive> <results-dir> [--smoke]" >&2
  exit 64
fi
case "$(uname -s)/$(uname -m)" in
  Linux/x86_64) arch=x64; package_arch=amd64 ;;
  Linux/aarch64) arch=arm64; package_arch=arm64 ;;
  *) echo "Use native AMD64 or ARM64 Linux" >&2; exit 69 ;;
esac
[[ "$(docker info --format '{{.OSType}}/{{.Architecture}}')" == "linux/$(uname -m)" ]]
archive="$(realpath "$1")"
cli="$(realpath "$2")"
mkdir -p "$3"
out="$(realpath "$3")"
case "${4:-}" in
  --smoke) profile=accelerated-smoke; duration=30 ;;
  '') profile=accelerated; duration=18000 ;;
  *) exit 64 ;;
esac

cd "$(dirname "$0")/../../.."
tools=bench/connector/catalog-staging
staging=target-linux/catalog-staging
project="tre-preview-$BASHPID"
export TRE_STAGING_TOOLCHAIN_IMAGE="$project-soak:local"
export TRE_PREVIEW_INGRESS_DIR="$out"
[[ ! -e "$out/ingress.log" && ! -e "$out/ingress.log.gz" ]]
compose=(docker compose -p "$project" -f bench/connector/catalog-staging.compose.yml
         -f "$tools/compose.accelerated.yml")
cleanup() {
  "${compose[@]}" logs --no-color > "$out/services.log" 2>&1 || true
  "${compose[@]}" down --volumes > "$out/cleanup.log" 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

cli_name="$(basename "$cli")"
[[ "$cli_name" == tre-*-linux-"$package_arch".tar.gz ]]
(cd "$(dirname "$cli")" && sha256sum -c "$cli_name.sha256")
cli_hash="$(sha256sum "$cli" | cut -d ' ' -f 1)"
python3 "$tools/prepare.py" --preview "$archive"
grep -Fx "cli_archive_sha256=$cli_hash" "$staging/candidate/BUILD_INFO"
tar -xOf "$cli" "$(basename "$cli" .tar.gz)/tre" | cmp - "$staging/candidate/tre"
digest="$(cat "$staging/candidate/ARCHIVE_SHA256")"
printf '%s\n' "$digest" > "$out/catalog-sha256"
printf '%s\n' "$cli_hash" > "$out/cli-sha256"
uname -smr > "$out/runner.txt"

docker build -f "$tools/Dockerfile.soak" -t "$TRE_STAGING_TOOLCHAIN_IMAGE" "$tools" > "$out/image.log" 2>&1
mkdir "$staging/dense-results"
"${compose[@]}" up -d --no-deps --wait postgres ingress-logs > "$out/compose.log" 2>&1
"${compose[@]}" run --rm --no-deps -T migrate >> "$out/compose.log" 2>&1
"${compose[@]}" up -d --no-deps --wait replica-a replica-b assets >> "$out/compose.log" 2>&1
"${compose[@]}" up -d --no-deps --wait ingress >> "$out/compose.log" 2>&1
curl --fail --silent --show-error --retry 20 --retry-delay 1 --retry-all-errors --max-time 2 \
  --cacert "$staging/tls/cert.pem" --dump-header "$out/ingress-preflight.headers" \
  "https://127.0.0.1:${TRE_CATALOG_STAGING_PORT:-18443}/modules/giong-web" \
  -o /dev/null

status=0
"${compose[@]}" run --rm --no-deps --user "$(id -u):$(id -g)" -T \
  -e "TRE_STAGING_PREVIEW_PROFILE=$profile" -e "TRE_STAGING_SOAK_SECONDS=$duration" \
  -e TRE_STAGING_REQUIRE_GZIP=1 tre-soak > "$out/verifier.log" 2>&1 || status=$?
sleep 2
"${compose[@]}" stop --timeout 5 ingress >> "$out/compose.log" 2>&1
sleep 1
"${compose[@]}" stop --timeout 5 ingress-logs >> "$out/compose.log" 2>&1
gzip -1 "$out/ingress.log"
[[ "$status" == 0 ]] || { tail -n 10 "$out/verifier.log" >&2; exit "$status"; }
result=("$staging"/dense-results/soak.*/verification.jsonl)
[[ "${#result[@]}" == 1 && -f "${result[0]}" ]]
cp "${result[0]}" "$out/verification.jsonl"
python3 "$tools/check-soak.py" "$out/verification.jsonl" --profile "$profile" \
  --architecture "$arch" --candidate-sha256 "$digest" --duration "$duration" \
  --slo "$staging/candidate/app/slo.json" > "$out/acceptance.json"
gzip -dc "$out/ingress.log.gz" | python3 "$tools/check-request-trace.py" --direct-log "$out/verification.jsonl" \
  > "$out/trace.json"
cat "$out/acceptance.json"
