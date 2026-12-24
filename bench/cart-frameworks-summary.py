#!/usr/bin/env python3
"""Summarize a cart framework run and classify matched load samples."""

import json
import sys
from collections import defaultdict
from pathlib import Path
from statistics import median


def stats(rows, key):
    values = [row[key] for row in rows if row[key] is not None]
    if not values:
        return None
    return {"median": median(values), "min": min(values), "max": max(values)}


def passed(row):
    return (
        row["successes"] == row["operations"] == row["updates"]
        and row["errors"] == row["mismatches"] == row["selects"] == 0
        and row["observedRate"] >= 0.98 * row["rate"]
    )


def summarize(path):
    browser = defaultdict(list)
    native = set()
    load = defaultdict(list)
    for line in path.read_text().splitlines():
        if not line.startswith('{"target":'):
            continue
        row = json.loads(line)
        target = row["target"]
        mode = row.get("mode")
        if mode == "enhanced":
            assert row["updates"] == 1 and row["selects"] == 0
            browser[target].append(row)
        elif mode == "native":
            assert row["updates"] == row["selects"] == 1
            native.add(target)
        elif mode is None:
            load[row["rate"], target].append(row)

    targets = {"tre", "next", "tanstack"}
    assert set(browser) == native == targets, "missing browser parity evidence"
    assert load, "missing load results"
    browser_metrics = ("initialWireBytes", "initialScriptWireBytes", "saveWireBytes", "saveMs")
    load_metrics = ("observedRate", "cpuUs", "peakRssKiB", "bodyBytes", "scheduledP95Ms", "scheduledP99Ms")
    for target, rows in sorted(browser.items()):
        print(json.dumps({"target": target, "browserSamples": len(rows),
                          **{metric: stats(rows, metric) for metric in browser_metrics}}))
    for rate in sorted({rate for rate, _ in load}):
        group = {target: load[rate, target] for target in targets}
        repeats = {tuple(sorted(row["repeat"] for row in rows)) for rows in group.values()}
        assert len(repeats) == 1 and next(iter(repeats)), f"mismatched repetitions at {rate} saves/s"
        matched = all(passed(row) for rows in group.values() for row in rows)
        for target, rows in sorted(group.items()):
            print(json.dumps({"target": target, "rate": rate, "repeats": len(rows), "matched": matched,
                              "passingRuns": sum(passed(row) for row in rows),
                              "errors": sum(row["errors"] for row in rows),
                              "mismatches": sum(row["mismatches"] for row in rows),
                              **{metric: stats(rows, metric) for metric in load_metrics}}))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 bench/cart-frameworks-summary.py <cart-frameworks.log>")
    summarize(Path(sys.argv[1]))
