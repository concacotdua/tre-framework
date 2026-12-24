#!/usr/bin/env python3
"""Compare generator timing with HAProxy request logs for a soak window.

HAProxy timestamps and the verifier's UTC window ends must use the same
clock. The log should include a small margin on both sides of the windows.
This is diagnostic evidence; the independent soak checker owns acceptance.
"""

import argparse
from collections import Counter
from datetime import datetime, timezone
import json
import math
from pathlib import Path
import re


LOG_PATTERN = re.compile(
    r"\[(\d{2}/\w+/\d{4}:\d{2}:\d{2}:\d{2}\.\d+)\] "
    r".*?catalog/(replica-[ab]) ([-\d]+)/([-\d]+)/([-\d]+)/([-\d]+)/([-\d]+) (\d+) "
)


def percentile(values, quantile):
    ordered = sorted(values)
    return ordered[math.ceil(len(ordered) * quantile) - 1]


def analyze(verification, ingress, windows):
    samples = {
        row["window"]: row
        for line in verification.read_text().splitlines()
        if (row := json.loads(line)).get("type") == "soak-window"
    }
    observed = []
    for line in ingress.read_text().splitlines():
        match = LOG_PATTERN.search(line)
        if match is None:
            continue
        received = datetime.strptime(
            match.group(1), "%d/%b/%Y:%H:%M:%S.%f"
        ).replace(tzinfo=timezone.utc).timestamp() * 1000
        # Use successful nonnegative timers for latency quantiles; report all
        # observed statuses separately so failed requests remain visible.
        observed.append(
            (received, int(match.group(6)), int(match.group(7)), int(match.group(8)))
        )

    results = []
    for index in windows:
        sample = samples[index]
        end = datetime.fromisoformat(sample["utc"].replace("Z", "+00:00")).timestamp() * 1000
        group = [row for row in observed if end - 30_000 < row[0] <= end]
        if not group:
            raise ValueError(f"no ingress log entries found for window {index}")
        arrivals = sorted(row[0] for row in group)
        backend = [row[1] for row in group if row[1] >= 0]
        active = [row[2] for row in group if row[2] >= 0]
        if not backend or not active:
            raise ValueError(f"no valid ingress timers in window {index}")
        results.append({
            "window": index,
            "ingressRequests": len(group),
            "statusCounts": dict(Counter(row[3] for row in group)),
            "ingressP95ActiveMs": percentile(active, .95),
            "ingressP99ActiveMs": percentile(active, .99),
            "ingressMaxActiveMs": max(active),
            "backendP99ResponseMs": percentile(backend, .99),
            "backendMaxResponseMs": max(backend),
            "maxObservedArrivalGapMs": round(
                max((b - a for a, b in zip(arrivals, arrivals[1:])), default=0), 3
            ),
            "generatorLaunchP99Ms": sample["launchLagP99Ms"],
            "generatorResponseP99Ms": sample["responseP99Ms"],
            "scheduledP99Ms": sample["p99Ms"],
            "capacityWaits": sample.get("capacityWaits"),
            "cpuUsPerGet": sample["cpuUsPerGet"],
        })
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("verification", type=Path)
    parser.add_argument("ingress", type=Path)
    parser.add_argument("--window", type=int, action="append", required=True)
    args = parser.parse_args()
    print(json.dumps(analyze(args.verification, args.ingress, args.window), indent=2))


if __name__ == "__main__":
    main()
