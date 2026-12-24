# Tre 0.2.0

Tre UI brings ten Bụi Tre components to the Tre CLI. The Tre Dots starter
uses the same kit to read and write a local PostgreSQL database.
[Tre Docs](https://concacotdua.github.io/tre-framework/)

## Tre UI and Tre Dots

- **DataTable** reads from a route loader with PostgreSQL parameters.
  Search, sort order, and pagination stay in the URL. Note details use a
  dynamic route and return 404 when the row is absent.
- **SmartForm** uses the same POST action with or without JavaScript.
  Invalid input responds with 422 and preserves the draft. A successful
  write responds with 303. The starter was checked on Chromium, Firefox
  and WebKit.
- Tre Dev exposes Gióng request timings and exact TSX handler locations.
  An authenticated, loopback MCP session can read the same trace and the
  last compiler diagnostic. The last successful build continues to serve
  after a failed edit.

## Release evidence

The workflow inserts the verified Linux results here when it prepares the draft.

The accelerated check runs **300 GET/s for five continuous hours** per native
Linux architecture. Each run requires 600 passing windows, the exact
shipped CLI archive, two Catalog replicas and successful ingress
reconciliation. The Linux archives also pass the Tre Dots smoke on
`epoll` and `io_uring`. Native macOS tooling is verified by the hosted
`kqueue` job.

## Gióng 1.6.36 and idle Linux connections

In a paired native Linux raw TCP fixture, the tracked kernel wait-cache
delta was about **70% smaller**, or **579–580 bytes per idle connection**.
The probe holds 8,000 connections for 36 seconds and compares three runs
per version and architecture. Values below are medians of the runs.

| Linux | Idle process RSS | Tracked kernel wait-cache delta | First-request p99 |
| --- | ---: | ---: | ---: |
| AMD64 | 8.070 → 8.203 MiB | 6.317 → 1.895 MiB | 51.547 → 51.155 µs |
| ARM64 | 7.316 → 7.434 MiB | 6.317 → 1.900 MiB | 43.477 → 42.150 µs |

The RSS column measures the server process. Kernel figures measure changes
in wait-related slab counters on the two native Linux 7.0 runners.
First-request latency stayed close to baseline in this fixture.
[Raw benchmark artifacts](https://github.com/concacotdua/tre-framework/actions/runs/51615839426) ·
[Gióng 1.6.36](https://github.com/giong-run/Giong/releases/tag/v1.6.36)

## Known limitations

- Linux AMD64 and ARM64 are the packaged targets. macOS is supported for
  native development from source.
- Tre compiles a subset of TSX. Editor links use VS Code URLs and Dev/MCP
  diagnostics are local to development.
- Tre Dots is a starter without application accounts. The accelerated
  Catalog soak exercises a synthetic PostgreSQL read workload. The
  continuous 24-hour run remains a separate community verification target.
