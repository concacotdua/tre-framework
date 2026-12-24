# Tre 0.2 Discovery Log

Measured on native macOS arm64 with `tre 0.2.0-preview.1` at `fd6176a`,
Gióng 1.6.35 on `kqueue`, and a disposable PostgreSQL 17 database.

## 1. From a PostgreSQL request to its TSX handler

The Tre Dev panel and the read-only MCP tool `tre_dev_request_trace` use
the same Gióng capture. The compiler supplies the handler's declaration
location. In 30 independent captures, 20 writes and 10 reads matched their
route, status and exact source location. A deliberately delayed write
showed 158 ms in the database phase of a 170 ms end-to-end trace. Reading an
already-ready capture over local MCP had a p95 of 2.78 ms.

## 2. Native UI and a compiler feedback loop the agent can read

The UI fixture at `fd6176a` instantiated all 10 views in 1,789 HTML bytes
and 3,418 CSS bytes before compression. Chromium requested zero scripts
for that fixture. Tre Dots also passed its write-and-read flow with and
without JavaScript on Chromium, Firefox and WebKit. The next revision
adds the SmartForm view, which opts in to Tre's shared form enhancement,
and a server-driven DataTable that uses ordinary URLs and HTML.

`tre dev --inspect --mcp 127.0.0.1:8082` exposes
`tre_dev_build_status` to an authenticated local client. Ten cycles of
introducing and correcting a bad view prop returned the correct TSX
diagnostic and kept the last successful build serving during the error.
The p95 timings were 322 ms from edit to error, 320 ms from fix to ready,
and 6 ms for the successful compilation itself. The 300 ms source scan
interval is the first place to investigate for faster reload feedback.

Qwik already resumes behavior from SSR and lazy-loads handlers. Next.js
renders layouts and pages as Server Components by default and uses
Client Components for client interactivity. The demonstrated Tre result
is native TSX views paired with request and compiler diagnostics on the
same local dev session. A ranking against other frameworks requires the
same app, features and runners. [Qwik resumability](https://qwik.dev/docs/concepts/resumable/) · [Next.js Server and Client Components](https://nextjs.org/docs/app/getting-started/server-and-client-components)

Gióng 1.6.36 is available. Its long-idle receive change targets Linux
`io_uring`. To evaluate it for Tre, measure idle kernel memory and first
request latency after wake-up on Linux. The macOS results here apply to
1.6.35. [Gióng 1.6.36 release notes](https://github.com/giong-run/Giong/releases/tag/v1.6.36)

## Reproduce

Run Tre Dots with a disposable database, an exported `TRE_MCP_TOKEN`
and `tre dev --inspect --mcp 127.0.0.1:8082`. Run
`scripts/verify-dev-trace.mjs` and `scripts/verify-dev-loop.mjs` with Node
and the dev URL, MCP URL and path to the scaffold's `src/routes`. The trace
test writes 20 notes. The dev-loop test temporarily edits and restores the
scaffold's layout.
