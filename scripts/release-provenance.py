#!/usr/bin/env python3
"""Create and verify the provenance statement for a Tre release archive."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

STATEMENT_TYPE = "https://in-toto.io/Statement/v1"
PREDICATE_TYPE = "https://slsa.dev/provenance/v1"
WORKFLOW = ".github/workflows/package-linux.yml"


def subject(archive):
    sha256 = hashlib.sha256()
    with archive.open("rb") as content:
        for chunk in iter(lambda: content.read(1048576), b""):
            sha256.update(chunk)
    return {"name": archive.name, "digest": {"sha256": sha256.hexdigest()}}


def provenance_path(archive):
    return archive.with_name(f"{archive.name}.provenance.json")


def build_statement(archive, arch):
    env = os.environ
    repo = f"{env['GITHUB_SERVER_URL']}/{env['GITHUB_REPOSITORY']}"
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    if revision != env["GITHUB_SHA"]:
        raise SystemExit("Checkout does not match the workflow revision")
    giong_revision = subprocess.check_output(
        ["git", "rev-parse", "HEAD:Giong"], text=True).strip()
    return {
        "_type": STATEMENT_TYPE,
        "subject": [subject(archive)],
        "predicateType": PREDICATE_TYPE,
        "predicate": {
            "buildDefinition": {
                "buildType": f"{repo}/blob/{env['GITHUB_WORKFLOW_SHA']}/{WORKFLOW}",
                "externalParameters": {"source": repo, "ref": env["GITHUB_REF"], "architecture": arch},
                "resolvedDependencies": [
                    {"uri": f"git+{repo}", "digest": {"gitCommit": revision}},
                    {"name": "Giong", "digest": {"gitCommit": giong_revision}},
                ],
            },
            "runDetails": {
                "builder": {"id": f"{env['GITHUB_SERVER_URL']}/{env['GITHUB_WORKFLOW_REF']}"},
                "metadata": {
                    "invocationId": (
                        f"{repo}/actions/runs/{env['GITHUB_RUN_ID']}/attempts/{env['GITHUB_RUN_ATTEMPT']}"
                    ),
                },
            },
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    for mode in ("record", "check"):
        build = modes.add_parser(mode)
        build.add_argument("directory", type=Path)
        build.add_argument("arch", choices=("amd64", "arm64"))
    verify = modes.add_parser("verify")
    verify.add_argument("archive", type=Path)
    verify.add_argument("statement", type=Path)
    verify.add_argument("signature", type=Path)
    verify.add_argument("public_key", type=Path)
    args = parser.parse_args()

    if args.mode == "verify":
        subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin",
                        "-inkey", args.public_key, "-in", args.statement,
                        "-sigfile", args.signature], check=True)
        statement = json.loads(args.statement.read_text())
        if (statement.get("_type") != STATEMENT_TYPE or
                statement.get("predicateType") != PREDICATE_TYPE or
                statement.get("subject") != [subject(args.archive)]):
            raise SystemExit("Signed provenance does not match the archive")
        return

    archives = list(args.directory.glob(f"tre-*-linux-{args.arch}.tar.gz"))
    if len(archives) != 1:
        raise SystemExit(f"Expected exactly one {args.arch} release archive")
    archive = archives[0]
    path = provenance_path(archive)
    expected = build_statement(archive, args.arch)
    if args.mode == "record":
        with path.open("x") as output:
            json.dump(expected, output, indent=2)
            output.write("\n")
    else:
        if json.loads(path.read_text()) != expected:
            raise SystemExit("Build metadata or artifact hash differs from this workflow run")
        print(path)


if __name__ == "__main__":
    main()
