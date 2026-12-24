#!/usr/bin/env python3
"""Verify and unpack two local Catalog archives for the isolated Compose stack."""

import argparse
import hashlib
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[3]
STAGE = ROOT / "target-linux" / "catalog-staging"


def sha256(path):
    with path.open("rb") as source:
        digest = hashlib.sha256()
        for block in iter(lambda: source.read(1048576), b""):
            digest.update(block)
    return digest.hexdigest()


def unpack(archive, target, assets):
    expected = dict(line.split(maxsplit=1)[::-1] for line in archive.with_name("SHA256SUMS").read_text().splitlines())
    digest = sha256(archive)
    if expected.get(archive.name) != digest:
        raise ValueError(f"Archive checksum does not match: {archive}")
    target.mkdir()
    with tarfile.open(archive, "r:gz") as package:
        for member in package:
            name = PurePosixPath(member.name)
            if name.is_absolute() or ".." in name.parts or not (member.isfile() or member.isdir()):
                raise ValueError(f"Unexpected archive member: {member.name}")
            path = target.joinpath(*name.parts)
            if member.isdir():
                path.mkdir(parents=True, exist_ok=True)
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                with package.extractfile(member) as source, path.open("wb") as output:
                    shutil.copyfileobj(source, output)
                path.chmod(0o755 if name == PurePosixPath("tre") else 0o644)
    for line in (target / "SHA256SUMS").read_text().splitlines():
        checksum, name = line.split(maxsplit=1)
        path = (target / name).resolve()
        if target not in path.parents or sha256(path) != checksum:
            raise ValueError(f"File checksum does not match: {name}")
    for path in (target / "app/dist/_tre/releases").rglob("*"):
        if path.is_file():
            destination = assets / path.relative_to(target / "app/dist")
            destination.parent.mkdir(parents=True, exist_ok=True)
            if destination.exists() and sha256(path) != sha256(destination):
                raise ValueError(f"Generation asset collision: {destination.name}")
            shutil.copy2(path, destination)
    print(f"{target.name} archive SHA-256 {digest}", flush=True)
    (target / "ARCHIVE_SHA256").write_text(f"{digest}\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path, nargs="?")
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--preview", action="store_true", help="stage just the preview candidate")
    args = parser.parse_args()
    if args.preview != (args.previous is None):
        parser.error("provide one candidate with --preview or both previous and candidate")
    if STAGE.exists():
        parser.error(f"{STAGE} already exists. Stop or reuse the existing staging project first.")
    STAGE.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="catalog-staging-", dir=STAGE.parent) as temporary:
        source = Path(temporary) / "stage"
        source.mkdir()
        unpack(args.candidate, source / "candidate", source / "assets")
        if args.previous is not None:
            unpack(args.previous, source / "previous", source / "assets")
            if sha256(source / "previous/tre") == sha256(source / "candidate/tre"):
                raise ValueError("Previous and candidate archives must use distinct Tre binaries")
        tls = source / "tls"
        tls.mkdir()
        if args.preview:
            original = (Path(__file__).parent / "haproxy.cfg").read_text()
            config = original.replace("log stdout format raw local0", "log ring@preview_logs local0")
            if config == original:
                raise ValueError("Expected the staging log directive for the preview")
            config = "\n".join(line for line in config.splitlines()
                               if not line.strip().startswith("server previous "))
            (tls / "haproxy-preview.cfg").write_text(config + """

ring preview_logs
    format raw
    size 4194304
    maxlen 1024
    timeout connect 5s
    timeout server 10s
    server collector ingress-logs:5514 log-proto octet-count
""")
        config = tls / "openssl.cnf"
        config.write_text("[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n"
                          "[dn]\nCN=tre-catalog-staging\n"
                          "[ext]\nsubjectAltName=DNS:localhost,DNS:ingress,IP:127.0.0.1\n")
        key = tls / "key.pem"
        key.touch(mode=0o600)
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "30",
                        "-config", str(config), "-keyout", str(key), "-out", str(tls / "cert.pem")],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        bundle = tls / "ingress.pem"
        bundle.touch(mode=0o600)
        bundle.write_bytes((tls / "cert.pem").read_bytes() + key.read_bytes())
        key.unlink()
        config.unlink()
        source.rename(STAGE)
    print(f"Prepared {STAGE}")


if __name__ == "__main__":
    main()
