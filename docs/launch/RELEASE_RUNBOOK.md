# Tre Preview release runbook

## Community and zero-cost

Use existing Macs for native dev checks and standard public GitHub Actions
runners for Linux packages and smoke tests. All default workflows skip
private repositories. Contributors can reproduce the checks using
free tools and a disposable PostgreSQL instance they control.
[GitHub runner specifications](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

## Freeze and verify

1. Record the Tre revision, Gióng gitlink and version, then verify the
   Cargo, CLI, archive and tag versions agree. Include the MIT license and
   archive SHA-256 in the package.
2. On native AMD64 and ARM64, install the exact package. Run the Tre Dots
   migration, build and serve the starter, then submit a form and read the
   saved note from PostgreSQL. Record evidence for each architecture.
3. Once the package jobs pass, start the five-hour Catalog load gate on
   each architecture at 300 scheduled GET/s. The Catalog archive records
   the shipped CLI archive digest and the job compares both CLI binaries
   before serving. Require 600 passing windows, a terminal completion
   record, unchanged replica identities and a successful ingress ID join.
   Track the 0.1% combined error/drop budget, 30/75 ms latency bounds,
   600 µs CPU/GET, a 16 MiB peak and +2 MiB final RSS drift.
   Stream buffered HAProxy logs to the local TCP collector and check every
   probe ID against its output.
4. Fill in the exact architecture results and artifact hashes in the
   release notes after CI. Preview releases use the GitHub pre-release
   flag. Get release approval before publishing. Record extended 24-hour
   runs independently under Community Verification.

Public pushes and pull requests run the native macOS checks and Linux
smoke matrix. Pushes to public main, version tags and public CI dispatches also run
the five-hour matrix. Package builds run in separate jobs from the soak
to leave time for setup and ingress reconciliation within the hosted
runner limit. [GitHub Actions limits](https://docs.github.com/en/actions/reference/limits)

For an official release, set `TRE_RELEASE_COMMIT` to the exact source
revision and dispatch **Linux preview** on the branch that contains it.
After both Linux package and soak lanes, and the hosted macOS job, pass,
the workflow checks the version, digest, Gióng revision, smoke results
and per-window evidence. It attaches the verified files to a GitHub
draft for maintainer review. Publish the draft in GitHub after approval.

For a local wiring check, use the accelerated runner's `--smoke` option
on native Linux. It runs one short window and labels its output
`accelerated-smoke`. Use the full runner for release evidence.

## Tre 0.3.0 fast gate

Pin official Gióng 1.6.37 and compare the packaged sources with the
already-published 0.3.0 crates before preparing the GitHub tag.
The fast workflow runs unit tests, builds and installs the Linux archives,
and checks Tre Dots in Chromium, Firefox and WebKit with JavaScript on and
off. The existing macOS job verifies the native build and runtime. The fast
workflow skips the Catalog soak and the 50,000-client release benchmark.

After the exact commit passes, verify the packages against their SHA-256
files, fast-forward main to that commit and release the verified tag.
Update the Pages install links after the release assets are public.
