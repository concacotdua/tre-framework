#!/usr/bin/env bash
set -euo pipefail
cd "/stage/$CATALOG_RELEASE"
sha256sum --quiet --strict -c SHA256SUMS
rm -f /tmp/preflight-passed
pause="/control/pause-$CATALOG_REPLICA"
metrics="/control/metrics-$CATALOG_REPLICA"
rm -f "$metrics"
while [[ -e "$pause" ]]; do sleep .05; done
./tre serve app/dist 0.0.0.0:8080 &
pid=$!
stop() { kill -TERM "$pid" 2>/dev/null || true; wait "$pid" || true; }
trap stop EXIT
trap 'exit 0' TERM INT
ready=0
for ((attempt=0; attempt<50; attempt++)); do
  kill -0 "$pid"
  if curl -fsS --max-time 1 http://127.0.0.1:8080/_tre/ready >/dev/null 2>&1; then ready=1; break; fi
  sleep .1
done
[[ "$ready" == 1 ]]
bash /stage/candidate/app/preflight.sh http://127.0.0.1:8080
touch /tmp/preflight-passed
clock_ticks=$(getconf CLK_TCK)

sample() {
  local field value unit rss= peak= stat task nanos wait_nanos uptime total_nanos=0 total_wait_nanos=0
  local throttled_us=-1 group_pressure_us=-1 vm_pressure_us=-1 kind avg10 avg60 avg300 total
  local -a descriptors process_fields
  [[ -r "/proc/$pid/status" && -r "/proc/$pid/stat" ]] || return 0
  stat=$(<"/proc/$pid/stat")
  read -ra process_fields <<<"${stat##*) }"
  while read -r field value unit; do
    case "$field" in
      VmRSS:) rss="$value" ;;
      VmHWM:) peak="$value" ;;
    esac
  done <"/proc/$pid/status"
  [[ -n "$rss" && -n "$peak" ]] || return 0
  for task in /proc/"$pid"/task/*/schedstat; do
    if read -r nanos wait_nanos _ <"$task" 2>/dev/null; then
      total_nanos=$((total_nanos + nanos))
      total_wait_nanos=$((total_wait_nanos + wait_nanos))
    fi
  done
  if [[ -r /sys/fs/cgroup/cpu.stat ]]; then
    while read -r field value; do
      if [[ "$field" == throttled_usec ]]; then throttled_us="$value"; break; fi
    done </sys/fs/cgroup/cpu.stat
  fi
  if [[ -r /sys/fs/cgroup/cpu.pressure ]]; then
    while read -r kind avg10 avg60 avg300 total; do
      if [[ "$kind" == some && "$total" == total=* ]]; then group_pressure_us="${total#total=}"; break; fi
    done </sys/fs/cgroup/cpu.pressure
  fi
  if [[ -r /proc/pressure/cpu ]]; then
    while read -r kind avg10 avg60 avg300 total; do
      if [[ "$kind" == some && "$total" == total=* ]]; then vm_pressure_us="${total#total=}"; break; fi
    done </proc/pressure/cpu
  fi
  read -r uptime _ </proc/uptime
  descriptors=("/proc/$pid/fd/"*)
  printf '%s %s %s %s %s %s %s %s %s %s %s %s %s %s\n' "$pid" "${process_fields[19]}" "$rss" "$peak" "${#descriptors[@]}" \
    "$total_nanos" "$uptime" "${process_fields[11]}" "${process_fields[12]}" "$clock_ticks" "$total_wait_nanos" "$throttled_us" "$group_pressure_us" "$vm_pressure_us" >"$metrics.tmp"
  mv "$metrics.tmp" "$metrics"
}
# Bash can wait on this empty, unlinked FIFO without forking sleep
# twenty times per second. Open it after spawning Tre so it stays in the supervisor.
timer_dir="$(mktemp -d)"
mkfifo "$timer_dir/tick"
exec {timer_fd}<>"$timer_dir/tick"
rm "$timer_dir/tick"
rmdir "$timer_dir"

next_sample=0
while kill -0 "$pid" 2>/dev/null; do
  if [[ -e "$pause" ]]; then
    signal=$(<"$pause")
    if [[ "$signal" == TERM ]]; then kill -TERM "$pid"; else kill -KILL "$pid"; fi
    wait "$pid" || status=$?
    printf '%s\n' "${status:-0}" >"/control/stopped-$CATALOG_REPLICA"
    exit "${status:-0}"
  fi
  if (( SECONDS >= next_sample )); then
    sample
    next_sample=$((SECONDS + 3))
  fi
  IFS= read -r -t .05 -u "$timer_fd" _ || :
done
wait "$pid"
