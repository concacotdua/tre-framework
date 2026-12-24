#!/usr/bin/env python3
"""Reject ignored paths even if they were added with git add --force."""

import subprocess
import sys


def git(*args, **kwargs):
    return subprocess.run(("git", *args), stdout=subprocess.PIPE, **kwargs)


if len(sys.argv) == 1:
    paths = git("ls-files", "-z", check=True).stdout
else:
    paths = git("ls-tree", "-rz", "--name-only", sys.argv[1], check=True).stdout

if not paths:
    sys.exit(0)

ignored = git("check-ignore", "--no-index", "--stdin", "-z", input=paths)
if ignored.returncode == 1:
    sys.exit(0)
if ignored.returncode != 0:
    sys.exit(ignored.returncode)

print("Remove these ignored paths from Git before continuing:", file=sys.stderr)
for path in ignored.stdout.split(b"\0"):
    if path:
        print(f"  {path.decode(errors='backslashreplace')!r}", file=sys.stderr)
sys.exit(1)
