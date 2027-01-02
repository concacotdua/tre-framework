# Changelog

All notable changes to Tre Framework are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.3.1]

### Fixed
- Generate the minimal starter's CLI pin from the running binary's version.
- Match the Gióng submodule and CLI diagnostics to the exact Gióng 1.6.45 dependency pin.
- Load and mount client islands on routes that declare a module, with server-rendered fallback content when JavaScript is disabled.

## [1.3.0] - 2027-01-02

### Added
- **Hybrid Client Islands & Opt-in SPA Zones (`tre_core::island`, `@tre/core`):** Compiler support for `client:load`, `client:visible`, `client:idle`, and `client:spa` directives in TSX/JSX plus `< 1.5 KB` zero-dependency client loader to balance compute across Gióng server and browser CPU/WASM.
- **SIMD HTML Escaping (`tre_ssr::html::escape_html`):** ARM64 NEON & x86_64 SSE2 16-byte SIMD vectorization — measured **3.66× speedup** (`1.67 → 6.12 GB/s`) on Apple M4 Pro.
- **Zero-Allocation RateLimiter Hot Path (`tre_router::middleware`):** Eliminated per-request `String` heap allocations on tracked keys.
- **Declarative `[security]`, `[cors]`, `[rate_limit]` in `tre.toml`:** Parsed by `tre doctor` and wired into `tre serve` (`SecurityHeaders` auto-applied to rendered pages).
- **`tre init <dir> --template minimal|postgres`:** New ultra-light `minimal` starter passing `tre test` in ~10ms.
- **Automated Minor-Release Gate & 10,000+ Adversarial Fuzzing (`scripts/minor-release-gate.sh`, `.github/workflows/ci-fast.yml`):** Automated Build + 34 Unit/Integration tests + 10,000+ security fuzz cases + E2E smoke on every PR.

## [1.2.0] - 2026-12-31

### Added
- **Declarative Media Mounts (`[[media.mounts]]` in `tre.toml`, closes #4):** Opt-in `GET` & `HEAD` media mounts in `tre serve` and `tre dev` with bounded segment matchers (`{hex32}`, `{version}`, `{slug}`, `{uuid}`), exact filename allowlists, symlink-escape rejection (`403`), Range `206`/`416`, `ETag`, `Cache-Control`, startup conflict checks, and `tre doctor` inspection.
- **Durable, Rate-Limited Job Progress (`@tre/jobs`, closes #6):** Added `002_job_progress.sql`, `SQL.reportProgress` (lease-fenced, same-transaction `pg_notify`, 1s SQL throttle), `SQL.resetProgress`, `SQL.getProgress`, `ProgressThrottler`, and Python/SQL worker example (`examples/job-progress-worker/worker.py`).
- **Auto-Generated Typed Routes (`tre typegen`):** Emits `.tre/routes.d.ts` (`TreRoutePattern`, `TreRouteParams`, `TreRouteMetaMap`) automatically during `tre dev` rebuilds and `tre build`.
- **Container Packaging (`tre build --docker`):** Emits a minimal distroless multi-stage `Dockerfile` and `.dockerignore`.
- **Zero-JS Out-of-Order Streaming SSR (`tre_ssr::zero_js_stream`):** Native Declarative Shadow DOM (`<template shadowrootmode="open">` + `<slot>`) streaming with 0 bytes of client JavaScript.
- **In-Memory Test Harness (`tre test`):** Verifies route compilation, media mount rules, and AOT SSR rendering in ~20ms without binding a TCP port.
- **Opt-in OpenTelemetry & Middleware Pack (`tre_router::otel`, `tre_router::middleware`):** W3C `traceparent` + OTLP JSON spans (`TRE_OTEL_ENDPOINT`), `SecurityHeaders`, `CorsPolicy`, and `RateLimiter`.
- **Reproducible Public Showdown (`bench/showdown.sh`):** End-to-end local verification & comparison script.

## [Unreleased] - v0.4.0

### Added
- `@tre/params`: Typed URL search parameter helpers for SSR and zero-JS routes.
- `@tre/auth`: Signed/encrypted HTTP-only cookie sessions with automatic CSRF protection for `<Form>`.
- `@tre/icons`: Compile-time SVG sprite extraction with zero client JavaScript.
- `@tre/motion`: CSS View Transitions and CSS Scroll-Driven Parallax primitives with zero client JavaScript.
- CLI `tre doctor --no-js` automated progressive-enhancement audit.
- Open-source governance files (`SECURITY.md` SLA update, `CHANGELOG.md`, and `.github/ISSUE_TEMPLATE/` forms).

## [0.3.0] - 2026-12-25

### Added
- Barrel imports for `@tre/ui`, `@tre/headless`, and `@tre/live`.
- Compiler auto-wiring of accessible IDs and labels for `<Card title>`, `<Form>`, and `<Field name>`, plus implicit `422` draft and validation error binding.
- `@tre/headless` optional progressive enhancement runtime (~1.14 KB gzipped) alongside the Bụi Tre dark theme (`ui.css`).
- `<LiveRegion>` server-sent events (SSE) over Gióng `io_uring` with zero-copy shared payloads (`Arc<[u8]>`), per-channel locks, 40ms burst coalescing, and PostgreSQL `LISTEN/NOTIFY`.
- `examples/tre-live-board`: 36-line real-time PostgreSQL starter with JavaScript-disabled fallback.

### Changed
- Pinned Gióng runtime with shared streaming and listener retry control.
- Expanded Tre Dev counters for live-region subscribers, pruning, oversize payloads, reconnects, and resyncs.

## [0.2.0] - 2026-11-15

### Added
- Bundled Bụi Tre UI primitives (`@tre/ui`) and dogfooded them in Tre Dots.
- `DataTable` URL-synced sorting and `SmartForm` validation with PostgreSQL integration.
- Dev traces linked to TSX sources and faster `tre dev --inspect` workflow.
- Paired Linux `epoll` and `io_uring` idle memory and wake-latency benchmark reports.

### Changed
- Source installation installs directly under the documented `tre` CLI command.
- Staged verified AMD64 and ARM64 release archives as drafts with updated install guides.

## [0.1.0] - 2026-10-01

### Added
- Initial community preview of Tre Framework (`tre-core`, `tre-compiler`, `tre-bundler`, `tre-ssr`, `tre-router`, `tre-cli`) on top of Gióng.
- HTML-first TSX compilation, file-based routing, and `tre init` / `tre check` / `tre build` / `tre serve` commands.
- Example apps (`tre-demo`, `tre-catalog`, `tre-cart`) and native accelerated CI pipeline.

[Unreleased]: https://github.com/concacotdua/tre-framework/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/concacotdua/tre-framework/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/concacotdua/tre-framework/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/concacotdua/tre-framework/releases/tag/v0.1.0
