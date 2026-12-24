# Tre roadmap

Tre is a community-maintained MIT framework. Contributors can build, test
and run it with a personal machine and free public GitHub Actions. The
framework is self-hostable and has no paid runtime or account requirement.

| Milestone | Scope | What to ship |
| --- | --- | --- |
| 0.1.0 | Tre CLI, native macOS development, TSX builds and Tre Dots with PostgreSQL | Verified Linux AMD64 and ARM64 packages, install and write/read smoke results, and a five-hour accelerated soak on each native runner |
| 0.2.0 | Tre UI in its own package, a reference app and public documentation | Eight to ten accessible primitives with a recognizable visual language, a complete demo flow and docs hosted on a free static service |
| 0.3.0 | Runtime extension experiments | One or two maintained extensions that validate lifecycle, permissions and error handling before a public API is frozen |
| 0.4.0 | Plugin API and developer tooling | A documented extension contract and reproducible evidence for any compiler or MCP-assisted workflow change |
| 0.5.0 | Community ecosystem | Compatibility checks, contributor documentation, example extensions and measured runtime improvements |

## Runtime research and upstream

Keep research alongside release work in bounded experiments. Start with
profiles for cold build, warm rebuild, request CPU, p99 latency, RSS and
startup. Record the baseline, runtime revision, workload and results so a
contributor can reproduce each comparison locally.

Start MCP work with compiler diagnostics and incremental build information.
Measure whether an optional local connector reduces repeated work or improves
the edit-to-feedback loop. Keep the compiler output deterministic and usable
with the ordinary CLI. Report build-time improvements separately from
editor-assistance improvements.

When evidence points to Gióng, reduce the finding to a small runtime-only
reproduction. File the finding with the commit, driver and measurements.
Offer a focused regression test and patch upstream for changes that belong
in the runtime. Keep research notes for the 0.2.0 announcement and label
prototype results until the tests pass on the published build.
