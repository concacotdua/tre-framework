#!/usr/bin/env python3
"""Validate the completed HAProxy soak evidence for an exact candidate archive."""

import argparse
from datetime import datetime
import hashlib
import json
import math
from pathlib import Path
import re
import sys

EXPECTED_RATE = 200
PREVIEW_RATE = 300
PREVIEW_DURATIONS = {"accelerated": 18000, "accelerated-smoke": 30}
WINDOW_SECONDS = 30
REPLICAS = {"replica-a", "replica-b"}
CHECKS = {"continuous", "offeredLoad", "errors", "latency", "bothReplicas", "sameProcesses", "memory", "cpu"}
DEFAULT_SLO = Path(__file__).resolve().parents[3] / "apps/giong-catalog/slo.json"
PEAK_RSS_LIMIT_MIB = 16
MAX_SCHEDULE_LAG_MS = 2000


def require(condition, message):
    if not condition:
        raise ValueError(message)


def timestamp(value):
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def check(rows, digest, duration, slo, target=None, *, profile=None, architecture=None):
    count = duration // WINDOW_SECONDS
    require(profile is None or (profile in PREVIEW_DURATIONS and
            duration == PREVIEW_DURATIONS[profile] and architecture in ("arm64", "x64") and target is None),
            "preview load profile has an invalid duration, target or architecture")
    expected_rate = PREVIEW_RATE if profile else EXPECTED_RATE
    require(slo["arrivalsPerSecond"] == EXPECTED_RATE and slo["durationSeconds"] == WINDOW_SECONDS,
            "Catalog SLO does not match the soak load plan")
    require(len(rows) == count + 2, f"expected start, {count} windows, and terminal result")
    start, *samples, end = rows
    require(start["type"] == "soak-start" and end["type"] == "soak-complete", "missing terminal soak-complete")
    require(start["artifacts"]["candidate"] == digest, "candidate SHA-256 does not match")
    require(start.get("profile") == profile and start["rate"] == expected_rate and
            start["expectedWindows"] == count, "load plan differs")
    require(start["durationSeconds"] == end["durationSeconds"] == duration, "duration differs")
    require(end["elapsedSeconds"] >= duration and
            (timestamp(end["utc"]) - timestamp(start["expectedEnd"])).total_seconds() >= -2,
            "run ended before the expected duration")
    topology = start["topology"]
    if profile:
        require(isinstance(topology, dict) and topology["arch"] == architecture and
                set(start["artifacts"]) == {"candidate"}, "preview did not use the requested native candidate")
    if isinstance(topology, str):
        require(topology == "HAProxy TLS, 2 ARM64 epoll replicas, 1 PostgreSQL connection per worker", "topology differs")
    else:
        require(topology["ingress"] == "HAProxy TLS" and topology["driver"] == "epoll" and
                topology["replicas"] == 2 and topology["databaseConnectionsPerWorker"] == 1 and
                topology["arch"] in ("arm64", "x64"), "topology differs")
    if target is not None:
        require(digest == target["candidateSha256"], "candidate SHA-256 does not match the pilot target")
        require(start["artifacts"]["previous"] == target["previousSha256"],
                "rollback archive SHA-256 does not match the pilot target")
        require(topology == target["topology"], "topology does not match the pilot target")
        if "haproxySha256" in target:
            require(start.get("ingressConfigSha256") == target["haproxySha256"],
                    "ingress configuration does not match the pilot target")
        if "generator" in target:
            require(start.get("generator") == target["generator"] and
                    start["generator"]["inFlightLimit"] == 32 and
                    start["generator"]["maxScheduleLagMs"] == MAX_SCHEDULE_LAG_MS,
                    "load generator does not match the frozen source and scheduling plan")
    lanes = target.get("generator", {}).get("lanes") if target is not None else None
    if lanes is not None:
        require(lanes == 2 and target["generator"]["laneInFlightLimit"] * lanes == 32,
                "arrival lane capacity differs from the original global bound")
    require(set(start["initial"]) == REPLICAS, "missing initial replica counters")
    require(end["windows"] == count, "terminal window count differs")

    previous = timestamp(start["utc"])
    previous_counters = start["initial"]
    peak_limit = min(PEAK_RSS_LIMIT_MIB, slo["maxAppPeakRssMiB"])
    worst_launch_ms = worst_response_ms = 0
    for index, sample in enumerate(samples, start=1):
        require(sample["type"] == "soak-window" and sample["window"] == index and
                sample["offset"] == (index - 1) * WINDOW_SECONDS, f"window {index} is missing or misplaced")
        now = timestamp(sample["utc"])
        require(27 <= (now - previous).total_seconds() <= 33, f"window {index} has a clock gap")
        previous = now
        requests, sent, dropped, errors = (sample[key] for key in ("requests", "sent", "dropped", "errors"))
        require(requests == expected_rate * WINDOW_SECONDS and sent + dropped == requests and
                0 <= dropped <= requests and 0 <= errors <= sent, f"window {index} has inconsistent request counts")
        require(sent / requests >= slo["minAchievedRateFraction"] and
                (dropped + errors) / requests <= slo["maxErrorFraction"],
                f"window {index} exceeded the load or error budget ({dropped} dropped, {errors} errors)")
        require(0 <= sample["p95Ms"] <= min(sample["p99Ms"], slo["maxP95Ms"]) and
                sample["p99Ms"] <= slo["maxP99Ms"] and 0 <= sample["longestScheduleLagMs"] < MAX_SCHEDULE_LAG_MS,
                f"window {index} exceeded the latency budget")
        if target is not None:
            if "generator" in target:
                require(isinstance(sample.get("peakInFlight"), int) and 0 < sample["peakInFlight"] <= 32 and
                        isinstance(sample.get("capacityWaits"), int) and 0 <= sample["capacityWaits"] <= requests and
                        isinstance(sample.get("capacityWaitMs"), (int, float)) and math.isfinite(sample["capacityWaitMs"]) and
                        sample["capacityWaitMs"] >= 0, f"window {index} has inconsistent capacity diagnostics")
            if lanes:
                parts = sample.get("laneMetrics", [])
                require(len(parts) == lanes and [part.get("lane") for part in parts] == list(range(lanes)),
                        f"window {index} is missing an arrival lane")
                for part in parts:
                    require(part["requests"] == requests // lanes and part["sent"] + part["dropped"] == part["requests"]
                            and 0 <= part["dropped"] <= part["requests"] and 0 <= part["errors"] <= part["sent"]
                            and 0 <= part["peakInFlight"] <= target["generator"]["laneInFlightLimit"],
                            f"window {index} has invalid lane counts")
                for field in ("requests", "sent", "dropped", "errors", "peakInFlight"):
                    require(sum(part[field] for part in parts) == sample[field], f"window {index} lane totals differ")
            drop_reasons = sample["drops"]
            require(set(drop_reasons) == {"deadline", "inFlight"} and
                    all(isinstance(value, int) and value >= 0 for value in drop_reasons.values()) and
                    sum(drop_reasons.values()) == dropped, f"window {index} has inconsistent drop diagnostics")
            launch_ms, response_ms = sample["launchLagP99Ms"], sample["responseP99Ms"]
            scheduled_ceiling = math.ceil(sample["p99Ms"] + 0.0005)
            require(0 <= launch_ms <= min(scheduled_ceiling, math.ceil(sample["longestScheduleLagMs"] + 0.0005)) and
                    0 <= response_ms <= scheduled_ceiling, f"window {index} has inconsistent latency diagnostics")
            worst_launch_ms = max(worst_launch_ms, launch_ms)
            worst_response_ms = max(worst_response_ms, response_ms)
        by_replica = sample["byReplica"]
        require(set(by_replica) == REPLICAS and all(value > 0 for value in by_replica.values()) and
                sum(by_replica.values()) == sent - errors, f"window {index} lost a replica")
        counters = sample["ram"]
        require(set(counters) == REPLICAS, f"window {index} is missing replica counters")
        cpu_ns_per_second = 0
        for replica in REPLICAS:
            current = counters[replica]
            baseline = start["initial"][replica]
            prior = previous_counters[replica]
            require(current["pid"] == baseline["pid"] and current["startTicks"] == baseline["startTicks"],
                    f"window {index} replaced {replica}")
            require(0 < current["rssMiB"] <= current["peakMiB"] <= peak_limit and current["fd"] > 0,
                    f"window {index} exceeded the memory budget or lost file descriptor telemetry for {replica}")
            elapsed = current["uptime"] - prior["uptime"]
            cpu_ns = current["cpuNs"] - prior["cpuNs"]
            require(elapsed > 0 and cpu_ns >= 0, f"window {index} has invalid CPU counters for {replica}")
            cpu_ns_per_second += cpu_ns / elapsed
        expected_cpu = cpu_ns_per_second / (sent / WINDOW_SECONDS) / 1000
        require(0 <= sample["cpuUsPerGet"] <= slo["maxAppCpuUsPerRequest"] and
                math.isclose(sample["cpuUsPerGet"], expected_cpu, rel_tol=0, abs_tol=0.00051),
                f"window {index} exceeded the CPU budget or recorded inconsistent CPU measurements")
        require(sample["pass"] is True and set(sample["checks"]) == CHECKS and
                all(value is True for value in sample["checks"].values()), f"window {index} failed")
        previous_counters = counters

    for replica in REPLICAS:
        initial = start["initial"][replica]
        final = previous_counters[replica]
        rss_drift = final["rssMiB"] - initial["rssMiB"]
        fd_drift = final["fd"] - initial["fd"]
        reported = end["finalDrift"][replica]
        require(math.isclose(reported["rssMiB"], rss_drift, rel_tol=0, abs_tol=0.00051) and
                reported["fd"] == fd_drift and reported["rssMiB"] <= 2 and fd_drift <= 4,
                f"{replica} exceeded the final resource drift budget or recorded inconsistent drift")

    for key in ("requests", "sent", "dropped", "errors"):
        require(end[key] == sum(sample[key] for sample in samples), f"terminal {key} differs from the windows")
    require(end["requests"] == duration * expected_rate, "request total differs from the load plan")
    require(end["replicaTotals"] == {name: sum(sample["byReplica"][name] for sample in samples) for name in REPLICAS},
            "terminal replica totals differ from the windows")
    require(end["worstP99Ms"] == max(sample["p99Ms"] for sample in samples) and
            end["worstCpuUsPerGet"] == max(sample["cpuUsPerGet"] for sample in samples) and
            end["peakRssMiB"] == max(sample["ram"][replica]["peakMiB"] for sample in samples for replica in REPLICAS),
            "terminal latency, CPU or memory differs from the windows")
    require(end["pass"] is True and end["driftPass"] is True and end["badWindows"] == 0,
            "terminal result did not pass")
    result = {"pass": True, "candidate": digest, "durationSeconds": duration, "windows": count,
              "requests": end["requests"], "errors": end["errors"], "dropped": end["dropped"],
              "worstP99Ms": end["worstP99Ms"], "peakRssMiB": end["peakRssMiB"]}
    if profile:
        result.update(profile=profile, architecture=architecture, rate=expected_rate)
    if target is not None:
        result.update(worstLaunchLagP99Ms=worst_launch_ms, worstResponseP99Ms=worst_response_ms)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--candidate-sha256", required=True)
    parser.add_argument("--duration", type=int, choices=(30, 300, 1800, 3600, 18000, 86400), required=True)
    parser.add_argument("--profile", choices=PREVIEW_DURATIONS)
    parser.add_argument("--architecture", choices=("arm64", "x64"))
    parser.add_argument("--slo", type=Path, default=DEFAULT_SLO, help="slo.json extracted from the candidate")
    parser.add_argument("--target", type=Path, help="optional frozen pilot target JSON")
    args = parser.parse_args()
    require(re.fullmatch(r"[a-f0-9]{64}", args.candidate_sha256), "expected a lowercase, full SHA-256 digest")
    rows = [json.loads(line) for line in args.log.read_text(encoding="utf-8").splitlines()]
    slo_bytes = args.slo.read_bytes()
    slo = json.loads(slo_bytes)["server"]
    target = json.loads(args.target.read_text(encoding="utf-8")) if args.target else None
    if target is not None:
        require(hashlib.sha256(slo_bytes).hexdigest() == target["sloSha256"],
                "SLO SHA-256 does not match the pilot target")
    require(args.profile is not None or args.duration in (300, 1800, 3600, 86400),
            "use the explicit preview profile for the selected duration")
    print(json.dumps(check(rows, args.candidate_sha256, args.duration, slo, target,
                           profile=args.profile, architecture=args.architecture)))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"soak evidence rejected: {error}", file=sys.stderr)
        sys.exit(1)
