# Changelog

All notable changes to Tre Framework are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased] - v0.4.0

### Added
- `@tre/params`: Typed URL search parameter helpers for SSR and zero-JS routes.
- `@tre/auth`: PostgreSQL-backed HTTP-only sessions with automatic CSRF protection for `<Form>` and the `tre auth create` command.
- `@tre/icons`: Compile-time SVG sprite extraction with zero client JavaScript.
- `@tre/motion`: CSS View Transitions and CSS Scroll-Driven Parallax primitives with zero client JavaScript.
- CLI `tre doctor --no-js` automated progressive-enhancement audit.
- Open-source governance files (`SECURITY.md` SLA update, `CHANGELOG.md`, and `.github/ISSUE_TEMPLATE/` forms).

## [0.3.0]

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
