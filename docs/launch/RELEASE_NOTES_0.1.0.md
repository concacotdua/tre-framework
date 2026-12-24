# Tre 0.1.0

**Status · CI evidence pending.** Record the exact artifact checksums and
linked results for both Linux architectures before publishing the developer release.

## Scope

- Tre CLI with native macOS development using Gióng kqueue.
- Build TypeScript and supported TSX routes and layouts.
- Tre Dots starter with a PostgreSQL migration, a persisted form write
  and a dynamic note detail page.
- Linux AMD64 and ARM64 archives with a checked installation, migration,
  serve and write/read smoke test for each package.

## Release evidence

| Check | Linux AMD64 | Linux ARM64 |
| --- | --- | --- |
| Archive, install, migrate, serve and form write | Awaiting hosted CI | Awaiting hosted CI |
| Five-hour accelerated Catalog soak | Awaiting hosted CI | Awaiting hosted CI |

The accelerated check runs **300 GET/s for five continuous hours**
(600 windows and 5.4 million scheduled GETs per architecture). It uses
the matching shipped CLI, two Catalog replicas and synthetic PostgreSQL
data. The gate records p95/p99 latency, errors and drops, CPU per GET,
RSS drift and matching ingress request IDs. The record links to the
exact archive and GitHub Actions run.

## Known limitations

- Deploy previews on the Linux distributions listed in the install guide.
  Native macOS is for development in this version.
- The compiler implements a subset of TSX and CSS. Dev source mapping is
  available on loopback and uses VS Code URLs.
- The starter uses disposable dev data and has no application-level
  accounts. Catalog load results cover the tested read workload and runner
  topology.

## Community Verification

The continuous 24-hour Linux staging soak is a community verification
target. Contributors with a suitable runner can publish a reproduction
with the archive SHA-256, topology, SLO and complete window logs. The
five-hour accelerated workload has a different duration and density.
