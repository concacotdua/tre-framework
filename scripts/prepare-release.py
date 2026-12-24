#!/usr/bin/env python3
"""Prepare a release only from both verified Linux packages and their soak evidence."""

import argparse
import hashlib
import json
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
RELEASE_VERSIONS = {"0.1.0", "0.2.0"}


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
        expected_smoke = {
            f"PASS {driver} install, migrate, serve, PostgreSQL write, DataTable filter, "
            "SmartForm draft recovery and route 404"
            for driver in ("epoll", "io_uring")
        }
    require(expected_smoke <= smoke, f"{arch}: missing required Tre Dots smoke results")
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    require(version in RELEASE_VERSIONS, "This release workflow is scoped to Tre 0.1.0 and 0.2.0")
    revision = os.environ["GITHUB_SHA"]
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
    _, details = evidence.split("The accelerated check runs", 1)
    table = ["| Linux | Install, migrate, serve and form write | Soak windows | Errors / dropped | Worst p99 |",
             "| --- | --- | ---: | ---: | ---: |", *rows]
    (args.output / "notes.md").write_text(
        f"{head}## Release evidence\n\n[GitHub Actions verification]({run})\n\n"
        + "\n".join(table) + "\n\nThe accelerated check runs" + details)
    (args.output / "tag").write_text(f"v{version}\n")


if __name__ == "__main__":
    main()
