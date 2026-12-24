#!/usr/bin/env python3
"""Record scheduler delays independently of Bun on the host or in the guest."""

import argparse
import json
from pathlib import Path
import signal
import time

PERIOD_NS = 10_000_000
LATE_NS = 25_000_000
HEARTBEAT_NS = 30_000_000_000


def run_queue_wait_ns():
    try:
        return int(Path("/proc/self/schedstat").read_text().split()[1])
    except (OSError, IndexError, ValueError):
        return None


def sample(label, seconds):
    def record(event, **fields):
        print(json.dumps({"event": event, "label": label, **fields}), flush=True)

    start = time.monotonic_ns()
    end = start + seconds * 1_000_000_000
    due = start + PERIOD_NS
    heartbeat = start + HEARTBEAT_NS
    last_sample = start
    longest = 0
    missed = 0
    stopped = False

    def stop(_number, _frame):
        nonlocal stopped
        stopped = True

    signal.signal(signal.SIGTERM, stop)
    record("start", monotonicNs=start, wallNs=time.time_ns(), durationSeconds=seconds,
           periodNs=PERIOD_NS, lateThresholdNs=LATE_NS, runQueueWaitNs=run_queue_wait_ns())
    while due <= end and not stopped:
        woke = time.monotonic_ns()
        while woke < due:
            time.sleep((due - woke) / 1_000_000_000)
            woke = time.monotonic_ns()
        lag = woke - due
        last_sample = woke
        skipped = lag // PERIOD_NS
        longest = max(longest, lag)
        missed += skipped
        if lag >= LATE_NS:
            record("late", dueMonotonicNs=due, wokeMonotonicNs=woke, wokeWallNs=time.time_ns(),
                   lagNs=lag, skippedTicks=skipped, runQueueWaitNs=run_queue_wait_ns())
        if woke >= heartbeat:
            record("heartbeat", monotonicNs=woke, wallNs=time.time_ns(), maxLagNs=longest,
                   missedTicks=missed, runQueueWaitNs=run_queue_wait_ns())
            heartbeat = start + ((woke - start) // HEARTBEAT_NS + 1) * HEARTBEAT_NS
        due += PERIOD_NS * (skipped + 1)
    finished = time.monotonic_ns()
    record("stopped" if stopped else "complete", monotonicNs=finished, wallNs=time.time_ns(),
           lastSampleAgeNs=finished - last_sample, maxLagNs=longest, missedTicks=missed,
           runQueueWaitNs=run_queue_wait_ns())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--label", choices=("host", "guest"), required=True)
    parser.add_argument("--seconds", type=int, required=True)
    args = parser.parse_args()
    if args.seconds <= 0:
        parser.error("--seconds must be positive")
    sample(args.label, args.seconds)
