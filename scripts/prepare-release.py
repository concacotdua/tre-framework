#!/usr/bin/env python3
"""Prepare a release only from both verified Linux packages and their soak evidence."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
ARCHITECTURES = {"amd64": "x64", "arm64": "arm64"}
RELEASE_VERSIONS = {"0.1.0", "0.2.0", "0.3.0", "0.4.0", "1.0.0-rc.1"}
LIVE_REGIONS_RELEASES = {"0.3.0", "0.4.0", "1.0.0-rc.1"}
LIVE_CONNECTIONS = 50_000


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def read_json(path):
    return json.loads(path.read_text())


def verify_architecture(inputs, version, arch, revision, giong, run):
    package = inputs / f"tre-linux-{arch}"
    soak = inputs / f"tre-accelerated-soak-{arch}"
    stem = f"tre-{version}-linux-{arch}"
    archive = package / f"{stem}.tar.gz"
    checksum = package / f"{archive.name}.sha256"
    provenance = package / f"{archive.name}.provenance.json"
    with archive.open("rb") as data:
        digest = hashlib.file_digest(data, "sha256").hexdigest()
    require(checksum.read_text().split() == [digest, archive.name],
            f"{arch}: package checksum differs")
    require((soak / "cli-sha256").read_text().strip() == digest,
            f"{arch}: soak used a different CLI package")
    with tarfile.open(archive, "r:gz") as files:
        build = files.extractfile(f"{stem}/BUILD_INFO").read().decode().splitlines()
    require(build == [f"tre {version}", f"tre_revision={revision}", f"giong_revision={giong}"],
            f"{arch}: package version, Tre revision or Gióng revision differs")
    smoke = set((package / "starter-smoke.log").read_text().splitlines())
    if version == "0.1.0":
        expected_smoke = {"PASS install, migrate, serve, and persisted PostgreSQL form write"}
    else:
        sign_in = "sign-in, " if version in {"0.4.0", "1.0.0-rc.1"} else ""
        expected_smoke = {
            f"PASS {driver} install, migrate, serve, {sign_in}PostgreSQL write, DataTable filter, "
            "SmartForm draft recovery and route 404"
            for driver in ("epoll", "io_uring")
        }
    require(expected_smoke <= smoke, f"{arch}: missing required Tre Dots smoke results")
    if version in LIVE_REGIONS_RELEASES:
        workspace = (package / "workspace-tests.log").read_text().splitlines()
        require(workspace and workspace[-1] == "PASS cargo test --locked --workspace and bun test ./packages",
                f"{arch}: missing workspace test completion")
        if version == "1.0.0-rc.1":
            require("Tre public API declarations and package exports match." in workspace,
                    f"{arch}: missing public API freeze verification")
    statement = read_json(provenance)
    predicate = statement["predicate"]
    recorded = predicate["buildDefinition"]
    invocation = predicate["runDetails"]["metadata"]["invocationId"]
    require(statement["_type"] == "https://in-toto.io/Statement/v1" and
            statement["predicateType"] == "https://slsa.dev/provenance/v1" and
            statement["subject"] == [{"name": archive.name, "digest": {"sha256": digest}}] and
            recorded["externalParameters"]["architecture"] == arch and
            [item["digest"]["gitCommit"] for item in recorded["resolvedDependencies"]] == [revision, giong] and
            re.fullmatch(re.escape(run) + r"/attempts/[1-9][0-9]*", invocation),
            f"{arch}: provenance differs from the tested package")

    catalog = (soak / "catalog-sha256").read_text().strip()
    acceptance = read_json(soak / "acceptance.json")
    expected = {"pass": True, "profile": "accelerated", "architecture": ARCHITECTURES[arch],
                "candidate": catalog, "durationSeconds": 18000, "windows": 600,
                "requests": 5400000, "rate": 300}
    require(all(acceptance.get(key) == value for key, value in expected.items()),
            f"{arch}: missing a passing five-hour soak")
    verified = json.loads(subprocess.check_output([
        sys.executable, str(ROOT / "bench/connector/catalog-staging/check-soak.py"),
        str(soak / "verification.jsonl"), "--profile", "accelerated",
        "--architecture", ARCHITECTURES[arch], "--candidate-sha256", catalog, "--duration", "18000",
        "--slo", str(ROOT / "apps/giong-catalog/slo.json"),
    ], text=True))
    require(verified == acceptance, f"{arch}: per-window evidence differs from acceptance")
    trace = read_json(soak / "trace.json")
    sent = acceptance["requests"] - acceptance["dropped"]
    require(trace["pass"] is True and trace["candidate"] == catalog and trace["windows"] == 600 and
            sent - acceptance["errors"] <= trace["ingressRequests"] <= sent,
            f"{arch}: ingress evidence differs from the soak")
    result = {**acceptance, "cliSha256": digest, "ingressRequests": trace["ingressRequests"]}
    return (archive, checksum, provenance), result


def verify_live_regions(inputs, archive, version):
    live = inputs / "tre-live-regions-arm64"
    require((live / "archive.sha256").read_text() == archive.with_name(archive.name + ".sha256").read_text(),
            "Live Regions used a different ARM64 archive")
    stem = archive.name.removesuffix(".tar.gz")
    with tarfile.open(archive, "r:gz") as files:
        with files.extractfile(f"{stem}/tre") as binary:
            digest = hashlib.file_digest(binary, "sha256").hexdigest()
    require((live / "tre-cli.sha256").read_text().split()[0] == digest,
            "Live Regions used a different CLI binary")
    require((live / "tre-version.txt").read_text().strip() == f"tre {version}",
            "Live Regions used a different Tre version")
    runner = (live / "runner.txt").read_text().strip()
    require(runner.startswith("Linux ") and runner.endswith(" aarch64") and
            " driver=io_uring " in (live / "board-server.log").read_text(),
            "Live Regions must run on Linux ARM64 with io_uring")
    report_path = live / f"io-uring-{LIVE_CONNECTIONS}.json"
    report = read_json(report_path)
    delivered = ("connections", "aliveAfterIdle", "receivedKeepalive", "receivedUpdate")
    require(report["pass"] is True and all(report[key] == LIVE_CONNECTIONS for key in delivered)
            and report["idleSeconds"] >= 26,
            "Live Regions did not reach every subscriber")
    samples = report["latencyMs"]
    require(len(samples) == LIVE_CONNECTIONS and
            all(math.isfinite(value) and value >= 0 for value in samples) and
            samples == sorted(samples) and
            report["p99FanoutMs"] == samples[math.ceil(LIVE_CONNECTIONS * .99) - 1] and
            report["maxFanoutMs"] == samples[-1],
            "Live Regions latency summary differs from the raw samples")
    before = report["processBefore"]
    drained = report["processAfterDisconnect"]
    require(drained["openFds"] <= before["openFds"] + 64 and
            0 <= report["drainSeconds"] <= report["drainBudgetSeconds"] == 55,
            "Live Regions did not release descriptors within the drain budget")
    peak_kib = max(int(report[key]["VmHWM"].split()[0])
                   for key in ("processBefore", "processAfterIdle", "processAfterDisconnect"))
    require(peak_kib > 0, "Live Regions evidence has no process RSS")
    return report_path, runner, report["p99FanoutMs"], peak_kib / 1024


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    require(version in RELEASE_VERSIONS, f"This release workflow does not support Tre {version}")
    revision = os.environ["GITHUB_SHA"]
    checked_out = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    require(checked_out == revision, "The release checkout differs from the workflow SHA")
    giong = subprocess.check_output(["git", "rev-parse", "HEAD:Giong"], cwd=ROOT, text=True).strip()
    run = f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
    results = {arch: verify_architecture(args.inputs, version, arch, revision, giong, run) for arch in ARCHITECTURES}
    assets = args.output / "assets"
    assets.mkdir(parents=True)
    rows = []
    for arch, (paths, result) in results.items():
        for path in paths:
            shutil.copy2(path, assets / path.name)
        (assets / f"soak-{arch}.json").write_text(json.dumps(result, indent=2) + "\n")
        rows.append(f"| {arch} | Pass | {result['windows']}/600 | {result['errors']} / "
                    f"{result['dropped']} | {result['worstP99Ms']} ms |")
    notes = (ROOT / f"docs/launch/RELEASE_NOTES_{version}.md").read_text()
    notes = re.sub(r"\n\*\*Status[^\n]+\n[^\n]+\n", "\n", notes, count=1)
    head, evidence = notes.split("## Release evidence\n", 1)
    table = ["| Linux | Install, migrate, serve and form write | Soak windows | Errors / dropped | Worst p99 |",
             "| --- | --- | ---: | ---: | ---: |", *rows]
    details = ""
    if version in LIVE_REGIONS_RELEASES:
        report, runner, p99_ms, peak_mib = verify_live_regions(inputs, results["arm64"][0][0], version)
        shutil.copy2(report, assets / "live-regions-arm64.json")
        shutil.copy2(report.with_name("runner.txt"), assets / "live-regions-arm64-runner.txt")
        head = head.replace(f"# Tre {version} release draft", f"# Tre {version}", 1)
        details = (
            "Both Linux architectures passed the Rust workspace and package tests. "
            "The Catalog soak ran at 300 GET/s for five hours per architecture.\n\n"
            "## Live Regions on Linux ARM64\n\n"
            f"The verified ARM64 binary delivered a PostgreSQL-triggered update and "
            f"a keepalive to all **{LIVE_CONNECTIONS:,} HTTP/1 SSE connections** over loopback. "
            f"Fan-out p99 from POST to delivery was **{p99_ms:.3f} ms**. "
            f"Peak process RSS was **{peak_mib:.1f} MiB**. The server returned to its "
            f"file-descriptor budget after disconnect. The runner reported `{runner}`. "
            "The board was seeded with 40 task titles of 80 characters. Raw samples are "
            "attached as `live-regions-arm64.json`.\n\n"
            "## Install on Linux\n\n"
            "Download the matching AMD64 or ARM64 archive and its SHA-256 file from this "
            "release. Verify the archive with `sha256sum -c <archive>.sha256`, extract it, "
            "and follow the included `INSTALL.md`.\n"
        )
    else:
        _, details = evidence.split("The accelerated check runs", 1)
        details = "The accelerated check runs" + details
    (args.output / "notes.md").write_text(
        f"{head}## Release evidence\n\n[GitHub Actions verification]({run})\n\n"
        + "\n".join(table) + "\n\n" + details)
    (args.output / "tag").write_text(f"v{version}\n")


if __name__ == "__main__":
    main()
