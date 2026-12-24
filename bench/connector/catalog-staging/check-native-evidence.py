#!/usr/bin/env python3
"""Verify native clock coverage and RSS drift from an already warmed replica."""

import argparse
from datetime import datetime
import json
from pathlib import Path
from statistics import median


REPLICAS = ("replica-a", "replica-b")
MAJOR_STALL_NS = 1_000_000_000
MAX_RSS_DRIFT_MIB = 2
BASELINE_WINDOWS = 5


def read_rows(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def wall_ns(value):
    return round(datetime.fromisoformat(value.replace("Z", "+00:00")).timestamp() * 1e9)


def clock_evidence(path, begin, end):
    first, *rows, last = read_rows(path)
    sampled_until = last["wallNs"] - last["lastSampleAgeNs"]
    if (first["event"] != "start" or last["event"] not in {"stopped", "complete"} or
            not first["wallNs"] <= begin <= end <= sampled_until):
        raise ValueError(f"{path.name} did not cover the full load phase")
    events = [row for row in rows if row["event"] == "late" and
              row["wokeWallNs"] >= begin and row["wokeWallNs"] - row["lagNs"] <= end]
    maximum = max((row["lagNs"] for row in events), default=0)
    return {"coverageSeconds": round((sampled_until - first["wallNs"]) / 1e9, 3),
            "reportingThresholdMs": first["lateThresholdNs"] / 1e6,
            "largestRecordedLateMs": maximum / 1e6,
            "majorStalls": sum(row["lagNs"] >= MAJOR_STALL_NS for row in events)}


def identity(sample):
    return {key: sample[key] for key in ("pid", "startTicks")}


def warmed_baseline(start, windows, end):
    if (start["durationSeconds"] != 300 or end["pass"] is not True or
            len(windows) != 10 or any(window["pass"] is not True for window in windows)):
        raise ValueError("The five-minute qualification must pass before setting the RSS baseline")
    return {
        "candidate": start["artifacts"]["candidate"],
        "capturedAt": end["utc"],
        "windowNumbers": [window["window"] for window in windows[-BASELINE_WINDOWS:]],
        "replicas": {name: {**identity(start["initial"][name]),
                            "rssMiB": median(window["ram"][name]["rssMiB"]
                                             for window in windows[-BASELINE_WINDOWS:])}
                     for name in REPLICAS},
    }


def verify_baseline(baseline, start, last_window):
    if baseline["candidate"] != start["artifacts"]["candidate"] or baseline["windowNumbers"] != list(range(6, 11)):
        raise ValueError("RSS baseline does not match the candidate and the fixed warm-up windows")
    if wall_ns(baseline["capturedAt"]) > wall_ns(start["utc"]):
        raise ValueError("RSS baseline was captured after the phase started")
    delta = {}
    for name in REPLICAS:
        reference = baseline["replicas"][name]
        first = start["initial"][name]
        last = last_window["ram"][name]
        if identity(reference) != identity(first) or identity(reference) != identity(last):
            raise ValueError(f"{name} does not match the warmed process identity")
        delta[name] = round(last["rssMiB"] - reference["rssMiB"], 3)
    return delta


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", type=Path)
    baseline = parser.add_mutually_exclusive_group()
    baseline.add_argument("--baseline", type=Path)
    baseline.add_argument("--save-baseline", type=Path)
    args = parser.parse_args()
    start, *windows, end = read_rows(args.phase / "verification.jsonl")
    if start["type"] != "soak-start" or end["type"] != "soak-complete":
        raise ValueError("Expected complete verifier output")
    begin, finish = wall_ns(start["utc"]), wall_ns(end["utc"])
    clocks = {str(cpu): clock_evidence(args.phase / f"wake-cpu-{cpu}.jsonl", begin, finish) for cpu in (1, 2)}
    delta = None
    if args.baseline:
        delta = verify_baseline(json.loads(args.baseline.read_text()), start, windows[-1])
    passed = all(row["majorStalls"] == 0 for row in clocks.values()) and (
        delta is None or all(value <= MAX_RSS_DRIFT_MIB for value in delta.values()))
    if passed and args.save_baseline:
        reference = warmed_baseline(start, windows, end)
        args.save_baseline.write_text(json.dumps(reference, indent=2) + "\n")
    print(json.dumps({"pass": passed, "candidate": start["artifacts"]["candidate"],
                      "durationSeconds": start["durationSeconds"], "majorStallThresholdMs": MAJOR_STALL_NS / 1e6,
                      "clocks": clocks, "warmedRssDeltaMiB": delta}, indent=2))
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
