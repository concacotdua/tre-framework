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

## Tre 0.3.0 final gate

Confirm both Gióng changes are merged into the upstream repository, then pin
a reachable upstream revision that contains both changes. Refresh Cargo.lock
and commit the exact Tre candidate on `feat/tre-v030`. The candidate must
include the current `main` so it can be fast-forwarded without changing the
tested revision.

Set `TRE_RELEASE_COMMIT` to the exact Tre SHA before pushing the candidate.
Dispatch **Linux preview** once on `feat/tre-v030`. In addition to the
existing package and Catalog gates, this version runs the workspace tests
on both native Linux architectures and uses the ARM64 archive for one
50,000-client Live Regions run. The release workflow validates the archive
and binary hashes, verifies the raw SSE evidence, and writes release notes
and assets to the `tre-verified-release` workflow artifact.

Download that artifact from the successful run for the locked SHA. Verify
the included checksums before fast-forwarding `main` to the tested commit
and pushing the annotated `v0.3.0` tag. Publish the GitHub Release for the
existing tag using the verified notes and assets. Pushes of the locked
revision skip duplicate gates. Keep the run link with the release.
