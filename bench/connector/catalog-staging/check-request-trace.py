#!/usr/bin/env python3
"""Join bounded client timing samples to HAProxy access logs by probe ID."""

import argparse
from datetime import datetime, timezone
import json
import math
from pathlib import Path
import re
import sys

CAPTURE = re.compile(r"\{([0-9a-f]{12})-(\d{1,8})\}")
ACCESS = re.compile(r"\[([^\]]+)\]\s+\S+ catalog/(\S+) ((?:-?\d+/){4}-?\d+) (\d+) ")
DOCKER_TIMESTAMP = re.compile(r"^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d+)Z ")
CLOCK_TOLERANCE_MS = 10


def require(condition, message):
    if not condition:
        raise ValueError(message)


def validate_sample(sample, origin_ms, window_index, lane, lanes, requests, rate):
    index = sample["requestIndex"]
    require(isinstance(index, int), "request index must be an integer")
    relative = index - window_index * requests
    require(0 <= relative < requests, f"request {index} belongs to a different window")
    slot, turn = divmod(relative, lanes)
    require((turn - slot // 2) % lanes == lane, f"request {index} belongs to a different lane")
    require(math.isclose(sample["dueMs"], origin_ms + index * 1000 / rate,
                         rel_tol=0, abs_tol=.0011), f"request {index} due time differs")
    require(sample["dueMs"] <= sample["wokeMs"], f"request {index} woke before its due time")
    if "reason" in sample:
        require(sample["reason"] in ("in-flight", "window-end", "schedule-deadline") and
                sample["decisionMs"] >= sample["wokeMs"], f"invalid drop trace for {index}")
        if sample["reason"] == "window-end":
            require(sample["decisionMs"] + .001 >= origin_ms + (window_index + 1) * 30000,
                    f"request {index} dropped before the window ended")
    else:
        require(sample["wokeMs"] <= sample["dispatchMs"] <= sample["completeMs"] and
                isinstance(sample["status"], int) and isinstance(sample["ok"], bool),
                f"invalid completion trace for {index}")
    return index


def collect_samples(windows, start):
    origin_ms = start["trace"]["startMs"]
    rate = start["rate"]
    lanes = start["generator"]["lanes"]
    limit = start["generator"]["traceLimit"]
    cutoff = start["generator"]["traceSlowMs"]
    samples, drops, sentinels, clock_offsets = {}, {}, set(), []
    previous_offset = start["trace"]["clockOffsetMs"]
    require(start["generator"]["traceClockMode"] == "window-wall-offset", "missing wall clock calibration")
    for index, window in enumerate(windows):
        require(window["type"] == "soak-window" and window["window"] == index + 1,
                f"invalid window at {index + 1}")
        require(len(window["trace"]) == lanes, f"missing trace lanes in window {index + 1}")
        offset = window["traceClockOffsetMs"]
        require(math.isfinite(previous_offset) and math.isfinite(offset), "invalid wall clock calibration")
        clock_offsets.append((min(previous_offset, offset), max(previous_offset, offset)))
        previous_offset = offset
        requests = window["requests"]
        for lane, (group, counts) in enumerate(zip(window["trace"], window["laneMetrics"])):
            tail, dropped = group["tail"], group["dropped"]
            require(len(tail) == min(group["lateOrFailed"], limit) and
                    counts["errors"] <= group["lateOrFailed"] <= counts["sent"] and
                    len(dropped) == min(counts["dropped"], limit),
                    f"inconsistent trace sample counts in window {index + 1}, lane {lane}")
            if counts["sent"]:
                sentinel = group["sentinel"]
                require(isinstance(sentinel, dict), f"window {index + 1} lane {lane} lacks a sentinel")
                request = validate_sample(sentinel, origin_ms, index, lane, lanes, requests, rate)
                require(request not in sentinels, f"duplicate sentinel {request}")
                sentinels.add(request)
                samples[request] = sentinel
            tail_ids = set()
            for row in tail:
                request = validate_sample(row, origin_ms, index, lane, lanes, requests, rate)
                require(request not in tail_ids and (
                    not row["ok"] or row["completeMs"] - row["dueMs"] >= cutoff - .0011),
                    f"unexpected or duplicate tail sample {request}")
                require(request not in samples or samples[request] == row,
                        f"conflicting sample {request}")
                tail_ids.add(request)
                samples[request] = row
            for row in dropped:
                request = validate_sample(row, origin_ms, index, lane, lanes, requests, rate)
                require(request not in samples and request not in drops,
                        f"conflicting drop {request}")
                drops[request] = row
    return samples, drops, sentinels, clock_offsets


def correlate(rows, access_log, *, direct_log=False):
    start, *windows, end = rows
    require(start["type"] == "soak-start" and end["type"] == "soak-complete" and
            len(windows) == start["expectedWindows"] == end["windows"], "incomplete verification evidence")
    run = start["trace"]["run"]
    require(re.fullmatch(r"[0-9a-f]{12}", run) is not None, "invalid probe run ID")
    samples, drops, sentinels, clock_offsets = collect_samples(windows, start)
    size = start["rate"] * start["durationSeconds"]
    arrivals = bytearray(size)
    per_window = [0] * len(windows)
    joined = {}
    for line in access_log:
        tagged = CAPTURE.search(line)
        if tagged is None or tagged[1] != run:
            continue
        request = int(tagged[2])
        require(request < size and not arrivals[request], f"invalid or duplicate ingress ID {request}")
        require(request not in drops, f"unlaunched request {request} reached ingress")
        arrivals[request] = 1
        per_window[request // (start["rate"] * 30)] += 1
        if request not in samples:
            continue
        access = ACCESS.search(line)
        logged = DOCKER_TIMESTAMP.match(line)
        require(access is not None and (logged is not None or direct_log),
                f"malformed ingress timing for request {request}")
        when = datetime.strptime(access[1], "%d/%b/%Y:%H:%M:%S.%f").replace(tzinfo=timezone.utc)
        timing = list(map(int, access[3].split("/")))
        joined[request] = {
            "requestDateMs": when.timestamp() * 1000,
            "loggedMs": datetime.fromisoformat(logged[1][:26] + "+00:00").timestamp() * 1000 if logged else None,
            "receiveHeadersMs": timing[0],
            "queueMs": timing[1],
            "connectMs": timing[2],
            "backendMs": timing[3],
            "activeMs": timing[4],
            "proxyStatus": int(access[4]),
            "replica": access[2],
        }
    for window, observed in zip(windows, per_window):
        require(window["sent"] - window["errors"] <= observed <= window["sent"],
                f"window {window['window']} ingress count {observed} disagrees with verifier")
    require(sentinels and all(i in joined or not samples[i]["ok"] for i in sentinels),
            "a successful sentinel has no HAProxy record")
    ambiguous = 0
    for request, sample in samples.items():
        if sample["ok"]:
            record = joined.get(request)
            require(record and record["proxyStatus"] == sample["status"] == 200 and
                    record["replica"] in ("replica-a", "replica-b"),
                    f"successful request {request} has no matching HAProxy success")
            lo, hi = clock_offsets[request // (start["rate"] * 30)]
            earliest = sample["dispatchMs"] + lo - CLOCK_TOLERANCE_MS
            latest = sample["completeMs"] + hi + CLOCK_TOLERANCE_MS
            date = record["requestDateMs"]
            ordered = earliest <= date <= latest
            if not ordered:
                # The access record can carry a stale request date across a
                # scheduler stall. Docker's emission timestamp corroborates
                # the match but cannot recover the absolute arrival time.
                require(record["loggedMs"] is not None and date < earliest and
                        earliest <= record["loggedMs"] <= latest and
                        min(record[key] for key in ("receiveHeadersMs", "queueMs", "connectMs",
                                                   "backendMs", "activeMs")) >= 0 and
                        record["activeMs"] <= latest - earliest,
                        f"clock disagreement for request {request}")
                ambiguous += 1
            record["timestampOrder"] = "consistent" if ordered else "ambiguous"
    return {
        "pass": True, "candidate": start["artifacts"]["candidate"], "run": run,
        "windows": len(windows), "ingressRequests": sum(per_window), "sentinels": len(sentinels),
        "joined": len(joined), "droppedSamples": len(drops), "drops": list(drops.values()),
        "ambiguousRequestDates": ambiguous,
        "maxClockOffsetDeltaMs": max(hi - lo for lo, hi in clock_offsets),
        "samples": [{**sample, "sentinel": i in sentinels, "ingress": joined.get(i)}
                    for i, sample in sorted(samples.items())],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("verification", type=Path)
    parser.add_argument("--direct-log", action="store_true", help="HAProxy file without Docker emission timestamps")
    args = parser.parse_args()
    rows = [json.loads(line) for line in args.verification.read_text().splitlines()]
    try:
        print(json.dumps(correlate(rows, sys.stdin, direct_log=args.direct_log)))
    except (ValueError, KeyError, TypeError) as exc:
        sys.exit(str(exc))


if __name__ == "__main__":
    main()
