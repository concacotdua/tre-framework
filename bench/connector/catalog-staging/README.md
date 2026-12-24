# Isolated Catalog staging on OrbStack

Run these commands from the Tre repository root. This stack uses the existing
`tre-framework-tre-linux:latest` verification image, two verified Catalog
archives, a dedicated PostgreSQL database and HAProxy. Use archives built for
the OrbStack VM architecture.

```sh
python3 bench/connector/catalog-staging/prepare.py "$PREVIOUS_ARCHIVE" "$CANDIDATE_ARCHIVE"
docker --context orbstack compose -f bench/connector/catalog-staging.compose.yml up -d ingress
docker --context orbstack compose -f bench/connector/catalog-staging.compose.yml run --rm -T tre-linux
```

`prepare.py` verifies both archives and their members, merges the immutable
release assets and creates a 30-day staging certificate. The project
`tre-catalog-staging` publishes HTTPS at `https://127.0.0.1:18443`. The HAProxy
control socket stays on the project's private volume. Each replica uses a
PostgreSQL reader and runs the Catalog preflight before ingress starts.

```sh
curl --cacert target-linux/catalog-staging/tls/cert.pem https://127.0.0.1:18443/_tre/ready
docker --context orbstack compose -f bench/connector/catalog-staging.compose.yml ps
docker --context orbstack compose -f bench/connector/catalog-staging.compose.yml stop replica-a
docker --context orbstack compose -f bench/connector/catalog-staging.compose.yml start replica-a
```

The verifier switches previous → candidate → previous at the pilot GET rate,
checks bytes from the independent asset origin, then kills the application in
`replica-a` under load. It reports the transition separately from sustained
traffic on `replica-b` and restores both candidate replicas before exiting. Run
one verifier at a time for this project.

## Extended verification

```sh
TRE_STAGING_EXTENDED=1 docker --context orbstack compose \
  -f bench/connector/catalog-staging.compose.yml run --rm -T tre-linux
```

The extended verifier sends 204,000 scheduled GETs in 30-second windows through
HAProxy, then alternates six process interruptions between the two replicas.
It verifies both abrupt exit and graceful shutdown at the pilot rate, and abrupt
exit at 800 GET/s. Each exercise checks the traffic before the signal, during
the transition and on the surviving replica, then times the restarted replica
until HAProxy serves it again. It records connection retries and redispatches
from HAProxy.

Each replica samples the Tre process RSS, high-water RSS and open file
descriptors. The gate allows at most 16 MiB peak process RSS. The end-to-start
comparison uses the same nominal load after warmup and cooldown, with a
2 MiB RSS and four-descriptor drift budget. This is a test budget for the Tre
process, separate from the memory of PostgreSQL, HAProxy and the containers.
The verifier also checks certificate validation, the read-only HTTP route and
the database role. The evidence is written to
`target-linux/catalog-staging/dense-results/run.*/verification.jsonl`.

`giong-runtime-check.sh` runs selected tests against the pinned Gióng checkout
with both drivers. `giong-driver-compare.sh` compares both drivers under the
same separate loopback capacity harness and runs the Gióng HTTP unit suite.
Run these on the Linux verification runner with its normal disposable database,
separately from the timed staging suite.

## Continuous ingress soak

```sh
TRE_STAGING_SOAK_SECONDS=3600 TRE_STAGING_REQUIRE_GZIP=1 docker --context orbstack compose \
  -f bench/connector/catalog-staging.compose.yml run --rm -T tre-soak
```

Start the candidate replicas through the ingress before running `tre-soak`.
The soak reads the metrics volume without write access and has no HAProxy
admin socket. The ingress and the separate `tre-linux` fault verifier share
the admin volume. Use a new project for staging that previously used
`/control/admin.sock` so the old socket path is absent.

The verifier sends 200 scheduled GETs per second across both candidate
replicas through HAProxy TLS. It checks each 30-second window for arrivals,
errors, p95/p99, traffic on both original processes, CPU and peak RSS. The
final record also checks RSS and file descriptor drift. Evidence is written to
`target-linux/catalog-staging/dense-results/soak.*/verification.jsonl`.
The CPU gate uses the Tre processes' `schedstat` run time. Each window also
reports `cpuUserUsPerGet` and `cpuKernelUsPerGet` from Linux process CPU
ticks. These counters cover the two Tre processes, including kernel work
charged to them. HAProxy, PostgreSQL and the generator run separately.
If a window misses its SLO, compare scheduled latency with launch lag and
response latency. The drop breakdown distinguishes an arrival that missed its
deadline from one that found the generator's in-flight budget full.
Each lane arms the timer for its last arrival 3 ms early, then rechecks the
original due time before sending. The window boundary and all latency and
drop checks still use the scheduled time.

Each scheduled request gets a probe ID. HAProxy captures the ID in its access
log and removes the header before forwarding to Tre. The verifier retains
one sent request per lane per window, the 128 slowest or failed requests per
lane from 25 ms onward, and up to 128 drop decisions per lane. It keeps a
clock offset for each window to align client times with the access log.
Collect `docker logs --timestamps --follow` for the ingress from before the
verifier starts until it finishes. Keep the stream on the host so Docker's log
rotation cannot discard earlier windows. Pipe the saved stream into
`python3 bench/connector/catalog-staging/check-request-trace.py "$SOAK_LOG"`
to verify request counts and join the timing samples by ID. The checker marks a
proxy request date that precedes dispatch as ambiguous only if Docker's log
timestamp corroborates the match. Report the proxy's relative timings and the
client's scheduled latency separately.

For a diagnostic run, record an independent timer on macOS and another on a
spare Linux guest CPU. Start both before the verifier, keep them for the
entire diagnostic run, and compare each `late` record's `wokeWallNs` with the
affected requests. A gap seen by the guest timer and both Bun lanes points to
a shared scheduling delay. A coincident host timer gap narrows the search
further. A quiet timer on a spare CPU cannot rule out a stall on the lanes'
CPUs. The probe does not issue requests or participate in SLO acceptance.

```sh
python3 bench/connector/catalog-staging/wake-probe.py --label host --seconds 3600
# Run the same file on a spare Linux guest CPU with --label guest.
```

For release acceptance, prepare the exact rollout archive and prior release
infrastructure and run the same mode for 86400 seconds on an uninterrupted
runner. Inspect the terminal `soak-complete` record and artifact SHA-256
before accepting either duration.

```sh
python3 bench/connector/catalog-staging/check-soak.py "$SOAK_LOG" \
  --duration 3600 --candidate-sha256 "$CANDIDATE_SHA256"
```

Set `CANDIDATE_SHA256` from the archive you intend to qualify. The checker rejects
incomplete logs, different archives, gaps, failed windows and inconsistent totals.

To stop the isolated stack and keep its local database volume, run:

```sh
docker --context orbstack compose -f bench/connector/catalog-staging.compose.yml down
```
