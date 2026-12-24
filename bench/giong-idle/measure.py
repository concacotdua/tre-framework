#!/usr/bin/env python3
"""Paired first-request-after-idle timings for Gióng's raw TCP fixture."""

import argparse
from contextlib import ExitStack
import json
import math
import os
from pathlib import Path
import platform
import re
import resource
import socket
import statistics
import subprocess
import time

PORT = 3011
REQUEST = b"GET /json HTTP/1.1\r\nHost: localhost\r\n\r\n"
ANSWER = (
    b"HTTP/1.1 200 OK\r\ncontent-length: 27\r\ncontent-type: application/json\r\n\r\n"
    b'{"message":"Hello, World!"}'
)
# Gióng's long-waits fixture measures these wait-related caches. They are
# host-wide counters and include unrelated traffic, so keep the raw entries.
SLABS = ("io_kiocb", "kmalloc-512", "kmalloc-96")
WAIT_CACHE = re.compile(r"io_kiocb|kmalloc(?:-cg|-rnd-\d+)?-(?:96|512)")


def connect():
    client = socket.create_connection(("127.0.0.1", PORT), timeout=3)
    client.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    return client


def request(client):
    started = time.perf_counter_ns()
    client.sendall(REQUEST)
    response = bytearray()
    while len(response) < len(ANSWER):
        data = client.recv(len(ANSWER) - len(response))
        if not data:
            raise RuntimeError("the server closed an idle connection")
        response.extend(data)
    elapsed = time.perf_counter_ns() - started
    if response != ANSWER:
        raise RuntimeError("unexpected response from the idle fixture")
    return elapsed


def rss_bytes(pid):
    for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
        if line.startswith("Rss:"):
            return int(line.split()[1]) * 1024
    raise RuntimeError("RSS unavailable")


def slab_bytes():
    try:
        source = Path("/proc/slabinfo").read_text()
    except PermissionError:
        source = subprocess.check_output(["sudo", "-n", "cat", "/proc/slabinfo"], text=True)
    result = {}
    for line in source.splitlines():
        parts = line.split()
        if parts and parts[0] != "slabinfo" and not parts[0].startswith("#"):
            result[parts[0]] = int(parts[1]) * int(parts[3])
    if "io_kiocb" not in result:
        raise RuntimeError("the runner did not expose the io_kiocb slab")
    return result


def wait_ready(server):
    for _ in range(100):
        if server.poll() is not None:
            raise RuntimeError("the fixture exited before accepting connections")
        try:
            with connect() as client:
                request(client)
        except OSError:
            time.sleep(.05)
        else:
            for fd in Path(f"/proc/{server.pid}/fd").iterdir():
                try:
                    if "io_uring" in os.readlink(fd):
                        return
                except FileNotFoundError:
                    continue
            raise RuntimeError("the fixture did not open an io_uring file descriptor")
    raise RuntimeError("the fixture did not become ready")


def measure(binary, count, idle, server_cpu, sample_path):
    with sample_path.with_suffix(".server.log").open("w") as log:
        server = subprocess.Popen(
            ["taskset", "-c", str(server_cpu), binary],
            env={**os.environ, "GIONG_DRIVER": "io_uring"},
            stdout=log, stderr=log,
        )
        try:
            wait_ready(server)
            time.sleep(.5)
            baseline_rss = rss_bytes(server.pid)
            baseline_slabs = slab_bytes()
            with ExitStack() as stack:
                clients = []
                for _ in range(count):
                    client = stack.enter_context(connect())
                    request(client)
                    clients.append(client)
                idle_start = time.monotonic()
                time.sleep(idle)
                idle_rss = rss_bytes(server.pid)
                idle_slabs = slab_bytes()
                idle_seconds = time.monotonic() - idle_start
                samples = [request(client) for client in clients]
            sample_path.write_text("request_index,latency_ns\n" + "".join(
                f"{index},{latency}\n" for index, latency in enumerate(samples, 1)
            ))
            ordered = sorted(samples)
            delta = {slab: value - baseline_slabs.get(slab, 0) for slab, value in idle_slabs.items()}
            return {
                "binary": Path(binary).name, "samples": len(ordered), "idle_seconds": idle_seconds,
                "rss_baseline_bytes": baseline_rss, "rss_idle_bytes": idle_rss,
                "rss_delta_bytes": idle_rss - baseline_rss,
                "kernel_wait_delta_bytes": sum(value for slab, value in delta.items() if WAIT_CACHE.fullmatch(slab)),
                "kernel_legacy_delta_bytes": sum(delta.get(slab, 0) for slab in SLABS),
                "slabs_before_bytes": baseline_slabs, "slabs_idle_bytes": idle_slabs,
                "p50_us": ordered[math.ceil(.50 * len(ordered)) - 1] / 1000,
                "p99_us": ordered[math.ceil(.99 * len(ordered)) - 1] / 1000,
            }
        finally:
            server.terminate()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before")
    parser.add_argument("after")
    parser.add_argument("output", type=Path)
    parser.add_argument("--connections", type=int, default=8000)
    parser.add_argument("--idle", type=float, default=36)
    parser.add_argument("--pairs", type=int, default=3)
    args = parser.parse_args()
    if args.connections < 128 or args.idle < 36 or args.pairs < 3:
        parser.error("provide at least 128 connections, 36 idle seconds and three paired rounds")
    args.output.mkdir(parents=True, exist_ok=True)
    limit, _ = resource.getrlimit(resource.RLIMIT_NOFILE)
    if limit < args.connections + 100:
        parser.error("raise the process descriptor limit for the bench")
    cpus = sorted(os.sched_getaffinity(0))
    if len(cpus) < 2:
        parser.error("the benchmark requires separate server and client CPUs")
    os.sched_setaffinity(0, {cpus[-1]})
    bins = {"before": args.before, "after": args.after}
    results = {variant: [] for variant in bins}
    evidence = {
        "kernel": platform.release(), "machine": platform.machine(), "driver": "io_uring",
        "connections": args.connections, "requested_idle_seconds": args.idle,
        "pair_count": args.pairs, "results": results,
    }
    path = args.output / "summary.json"
    try:
        for pair in range(args.pairs):
            variants = ("before", "after") if pair % 2 == 0 else ("after", "before")
            for variant in variants:
                result = measure(bins[variant], args.connections, args.idle, cpus[0],
                                 args.output / f"{pair + 1}-{variant}.csv")
                results[variant].append(result)
                print(f"pair {pair + 1} {variant}: {result['p99_us']} µs p99", flush=True)
        keys = ("rss_idle_bytes", "rss_delta_bytes", "kernel_wait_delta_bytes", "p50_us", "p99_us")
        medians = {
            variant: {key: statistics.median(item[key] for item in rows) for key in keys}
            for variant, rows in results.items()
        }
        before, after = medians["before"], medians["after"]
        # This isolated scheduler probe has its own budgets. Product-load SLOs
        # remain in the separate Tre acceptance workflow.
        p99_budget = before["p99_us"] + max(200, before["p99_us"] * .15)
        rss_budget = before["rss_idle_bytes"] + 2 * 1024 * 1024
        evidence.update({
            "medians": medians, "p99_budget_us": p99_budget, "rss_budget_bytes": rss_budget,
            "pass": after["p99_us"] <= p99_budget and after["rss_idle_bytes"] <= rss_budget,
        })
    except Exception as error:
        evidence.update({"pass": False, "error": str(error)})
    path.write_text(json.dumps(evidence, indent=2) + "\n")
    print(json.dumps({key: value for key, value in evidence.items() if key != "results"}, indent=2))
    return 0 if evidence["pass"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
