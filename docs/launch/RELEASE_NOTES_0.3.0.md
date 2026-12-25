# Tre 0.3.0 release draft

Tre 0.3.0 focuses on TSX authoring, HTML-first headless controls, and live
updates from PostgreSQL. Follow the [roadmap](../ROADMAP.md) for the scope
and exit criteria.

## TSX and HTML-first controls

- Import views from `@tre/ui`, `@tre/headless`, and `@tre/live`. The compiler
  wires IDs and accessible labels for Card, Form, and Field and binds drafts
  and validation errors after a 422 response.
- Headless primitives use native forms, popovers, and dialogs. The optional
  enhancer adds keyboard behavior and navigation for supported controls.
  The Bụi Tre stylesheet uses `#78D69A` and adds styling without extra JavaScript.
- The [live board starter](../../examples/tre-live-board) uses a 36-line
  TSX route with PostgreSQL `LISTEN/NOTIFY`, form validation, and a refresh
  fallback for browsers with JavaScript disabled.

## Live Regions

Tre compiles read-only live fragments into the route and sends the rendered HTML
over server-sent events. Each region has its own lock. Tre batches PostgreSQL
notifications, applies jittered backoff on reconnect, and reports subscriber,
pruning, oversize, reconnect, and resync counters in Tre Dev.

Tre holds one shared payload per update. Gióng can write that allocation
directly to each HTTP/1 TCP stream. Retry and keepalive frames also reuse
shared immutable bytes. The release candidate depends on
[Gióng shared streaming](https://github.com/giong-run/Giong/pull/1184) and
[listener retry control](https://github.com/giong-run/Giong/pull/1183).

## Release evidence

- Verify the exact pinned revision and run the Rust workspace and package
  tests with a disposable PostgreSQL instance.
- Exercise headless and live-board flows in Chromium, Firefox, and WebKit
  with JavaScript enabled and disabled. Report the gzip size for the
  optional headless asset using the release build.
- Repeat the 50,000-client HTTP/1 SSE run on Linux `io_uring` with the
  released Gióng dependency. Publish the runner, architecture, exact
  binary checksum, payload, delivery count, peak RSS, and latency samples.
- Verify AMD64 and ARM64 release archives, Tre Dots installation and
  PostgreSQL smoke, hosted load results, and the macOS package before
  enabling the official draft workflow for this version. Publish after
  maintainer approval. [Release runbook](RELEASE_RUNBOOK.md)

A local candidate build served the optional `headless.js` asset at 1,186 bytes
with gzip and passed the headless and live-board flows on all three browsers.
The earlier 50,000-client OrbStack ARM64 backport run is development evidence.
The release numbers will come from the locked candidate with the upstream
changes.
