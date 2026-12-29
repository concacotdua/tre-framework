#!/usr/bin/env python3
"""Measure the two transport experiments on loopback Linux."""
import argparse
import contextlib
import http.client
from itertools import permutations
import json
import math
import os
from pathlib import Path
import re
import select
import ssl
import subprocess
import threading
import time


@contextlib.contextmanager
def server(command, log, cpu):
    with log.open("w") as stderr:
        child = subprocess.Popen(
            ["taskset", "-c", str(cpu), *command],
            stdout=subprocess.PIPE, stderr=stderr, text=True,
        )
        try:
            if not select.select([child.stdout], [], [], 10)[0]:
                raise RuntimeError(f"Service readiness timed out. See {log}")
            line = child.stdout.readline()
            if not line:
                raise RuntimeError(f"Service exited before readiness. See {log}")
            yield child, json.loads(line)
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
            child.stdout.close()


def client(command, cpu):
    response = subprocess.check_output(
        ["taskset", "-c", str(cpu), *command], text=True, timeout=60,
    )
    return json.loads(response)


def rss_kib(pid):
    status = Path(f"/proc/{pid}/status").read_text()
    return int(next(line.split()[1] for line in status.splitlines() if line.startswith("VmRSS:")))


def measure_rss(processes):
    values = [rss_kib(pid) for pid in processes]
    return {"bff_kib": values[-1], "group_kib": sum(values), "services_kib": values[:-1]}


def resident_breakdown(processes):
    fields = {"Pss", "Private_Clean", "Private_Dirty"}
    readings = []
    for pid in processes:
        values = {}
        for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
            key, _, value = line.partition(":")
            if key in fields:
                values[key] = int(value.split()[0])
        assert values.keys() == fields
        readings.append(values)
    return {
        "bff_pss_kib": readings[-1]["Pss"],
        "services_pss_kib": [row["Pss"] for row in readings[:-1]],
        "group_pss_kib": sum(row["Pss"] for row in readings),
        "services_private_kib": [row["Private_Clean"] + row["Private_Dirty"] for row in readings[:-1]],
        "group_private_kib": sum(row["Private_Clean"] + row["Private_Dirty"] for row in readings),
    }


def record_rss(processes, done, readings):
    while not done.wait(.01):
        readings.append({"at_ns": time.monotonic_ns(), **measure_rss(processes)})


def percentile(samples, quantile):
    return sorted(samples)[math.ceil(len(samples) * quantile) - 1]


def benchmark_window(bins, output, driver, mode, concurrency, count, cpus):
    fanout = bins / "fanout"
    output.mkdir(parents=True)
    with contextlib.ExitStack() as live:
        services = [
            live.enter_context(server(
                [fanout, "service", mode, str(index + 1)],
                output / f"service-{index + 1}.log", cpus[index],
            ))
            for index in range(4)
        ]
        addresses = [ready["addr"] for _, ready in services]
        assert len(set(addresses)) == 4
        app, ready = live.enter_context(server(
            [fanout, "bff", mode, *addresses], output / "bff.log", cpus[4],
        ))
        assert all(info["driver"] == driver for _, info in services + [(app, ready)])
        pids = [process.pid for process, _ in services] + [app.pid]
        warm = client([fanout, "load", ready["addr"], "240", str(concurrency)], cpus[5])
        assert len(warm["samples"]) == 240
        warm_memory = resident_breakdown(pids)
        rss = [measure_rss(pids)]
        stopped = threading.Event()
        sampler = threading.Thread(target=record_rss, args=(pids, stopped, rss))
        sampler.start()
        try:
            load = client([fanout, "load", ready["addr"], str(count), str(concurrency)], cpus[5])
        finally:
            stopped.set()
            sampler.join()
        rss.append(measure_rss(pids))
        measured_memory = resident_breakdown(pids)

    samples = load["samples"]
    assert sorted(row["id"] for row in samples) == list(range(count))
    summary = {
        "requests": count,
        "elapsed_us": load["elapsed_us"],
        "loader_p99_us": percentile([row["loader_us"] for row in samples], .99),
        "end_to_end_p99_us": percentile([row["total_us"] for row in samples], .99),
        "peak_bff_rss_kib": max(row["bff_kib"] for row in rss),
        "peak_group_rss_kib": max(row["group_kib"] for row in rss),
        "warm_memory": warm_memory,
        "post_load_memory": measured_memory,
    }
    for name, rows in (("requests", samples), ("rss", rss)):
        (output / f"{name}.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))
    (output / "summary.json").write_text(json.dumps(summary) + "\n")
    return summary


def fanout_benchmark(bins, output, driver, rounds, count, cpus, optimized_bins=None):
    arms = {"json": (bins, "json"), "grpc": (bins, "grpc")}
    if optimized_bins is None:
        orders = [("json", "grpc"), ("grpc", "json")]
    else:
        arms["grpc-optimized"] = (optimized_bins, "grpc")
        orders = list(permutations(arms))

    for concurrency in (1, 16):
        for index in range(rounds):
            for arm in orders[index % len(orders)]:
                arm_bins, mode = arms[arm]
                window = output / f"c{concurrency}-r{index + 1}-{arm}"
                result = benchmark_window(arm_bins, window, driver, mode, concurrency, count, cpus)
                row = {"concurrency": concurrency, "round": index + 1, "mode": arm, **result}
                with (output / "windows.jsonl").open("a") as table:
                    table.write(json.dumps(row) + "\n")
                print(driver, json.dumps(row), flush=True)


def h3_smoke(bins, output, driver, cpus):
    for index in range(3):
        trial = output / f"trial-{index + 1}"
        trial.mkdir()
        with server([bins / "h3-server", trial], trial / "server.log", cpus[0]) as (_, ready):
            assert ready["driver"] == driver
            host, _, origin_port = ready["tcp"].rpartition(":")
            assert host == "127.0.0.1"
            context = ssl.create_default_context(cafile=str(trial / "cert.pem"))
            origin = http.client.HTTPSConnection("localhost", int(origin_port), timeout=4, context=context)
            try:
                origin.request("GET", "/health")
                response = origin.getresponse()
                assert response.status == 200 and response.version == 11
                assert response.getheader("X-Bench-Transport") == "http/1.1"
                assert response.read() == b"tre-full-giong"
                alt_svc = response.getheader("Alt-Svc")
            finally:
                origin.close()
            advertised = re.fullmatch(r'h3=":([0-9]+)"; ma=60', alt_svc or "")
            assert advertised, alt_svc
            udp = f"127.0.0.1:{advertised.group(1)}"
            assert ready["udp"] == udp
            quic = client([
                bins / "quinn-smoke", trial / "cert.der", udp, f"https://localhost:{origin_port}", alt_svc,
            ], cpus[1])
            assert quic["alpn"] == "h3" and len(quic["request_us"]) == 192 and len(quic["handshake_us"]) == 8
            result = {
                "driver": driver, "alt_svc": alt_svc, "origin": ready["tcp"], "udp": udp, **quic,
            }
            (trial / "result.json").write_text(json.dumps(result) + "\n")
            print(f"{driver} trial {index + 1}: HTTPS Alt-Svc {alt_svc}, 8 QUIC connections, 192 HTTP/3 responses", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=("fanout", "h3"))
    parser.add_argument("bin_dir", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--rounds", type=int)
    parser.add_argument("--optimized-bin-dir", type=Path, help="fanout binary built with the gRPC patch")
    parser.add_argument("--count", type=int, default=1600)
    args = parser.parse_args()
    if args.optimized_bin_dir and args.suite != "fanout":
        parser.error("--optimized-bin-dir is available for fanout")
    optimized_bins = args.optimized_bin_dir.resolve() if args.optimized_bin_dir else None
    rounds = args.rounds if args.rounds is not None else (6 if optimized_bins else 5)
    bins = args.bin_dir.resolve()
    output = args.output.resolve()
    driver = os.environ["GIONG_DRIVER"]
    if driver not in ("epoll", "io_uring"):
        parser.error("Choose GIONG_DRIVER=epoll or io_uring")
    if not 1 <= rounds <= 20 or not 1 <= args.count <= 100_000:
        parser.error("Choose 1–20 rounds and 1–100,000 samples per arm")
    cpus = sorted(os.sched_getaffinity(0))
    if len(cpus) < 6:
        parser.error("The benchmark needs six guest CPUs for fixed process affinity")
    if len(cpus) > 6:
        os.sched_setaffinity(0, {cpus[6]})
    output.mkdir(parents=True)
    (output / "environment.json").write_text(json.dumps({
        "uname": list(os.uname()), "driver": driver, "cpus": cpus,
        "rounds": rounds, "count": args.count,
        "optimized_arm": optimized_bins is not None,
    }) + "\n")
    if args.suite == "h3":
        h3_smoke(bins, output, driver, cpus)
    else:
        fanout_benchmark(bins, output, driver, rounds, args.count, cpus, optimized_bins)


if __name__ == "__main__":
    main()
