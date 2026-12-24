#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$root"
tools=bench/connector/catalog-staging
target=PILOT_TARGET.json
compose_file=bench/connector/catalog-staging.compose.yml
stage=target-linux/catalog-staging
candidate=archives/candidate/tre-pilot-0.1.0-rc-linux-aarch64.tar.gz
previous=archives/previous/tre-pilot-0.1.0-rc-linux-aarch64.tar.gz

case "${1:-}" in
  ''|--check-only|--soak|--qualify-runner) ;;
  *) echo "Usage: $0 [--check-only | --qualify-runner | --soak]" >&2; exit 64 ;;
esac
durations=(300 3600)
if [[ "${1:-}" == --soak ]]; then durations+=(86400); fi
if [[ "${1:-}" == --qualify-runner ]]; then durations=(1800); fi
python3 - "$target" "$candidate" "$previous" <<'PY'
import hashlib
import json
from pathlib import Path
import sys

target, candidate, previous = map(Path, sys.argv[1:])
profile = json.loads(target.read_text())
files = profile["bundleFiles"]
required = {"run-native.sh", "wake-probe.py", "check-native-evidence.py"}
if not {f"bench/connector/catalog-staging/{name}" for name in required} <= files.keys():
    sys.exit("Native harness and witnesses must be in the frozen bundle")
if files[str(candidate)] != profile["candidateSha256"] or files[str(previous)] != profile["previousSha256"]:
    sys.exit("Archive digests differ from the locked candidate or rollback")
for name, expected in files.items():
    digest = hashlib.sha256()
    with Path(name).open("rb") as file:
        for block in iter(lambda: file.read(1048576), b""):
            digest.update(block)
    if digest.hexdigest() != expected:
        sys.exit(f"Bundle checksum differs: {name}")
print(json.dumps({"candidate": profile["candidateSha256"], "previous": profile["previousSha256"],
                  "verifiedFiles": len(files), "manifestSha256": hashlib.sha256(target.read_bytes()).hexdigest()}))
PY
[[ "${1:-}" != --check-only ]] || exit 0

[[ "$(uname -s)/$(uname -m)" == Linux/aarch64 ]] ||
  { echo "This frozen archive requires an independent Linux ARM64 runner" >&2; exit 69; }
endpoint="${TRE_LINUX_DOCKER_HOST:-unix:///var/run/docker.sock}"
[[ "$endpoint" == unix://* ]] || { echo "Use a local Linux Docker socket" >&2; exit 69; }
docker_args=(docker --host "$endpoint")
platform="$("${docker_args[@]}" info --format '{{.OSType}}/{{.Architecture}} {{.OperatingSystem}} {{.KernelVersion}} {{.NCPU}}')"
case "${platform,,}" in
  *orbstack*|*docker\ desktop*) echo "Use a Linux runner outside the desktop VM" >&2; exit 69 ;;
  linux/aarch64\ *|linux/arm64\ *) ;;
  *) echo "Docker must run on Linux ARM64" >&2; exit 69 ;;
esac
[[ "${platform##* }" -ge 12 ]] || { echo "This profile needs 12 available Linux vCPUs" >&2; exit 69; }

umask 077
mkdir -p evidence
out="$(mktemp -d "$root/evidence/native-preflight.XXXXXX")"
echo "$out"
printf '%s\n' "$platform" > "$out/runner.txt"
python3 - "$target" "$out/affinity.json" <<'PY'
import json
import os
from pathlib import Path
import sys

target, output = map(Path, sys.argv[1:])
cpus = json.loads(target.read_text())["runnerProfile"]["cpus"]
required = {int(cpu) for value in cpus.values() for cpu in value.split(",")}
if not required <= os.sched_getaffinity(0):
    sys.exit("The runner cannot use the vCPUs in the frozen profile")
if required & {1, 2} or not {1, 2} <= os.sched_getaffinity(0):
    sys.exit("The clock witnesses require two available CPUs outside the workload")
output.write_text(json.dumps({"services": {k: {"cpuset": v} for k, v in cpus.items()}}))
PY
while read -r image expected; do
  [[ "$("${docker_args[@]}" image inspect --format '{{.Id}}' "$image")" == "$expected" ]] ||
    { echo "Image missing or different: $image" >&2; exit 69; }
done < <(python3 -c 'import json,sys; print("\n".join(" ".join(pair) for pair in json.load(open(sys.argv[1]))["runnerImages"].items()))' "$target")
(umask 022; python3 "$tools/prepare.py" "$previous" "$candidate")
mkdir "$stage/dense-results"
cp "$target" "$out/target.json"
export TRE_CATALOG_STAGING_PORT="${TRE_CATALOG_STAGING_PORT:-18444}"
project="tre-native-${out##*.}"
compose=("${docker_args[@]}" compose -p "${project,,}" -f "$compose_file" -f "$out/affinity.json")
collector=""
compressor=""
witnesses=()
stop_witnesses() {
  local pid result=0
  for pid in "${witnesses[@]}"; do kill -TERM "$pid" 2>/dev/null || true; done
  for pid in "${witnesses[@]}"; do wait "$pid" || result=1; done
  witnesses=()
  return "$result"
}
cleanup() {
  stop_witnesses || true
  if [[ -n "$collector" ]]; then kill "$collector" 2>/dev/null || true; wait "$collector" 2>/dev/null || true; fi
  if [[ -n "$compressor" ]]; then kill "$compressor" 2>/dev/null || true; wait "$compressor" 2>/dev/null || true; fi
  "${compose[@]}" down --volumes > "$out/cleanup.log" 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"${compose[@]}" up -d --pull never --wait ingress > "$out/compose.log" 2>&1
ingress="$("${compose[@]}" ps -q ingress)"
digest="$(cat "$stage/candidate/ARCHIVE_SHA256")"

for duration in "${durations[@]}"; do
  phase="$out/$duration"
  mkdir "$phase"
  for cpu in 1 2; do
    taskset -c "$cpu" python3 "$tools/wake-probe.py" --label host --seconds "$((duration + 300))" \
      > "$phase/wake-cpu-$cpu.jsonl" &
    witnesses+=("$!")
  done
  for attempt in {1..40}; do
    if [[ -s "$phase/wake-cpu-1.jsonl" && -s "$phase/wake-cpu-2.jsonl" ]]; then break; fi
    sleep .05
  done
  [[ -s "$phase/wake-cpu-1.jsonl" && -s "$phase/wake-cpu-2.jsonl" ]]
  mkfifo "$phase/ingress.pipe"
  gzip -1 < "$phase/ingress.pipe" > "$phase/ingress.log.gz" &
  compressor=$!
  "${docker_args[@]}" logs --timestamps --follow --since 1s "$ingress" > "$phase/ingress.pipe" 2>&1 &
  collector=$!
  status=0
  "${compose[@]}" run --rm --no-deps --pull never --user "$(id -u):$(id -g)" -T \
    -e TRE_STAGING_SOAK_SECONDS="$duration" -e TRE_STAGING_REQUIRE_GZIP=1 tre-soak > "$phase/verifier.log" 2>&1 || status=$?
  sleep 2
  stop_witnesses
  stopped=0
  kill -TERM "$collector" || stopped=$?
  logger_status=0
  wait "$collector" || logger_status=$?
  collector=""
  wait "$compressor"
  compressor=""
  rm "$phase/ingress.pipe"
  [[ "$stopped" == 0 && ( "$logger_status" == 143 || "$logger_status" == 0 ) ]] ||
    { echo "Ingress capture ended unexpectedly in phase $duration" >&2; exit 74; }
  jsonl="$(python3 - "$phase/verifier.log" <<'PY'
import json, re, sys
with open(sys.argv[1]) as stream:
    starts = [row for line in stream if line.startswith("{")
              and (row := json.loads(line)).get("type") == "soak-start"]
if len(starts) != 1 or not re.fullmatch(r"/results/soak\.[A-Za-z0-9]+", starts[0]["output"]):
    sys.exit("Missing or invalid verifier output directory")
print(starts[0]["output"].split("/")[-1])
PY
)"
  cp "$stage/dense-results/$jsonl/verification.jsonl" "$phase/verification.jsonl"
  slo_code=0
  python3 "$tools/check-soak.py" "$phase/verification.jsonl" --candidate-sha256 "$digest" \
    --duration "$duration" --slo "$stage/candidate/app/slo.json" --target "$target" \
    > "$phase/acceptance.json" 2> "$phase/acceptance.stderr" || slo_code=$?
  trace_code=0
  gzip -dc "$phase/ingress.log.gz" | python3 "$tools/check-request-trace.py" "$phase/verification.jsonl" \
    > "$phase/trace.json" 2> "$phase/trace.stderr" || trace_code=$?
  native_code=0
  baseline_args=()
  if [[ -f "$out/rss-baseline.json" ]]; then baseline_args=(--baseline "$out/rss-baseline.json"); fi
  if [[ "$duration" == 300 && "$status" == 0 && "$slo_code" == 0 && "$trace_code" == 0 ]]; then
    baseline_args=(--save-baseline "$out/rss-baseline.json")
  fi
  python3 "$tools/check-native-evidence.py" "$phase" "${baseline_args[@]}" \
    > "$phase/native-evidence.json" 2> "$phase/native-evidence.stderr" || native_code=$?
  printf 'verifier=%s slo=%s trace=%s native=%s\n' "$status" "$slo_code" "$trace_code" "$native_code" | tee "$phase/checks.txt"
  [[ "$status" == 0 && "$slo_code" == 0 && "$trace_code" == 0 && "$native_code" == 0 ]] || exit 1
done
