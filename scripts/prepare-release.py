#!/usr/bin/env python3
"""Prepare a release only from both verified Linux packages and their soak evidence."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import tarfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
ARCHITECTURES = {"amd64": "x64", "arm64": "arm64"}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def read_json(path):
    return json.loads(path.read_text())


def verify_architecture(inputs, version, arch, revision):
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
    require(build[0] == f"tre {version}" and f"tre_revision={revision}" in build,
            f"{arch}: package version or source revision differs")
    require("PASS install, migrate, serve, and persisted PostgreSQL form write" in
            (package / "starter-smoke.log").read_text(), f"{arch}: missing Tre Dots smoke result")
    statement = read_json(provenance)
    recorded = statement["predicate"]["buildDefinition"]
    require(statement["subject"] == [{"name": archive.name, "digest": {"sha256": digest}}] and
            recorded["externalParameters"]["architecture"] == arch and
            recorded["resolvedDependencies"][0]["digest"]["gitCommit"] == revision,
            f"{arch}: provenance differs from the tested package")

    catalog = (soak / "catalog-sha256").read_text().strip()
    acceptance = read_json(soak / "acceptance.json")
    expected = {"pass": True, "profile": "accelerated", "architecture": ARCHITECTURES[arch],
                "candidate": catalog, "durationSeconds": 18000, "windows": 600,
                "requests": 5400000, "rate": 300}
    require(all(acceptance.get(key) == value for key, value in expected.items()),
            f"{arch}: missing a passing five-hour soak")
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
    require(re.fullmatch(r"0\.1\.0", version), "This release workflow is scoped to 0.1.0")
    revision = os.environ["GITHUB_SHA"]
    run = f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
    results = {arch: verify_architecture(args.inputs, version, arch, revision) for arch in ARCHITECTURES}
    assets = args.output / "assets"
    assets.mkdir(parents=True)
    rows = []
    for arch, (paths, result) in results.items():
        for path in paths:
            shutil.copy2(path, assets / path.name)
        (assets / f"soak-{arch}.json").write_text(json.dumps(result, indent=2) + "\n")
        rows.append(f"| {arch} | Pass | {result['windows']}/600 | {result['errors']} / "
                    f"{result['dropped']} | {result['worstP99Ms']} ms |")
    notes = (ROOT / "docs/launch/RELEASE_NOTES_0.1.0.md").read_text()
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
