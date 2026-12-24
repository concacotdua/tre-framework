#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
  echo 'Usage: bash preflight.sh <candidate-base-url>' >&2
  exit 2
fi

base="${1%/}"
curl_args=(-sS --connect-timeout 2 --max-time 4)
if [[ -n "${TRE_PILOT_CA:-}" ]]; then curl_args+=(--cacert "$TRE_PILOT_CA"); fi

check() {
  local path="$1" expected="$2" result body status
  if ! result=$(curl "${curl_args[@]}" \
      --write-out $'\n%{http_code}' "$base$path"); then
    printf 'Catalog preflight failed: cannot reach %s\n' "$path" >&2
    return 1
  fi
  status="${result##*$'\n'}"
  body="${result%$'\n'*}"
  if [[ "$status" != 200 || "$body" != *"$expected"* ]]; then
    printf 'Catalog preflight failed: %s returned HTTP %s or unexpected content\n' "$path" "$status" >&2
    return 1
  fi
}

check /_tre/ready $'ok\n'
check / 'Build on Gióng'
check '/?q=postgresql' 'Gióng PostgreSQL'
check /modules/giong-web 'When to use it'
printf 'Catalog preflight passed\n'
