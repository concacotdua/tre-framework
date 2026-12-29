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
3. For a release that requires a soak, dispatch the five-hour Catalog
   load gate on the locked commit. It runs on each architecture at
   300 scheduled GET/s after the package jobs pass. The Catalog archive records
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
smoke matrix. The five-hour matrix requires a manual dispatch with
`accelerated_soak` enabled and `TRE_RELEASE_COMMIT` matching the run SHA.
Package builds run in separate jobs from the soak to leave time for setup
and ingress reconciliation within the hosted runner limit. [GitHub Actions limits](https://docs.github.com/en/actions/reference/limits)

For an official release, set `TRE_RELEASE_COMMIT` to the exact source
revision and dispatch **Linux preview** on the branch that contains it.
For an official release that requires a soak, select `accelerated_soak`
and record the run ID. After both Linux package and soak lanes, and the
hosted macOS job, pass,
the workflow checks the version, digest, Gióng revision, smoke results
and per-window evidence. It attaches the verified files to a GitHub
draft for maintainer review. Publish the draft in GitHub after approval.

For a local wiring check, use the accelerated runner's `--smoke` option
on native Linux. It runs one short window and labels its output
`accelerated-smoke`. Use the full runner for release evidence.

## Tre 0.3.0 fast gate

Tre `v0.3.0` shipped with official Gióng 1.6.37 and matching sources on
GitHub and crates.io. Its fast workflow verifies unit tests, Linux archives,
Tre Dots in Chromium, Firefox and WebKit with JavaScript on and off, and
the native macOS CLI. The Catalog soak and 50,000-client benchmark apply
to the separate Tre 0.4.0 gate.

## Tre 0.4.0 final gate

Tre `v0.4.0` includes the published `v0.3.0` commit in its history. Gióng
1.6.39 contains [manual PostgreSQL listener reconnect](https://github.com/giong-run/Giong/pull/1183)
and [shared HTTP stream buffers](https://github.com/giong-run/Giong/pull/1227).
Pin the official tag and the exact registry version, and verify the crate
sources against that tag. The live transport uses `BodySender::send_shared`
and `Listener::set_auto_reconnect(false)`.

Commit the final, clean checkout. Set `TRE_RELEASE_COMMIT` to its exact
SHA. Dispatch **Linux preview** once on that branch with `accelerated_soak`
enabled and record the run ID.
The locked run checks upstream ancestry, macOS native tests, Linux
AMD64/ARM64 workspace and starter verification, the retained 50,000 SSE
gate and the five-hour Catalog soak on both exact Linux archives. Require
600/600 windows per architecture and verify the uploaded
`tre-verified-release` checksums against the run provenance. Review the
assembly and evidence before any release tag or publication.

## Tre 1.0 release candidate

Before locking `1.0.0-rc.1`, check the [public API freeze](../PUBLIC_API.md),
both native Linux packages, macOS and the browser matrix. Verify the transport
features with real Tre routes. Check the parallel gRPC loader against the
HTTP/1.1 JSON control on epoll and io_uring with sustained post-warm-up RSS.
Require the agreed p99 advantage and a stable RSS delta below 1 MiB. Verify
HTTP/3 negotiation on the actual Tre listener. The public SaaS comparison
records the snapshot it measured.

Once those checks pass, pin the official Gióng dependency and the source
revision. Dispatch the accelerated Catalog matrix once for that locked RC.
Require 600/600 windows per Linux architecture on matching archive hashes
and the exact ARM64 archive to pass Live Regions. If the gate fails, retain
the job logs and artifacts for diagnosis.

Stable promotion requires audited version metadata and fresh packaging
checks. The stable archives have their own checksums. The five-hour evidence
identifies the tested RC archives and its source revision. Reconcile the
tag, registry and release assets before announcing stable.
