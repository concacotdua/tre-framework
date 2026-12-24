#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"
suite="${1:-all}"
driver="${2:-epoll}"
case "$suite" in all|test|workers|streaming|giong-first|compare|dogfood|pilot-release|pilot-capacity) ;; *) echo "Unknown suite: $suite" >&2; exit 2 ;; esac
case "$driver" in
  epoll|io_uring) drivers=("$driver") ;;
  both) drivers=(epoll io_uring) ;;
  *) echo "Unknown driver: $driver" >&2; exit 2 ;;
esac

log_root="${TRE_VERIFICATION_LOG_DIR:-$root/target-linux/verification}"
mkdir -p "$log_root"
if [[ "$suite" == pilot-release ]]; then
  if [[ "$driver" == both ]]; then echo 'Choose one driver for the release soak' >&2; exit 2; fi
  exec 9>"$log_root/.pilot-release.lock"
  flock -n 9 || { echo 'A release soak is already active' >&2; exit 2; }
  export TRE_PILOT_SOAK_SECONDS="${TRE_PILOT_SOAK_SECONDS:-86400}"
  if [[ -z "${TRE_PILOT_PREVIOUS_DIR:-}" && -f "$root/target-linux/pilot-baseline/SHA256SUMS" ]]; then
    export TRE_PILOT_PREVIOUS_DIR="$root/target-linux/pilot-baseline"
  fi
fi
results="$(mktemp -d "$log_root/run.XXXXXXXX")"
summary="$results/summary.tsv"
printf 'driver\tstage\tstatus\texit_code\n' > "$summary"
revision() {
  git -c "safe.directory=$1" -C "$1" rev-parse --verify HEAD 2>/dev/null || printf 'unavailable\n'
}
{
  printf 'suite=%s driver=%s platform=%s\n' "$suite" "$driver" "$(uname -sm)"
  printf 'kernel=%s\nrust=%s\nbun=%s\n' "$(uname -r)" "$(rustc --version)" "$(bun --version)"
  printf 'tre_revision=%s\ngiong_revision=%s\n' "$(revision "$root")" "$(revision "$root/Giong")"
} > "$results/environment.txt"
for lockfile in Cargo.lock bench/Cargo.lock bench/fixtures/{qwik,qwik-city}/bun.lock; do
  if [[ -f "$lockfile" ]]; then sha256sum "$lockfile"; fi
done > "$results/lockfiles.sha256"
printf 'Tre verification logs: %s\n' "$results"

failed=0
run() {
  local driver_label="$1" stage="$2" status
  shift 2
  printf '\n--- %s %s ---\n' "$driver_label" "$stage"
  if "$@" 2>&1 | tee "$results/$driver_label-$stage.log"; then
    printf '%s\t%s\tpassed\t0\n' "$driver_label" "$stage" >> "$summary"
    return 0
  else
    status="$?"
    printf '%s\t%s\tfailed\t%s\n' "$driver_label" "$stage" "$status" >> "$summary"
    failed=1
    return "$status"
  fi
}

compare_ready=false
qwik_city_ready=false
if [[ "$suite" == all || "$suite" == compare ]]; then
  if run setup qwik-install bash -c 'cd bench/fixtures/qwik && bun install --frozen-lockfile'; then
    compare_ready=true
  fi
fi
if [[ "$suite" == all || "$suite" == dogfood || "$suite" == streaming || "$suite" == giong-first || "$suite" == pilot-release ]]; then
  if run setup qwik-city-install bash -c 'cd bench/fixtures/qwik-city && bun install --frozen-lockfile'; then
    qwik_city_ready=true
  fi
fi

for selected in "${drivers[@]}"; do
  export GIONG_DRIVER="$selected" TRE_TEST_DRIVERS="$selected" TRE_BENCH_DRIVER="$selected"
  if [[ "$suite" == pilot-capacity || ( "$suite" == giong-first && "$selected" == epoll ) ]]; then
    capacity_checkout="$root"
    capacity_clean=0
    if [[ -d "$root/target-linux/pilot-candidate" ]]; then
      capacity_checkout="$(cd -P "$root/target-linux/pilot-candidate" && pwd)"
      capacity_clean=1
    fi
    run "$selected" pilot-capacity env TRE_PILOT_ARTIFACT_DIR="$results/$selected-capacity" \
      TRE_PILOT_REQUIRE_CLEAN="$capacity_clean" bash "$capacity_checkout/bench/pilot-staging.sh" capacity || true
  fi
  if [[ "$suite" == pilot-release || ( "$suite" == giong-first && "$selected" == epoll ) || ( "$suite" == all && "$selected" == epoll ) ]]; then
    if "$qwik_city_ready"; then
      if [[ "$suite" == pilot-release ]]; then
        run "$selected" test cargo test --locked --workspace || exit "$failed"
        run "$selected" catalog-coherence bash bench/catalog-cache.sh correctness || exit "$failed"
        run "$selected" giong-matched bash bench/giong-direct.sh || exit "$failed"
        run "$selected" primary-handler env TRE_MARKETPLACE_REPEATS=5 TRE_MARKETPLACE_SCALING_REPEATS=1 bash bench/marketplace-resume.sh || exit "$failed"
        run "$selected" pilot-release env TRE_PILOT_ARTIFACT_DIR="$results/$selected-rc" bash bench/pilot-staging.sh || true
      elif [[ "$suite" == all ]]; then
        run "$selected" pilot-correctness bash bench/pilot-staging.sh correctness || true
      else
        run "$selected" pilot-release env TRE_PILOT_ARTIFACT_DIR="$results/$selected-rc" bash bench/pilot-staging.sh || true
      fi
    else
      printf '%s\tpilot-release\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
    fi
  fi
  if [[ "$suite" == all || "$suite" == test ]]; then
    run "$selected" test cargo test --locked --workspace || true
  fi
  if [[ "$suite" == all || "$suite" == workers ]]; then
    run "$selected" workers python3 bench/verify-workers.py || true
  fi
  if [[ "$suite" == all || "$suite" == streaming ]]; then
    if "$qwik_city_ready"; then
      run "$selected" streaming bash bench/streaming.sh || true
    else
      printf '%s\tstreaming\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
    fi
  fi
  if [[ "$suite" == all || "$suite" == giong-first ]]; then
    if "$qwik_city_ready"; then
      run "$selected" giong-first bash bench/giong-first.sh || true
      if [[ "$suite" == giong-first ]]; then
        run "$selected" pilot-catalog bash bench/pilot-catalog.sh || true
      fi
      run "$selected" notes-regions bash bench/notes-regions.sh || true
      run "$selected" cart-regions bash bench/cart-regions.sh browser || true
      run "$selected" cart-mutations bash bench/cart-regions.sh mutation || true
      run "$selected" catalog-cache bash bench/catalog-cache.sh || true
    else
      printf '%s\tgiong-first\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
      if [[ "$suite" == giong-first ]]; then
        printf '%s\tpilot-catalog\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
      fi
      printf '%s\tnotes-regions\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
      printf '%s\tcart-regions\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
      printf '%s\tcart-mutations\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
      printf '%s\tcatalog-cache\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
    fi
  fi
  if [[ "$suite" == giong-first ]]; then
    run "$selected" cart-regions-bench bash bench/cart-regions.sh benchmark || true
    run "$selected" notes-regions-bench bash bench/notes-regions-bench.sh || true
    run "$selected" giong-direct bash bench/giong-direct.sh || true
  fi
  if [[ "$suite" == compare && "$compare_ready" == true ]]; then
    run "$selected" cart-frameworks bash bench/cart-frameworks.sh || true
  fi
  if [[ "$suite" == all || "$suite" == compare ]]; then
    if "$compare_ready"; then
      run "$selected" compare bash bench/compare.sh || true
    else
      printf '%s\tcompare\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
    fi
  fi
  if [[ "$suite" == all || "$suite" == dogfood ]]; then
    if "$qwik_city_ready"; then
      run "$selected" marketplace-resume bash bench/marketplace-resume.sh || true
      run "$selected" dogfood bash bench/dogfood.sh || true
    else
      printf '%s\tmarketplace-resume\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
      printf '%s\tdogfood\tskipped_setup_failed\t-\n' "$selected" >> "$summary"
    fi
  fi
done

cat "$summary"
exit "$failed"
