# Tre 0.2.0-preview.1

The preview introduces Tre UI and a PostgreSQL-backed Tre Dots starter with
the Bụi Tre palette. The Linux archives were built from `34e1178` with
Gióng `1.6.36` at `d7791af`.

## Build an app from the starter

- **DataTable** uses the URL for search, sort order and pagination. A Tre
  route loader reads PostgreSQL with parameterized queries. Note links open
  the persisted row through a dynamic route.
- **SmartForm** uses the same POST action for native and enhanced forms.
  Invalid input returns 422 with the submitted draft and field state. A
  successful PostgreSQL write redirects back to the notebook. An absent
  detail returns 404.
- The ten UI views share Bụi Tre’s `#78D69A` accent and compile with the CLI.
  [Tre Docs](https://concacotdua.github.io/tre-framework/) ·
  [Tre Dots source](https://github.com/concacotdua/tre-framework/tree/34e1178/starters/postgres)

Linux AMD64 and ARM64 both passed install, migrate, serve, filter, write,
validation recovery and detail 404 with `epoll` and `io_uring`. The same
starter passed local macOS ARM64 packaging and the native and enhanced
browser flows on Chromium, Firefox and WebKit.
[Linux archive jobs](https://github.com/concacotdua/tre-framework/actions/runs/51616467861)

## Linux io_uring idle benchmark

The paired probe uses the same one-worker Gióng raw TCP request fixture,
8,000 connections, 36 seconds idle and three runs per version on each native
GitHub runner. Values are medians of those runs. Each p99 comes from timing
the first complete response on every held connection after the idle period.

| Linux runner | Idle process RSS | Tracked kernel wait-cache delta | First-request p99 |
| --- | ---: | ---: | ---: |
| AMD64 · 7.0.0-1018-aws | 8.070 → 8.203 MiB | 6.317 → 1.895 MiB | 51.547 → 51.155 µs |
| ARM64 · 7.0.0-1020-azure | 7.316 → 7.434 MiB | 6.317 → 1.900 MiB | 43.477 → 42.150 µs |

Moving from Gióng 1.6.35 to 1.6.36 freed about **579–580 bytes per idle
connection** in the measured wait-related kernel caches, around **70%** of
their baseline delta. Process RSS rose slightly and observed first-request p99
stayed close to baseline. The kernel estimate uses deltas from host-wide slab
counters, including the randomized kmalloc caches on these runners. The
numbers apply to the raw TCP fixture on these Linux kernels.
[AMD64 raw data](https://github.com/concacotdua/tre-framework/actions/runs/51615839426/artifacts/17780837487) ·
[ARM64 raw data](https://github.com/concacotdua/tre-framework/actions/runs/51615839426/artifacts/17779264281) ·
[Gióng release notes](https://github.com/giong-run/Giong/releases/tag/v1.6.36)

Reproduce on a native Linux host with at least two CPUs and access to
`/proc/slabinfo` using `bash bench/giong-idle/run.sh target/uring-idle`.
