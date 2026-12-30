# Tre SaaS vs Next.js standalone cold start

Run on a Linux host with local Docker, from a clean Tre checkout with the
Gióng submodule initialized. The Linux Actions jobs use this same script
on AMD64 and ARM64 runners.

```sh
bash bench/cold-start/run.sh /tmp/tre-cold-start-results
```

The script builds the candidate CLI at the checked-out SHA. It runs
`tre build --docker` for `starters/saas` and supplies that same binary to
the generated Dockerfile through its named `tre_cli` build context. That
lets an unpublished candidate use the same packaging path as a release.

Both apps read and filter the same seeded PostgreSQL dashboard. The
comparison covers the dashboard HTML response. Each app gets a two-CPU
quota. Seven alternating rounds measure from immediately before
`docker start` on a pre-created container until the complete first HTTP
200 containing the seed data. The size is Docker's local image `Size` and
RSS is PID 1's `VmRSS` after the same 20 filtered requests. The Tre gate is
image size under 25 MB, median cold start under 50 ms, and maximum RSS
under 40 MB.

Three extra Tre starts enable its route profiler. Timestamped container
logs show release loading, validation, Gióng worker startup and when the
TCP listener opens. The first route profile contains the PostgreSQL,
loader and render times. These three starts are excluded
from the gate. Raw samples, image IDs, source SHAs and logs remain available
when a threshold fails.
