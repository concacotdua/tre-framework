# Tre benchmarks

## Direct comparison with `giong-web`

On Linux, point `TRE_DATABASE_URL` at a disposable PostgreSQL database and run:

```sh
TRE_BENCH_DRIVER=epoll bash bench/giong-direct.sh
TRE_BENCH_DRIVER=io_uring bash bench/giong-direct.sh
```

Both release servers use the same Gióng revision, one worker and a two-connection PostgreSQL pool. `/memory/1` renders task data from an in-memory handler. `/tasks/1` runs the same parameterized SQL on each server. Both responses have the same visible task detail, and the Tre document includes its browser enhancement metadata and script reference. The script checks the response content and records document bytes, then takes five closed-loop measurements at 1 and 32 connections with the same client. Target order alternates between runs. The script also reports each server's peak RSS. Use these results for a server-side microbenchmark. Browser interaction and production capacity at a fixed offered load need separate measurements.

The [Linux connector](connector/README.md) runs this comparison when the `giong-first` suite is selected explicitly.

## Notes rename benchmark

Point `TRE_DATABASE_URL` at a disposable PostgreSQL database and run `TRE_BENCH_DRIVER=epoll bash bench/notes-regions-bench.sh` from Linux. Use `io_uring` for the other driver. The `giong-first` connector suite also runs this probe.

The benchmark uses a separate 30-note table and measures a save on the list or detail page. For each page, it runs the Tre region adapter, a region response built by hand over the same Gióng router and form boundary, and the native `POST → 303 → GET` flow. All variants share the Rust mutation, database pool, HTTP middleware and browser assets. The driver checks each response status, tracks revisions and records a digest of the patch after removing the revision value. This isolates region adapter overhead and the savings from returning part of a page.

The defaults are five rotated runs per variant and page on one worker, with a two-connection pool limit and 3,000 saves paced at 1,500 saves per second. Set `TRE_NOTES_BENCH_RUNS`, `TRE_NOTES_BENCH_COUNT` or `TRE_NOTES_BENCH_RATE` to change them. Each JSON record includes the actual rate, application-issued `SELECT` and `UPDATE` counts, response body bytes with identity encoding, CPU time per save summed across server threads, peak process RSS, HTTP latency and load-generator delay. CPU excludes PostgreSQL and the client. The timed window starts after the page and its prepared statements have warmed up. Body bytes cover the HTTP responses for the save flow. Initial page assets, HTTP headers and browser paint are measured outside this probe.

## Cart quantity benchmark

The separate [Cart application](../examples/tre-cart/README.md) reuses the same load generator and reports the same metrics for one mutation that updates two regions. Set `TRE_DATABASE_URL` to a disposable PostgreSQL database and run `TRE_BENCH_DRIVER=epoll bash bench/cart-regions.sh benchmark` or select `io_uring`. The Linux connector's `giong-first` suite also verifies both updated regions in Chromium, including an older response arriving after a newer save.

### Cart against Next.js and TanStack Start

[Recorded results from 20 November 2026](results/cart-frameworks-2026-11-20.md) link to every measured sample and its environment.

The Cart fixture compares a native Tre region action, a Next.js Server Action with React state updated from the returned values, and a TanStack Start server function with TanStack Query updated via `setQueryData`. All three execute the same PostgreSQL statements from `examples/tre-cart` and use two-connection pools. The enhanced path updates the visible line and total with one `POST` and one SQL statement. The native form is exercised with JavaScript disabled and can redirect to the updated document. The production builds and exact JS dependencies are pinned in `bench/fixtures/cart-frameworks`.

On Linux with Node, Bun, Rust, Chromium dependencies and a disposable database in `TRE_DATABASE_URL`:

```sh
(cd bench/fixtures/qwik && bun install --frozen-lockfile && bunx playwright install chromium)
TRE_BENCH_DRIVER=io_uring bash bench/cart-frameworks.sh | tee cart-frameworks.log
python3 bench/cart-frameworks-summary.py cart-frameworks.log
```

Chromium opens fresh contexts and measures bytes on the wire and submit-to-DOM time. For server load, the client captures each production framework's actual browser request and replays its protocol with current cart IDs and revisions. Each run warms the pool, paces 30 independent cart lanes and checks all resulting revisions, line amounts and totals. The runtime has one logical CPU per process. The load generator uses a second CPU when one is available. CPU and RSS include the app process. The database and browser run outside that process. Save body bytes use the actual negotiated encoding, and the scheduled latency includes load-generator lag. The summary marks load groups as matched when all arms complete their writes with zero errors, zero final-state mismatches, exactly one update and no reads per save, and at least 98% of the offered rate. The default is five five-second samples at 300 and 900 writes per second. Change the duration with `TRE_CART_FRAMEWORK_SECONDS` for longer GC and memory observations.

The explicit `compare` connector suite runs this experiment alongside its existing Qwik comparison. Results apply to this Cart workload and dependency set.

## Catalog region cache

Run `bash bench/catalog-cache.sh` on Linux with a disposable `TRE_DATABASE_URL` and the pinned Qwik City Playwright dependencies. The script compares cached and uncached reads of the same Tre binary using the same HTML bodies, and checks that a product edit refreshes its public projections on the first subsequent read. See the [report and raw measurements](results/catalog-cache-2026-11-20.md).

## Gióng Catalog pilot SLO

Run `bash bench/pilot-catalog.sh` on Linux with a disposable PostgreSQL database and the pinned Playwright dependencies from `bench/fixtures/qwik-city`. The script builds a separate copy of the app with the public CLI and applies its migration. It checks native navigation, discovery, the cold mobile path and the paced read workload against the [pilot SLO](../apps/giong-catalog/slo.json). The Linux connector runs this stage when `giong-first` is selected explicitly.

`bash bench/connector/run-linux.sh pilot-release epoll` runs the pilot through a loopback TLS proxy. The gate uses independent app artifacts and an immutable asset store, tests database disconnect and silence at 200 GET/s, switches versions with live browser tabs under traffic, and records a five-minute soak. It packages the verified candidate on success. `all epoll` runs the correctness subset, and `giong-first epoll` runs the full pilot gate. See the [pilot runbook](../apps/giong-catalog/README.md).

## Marketplace resumability

Run `bash bench/marketplace-resume.sh` on Linux with the pinned Playwright dependencies from `bench/fixtures/qwik-city`. The same Rust-rendered marketplace serves an eager warm-up and event-driven resume mode. The probe uses cold Chromium contexts, HTTP body parity checks and a mobile-like network/CPU profile. `TRE_MARKETPLACE_REPEATS` sets the per-mode sample count for 48 cards and `TRE_MARKETPLACE_SCALING_REPEATS` sets the count for the 12- and 192-card checks. The Linux connector runs this stage in `dogfood` and `all`. See the [report and raw samples](results/marketplace-resume-2026-11-20.md).

## Direct comparison with Qwik

Run on the same Linux host with Rust, Bun, Chromium dependencies and curl. The fixture uses Qwik core 1.20.2 with the official Qwik optimizer and production Vite builds. Both routes serve a resumable counter with two handlers and initial value `42`. The browser gate checks SSR and actual DOM updates before the load generator starts.

```sh
(cd bench/fixtures/qwik && bun install && bunx playwright install chromium)
TRE_BENCH_DRIVER=epoll ./bench/compare.sh | tee tre-vs-qwik-epoll.log
TRE_BENCH_DRIVER=io_uring ./bench/compare.sh | tee tre-vs-qwik-io_uring.log
```

The runner starts `tre serve` and a Bun adapter running Qwik SSR. The Tre counter HTML is pre-rendered at startup. Treat server timing here as a comparison of the deployed fixtures and measure dynamic SSR separately with Task Board. The epoll load generator warms up each target, sends an equal number of requests to both and alternates target order between repeats. It reports measured sample counts, throughput and nearest-rank latency percentiles. The browser probe measures encoded response bytes and time from a browser-dispatched click to the expected DOM update. For a published result, capture an exact dependency lock and collect isolated, resource-matched runs and browser samples under representative conditions.

Set `TRE_BROWSER_SAMPLES=30` for 30 JavaScript-enabled, fresh-context counter journeys per target. The probe alternates target order and logs the sample number and browser version with each observation. The JavaScript-disabled guard runs once per target. The Linux connector uses frozen package locks and records their SHA-256 fingerprints with each suite.

For a targeted Tre A/B of the epoll p99, pass the two release binaries and `tre-bench` to `bash bench/epoll-tail.sh <baseline-tre> <candidate-tre> <tre-bench> <server-cpu> <client-cpu>`. The probe checks that both binaries produce byte-identical Counter artifacts, rotates RC, candidate and candidate with 50 µs spin, and logs p95/p99 plus server CPU ticks. Run on an isolated Linux host for release decisions. The closed-loop result is a regression signal for this fixture. Use paced arrivals at a fixed SLO to compare capacity or to choose a spin value for production.

## Kernel smoke benchmark

```sh
bun bench/kernel.mjs
```

This Bun microbenchmark measures initial container resume and subsequent updates using mocked DOM and an in-memory handler. Its gzip result covers the minified source kernel and snapshot codec. The browser probe above measures bytes from the served fixtures.

## Runtime probes

```sh
cargo build --locked --release --manifest-path bench/Cargo.toml
GIONG_DRIVER=epoll bench/target/release/tre-bench tre
GIONG_DRIVER=io_uring bench/target/release/tre-bench tre
```

The self-hosted Tre probe is for driver diagnostics. All workers must bind the same nonzero port. Use `TRE_BENCH_ADDR` to choose the bind address and `TRE_WORKERS` to set worker count. `js_ssr_baseline.js` is a Bun transport and render microbaseline. Historical loopback results used that baseline and a single reachable Tre worker, so a new direct-comparison result requires rerunning the matched fixtures.

## Task Board against Qwik City

```sh
(cd bench/fixtures/qwik-city && bun install && bunx playwright install chromium)
TRE_BENCH_DRIVER=epoll ./bench/dogfood.sh
```

Set `TRE_DATABASE_URL` and `TRE_QWIK_DATABASE_URL` to separate, freshly provisioned benchmark databases on the same PostgreSQL instance before running on a bare host. The [Linux connector](connector/README.md) provisions both databases for a container run. The runner applies the same schema and seeds, builds the production apps, verifies behavior with Playwright, checks that Tre data survives a process restart and then measures the list and detail routes. Both servers use a two-connection pool by default. Set `TRE_BENCH_DRIVER=io_uring` for the other Giong driver. See [the app parity spec](../docs/TRE_APP_PARITY_SPEC.md) for the contract and publication procedure.

To measure at matching offered loads, set `TRE_BENCH_OFFERED_RPS='500 2000 5000'` for the Task Board runner. The open-loop client schedules arrivals regardless of response time and reports status/body errors, timeout, transport errors, scheduler drops and in-flight drops separately. Its successful latency percentiles include scheduler delay. Keep the error and drop counts with every percentile. For resource-isolated runs, invoke `bun bench/open-loop.mjs <url> <rps> <seconds>` on the load host with each production server reachable.

## Linux release and worker verification

Run the Rust suites with each Giong driver, then probe both release servers with fresh HTTP connections to one port per process.

```sh
GIONG_DRIVER=epoll cargo test --locked --workspace
GIONG_DRIVER=io_uring cargo test --locked --workspace
python3 bench/verify-workers.py
```

The worker probe defaults to two workers and both drivers. Use `TRE_TEST_WORKERS=4` or `TRE_TEST_DRIVERS=epoll` to select a specific run. The probe checks startup driver logs and a real HTTP response from every worker, a 404 for an unknown QRL and access to both generations of kernel and handler files during overlapping releases. Its concurrent write check runs against the in-memory `tre-task-board` fixture. Set `TRE_TEST_DATABASE_URL` to a dedicated test database to exercise PostgreSQL loaders on every worker of `tre serve` too. The Linux connector includes this database. For browser checks of PostgreSQL writes and the standalone counter, run both comparison scripts once per driver with `TRE_BENCH_DRIVER=epoll` and `TRE_BENCH_DRIVER=io_uring`.

The Chromium probes run fresh contexts with JavaScript off and on. Counter output records navigation-to-click and click-to-DOM-update separately, using browser-dispatched clicks. The probes report encoded bytes for completed HTTP responses as observed by Chromium DevTools, including JS and document breakdowns. Task Board submits the literal title `<task> & review` in both modes and checks both the escaped response HTML and the displayed text.

For a local compatibility smoke test, set `TRE_BROWSER_EXECUTABLE` to a Chromium-based browser executable. Run the probe on the machine with that browser and make sure both fixture URLs are reachable from it. For Brave on macOS, use:

```sh
TRE_BROWSER_EXECUTABLE='/Applications/Brave Browser.app/Contents/MacOS/Brave Browser' \
  bun bench/fixtures/qwik/browser.mjs "$TRE_COUNTER_URL" "$QWIK_COUNTER_URL"
```

`bench/fixtures/qwik-city/parity.mjs` supports the same override for the two Task Board URLs. Keep the Playwright-pinned Chromium build for the reproducible comparison lane.

## Gióng-First TSX and PostgreSQL

Use a fresh disposable PostgreSQL database for the Gióng-First TSX Task Board. On Linux, install the pinned Playwright package in the Qwik City fixture, Chromium and its system dependencies, then run the standalone Tre fixture.

```sh
(cd bench/fixtures/qwik-city && bun install --frozen-lockfile && bunx playwright install --with-deps chromium)
TRE_DATABASE_URL='postgres://USER:PASSWORD@HOST/DB' bash bench/giong-first.sh
```

The runner builds `examples/tre-demo/giong-first/routes`, applies the shared Task Board schema and runs `tre serve`. Chromium opens a fresh context for each JavaScript mode, reads seeded PostgreSQL data, submits a form and verifies that the escaped task title survives reload. It reports initial transfer bytes, navigation time, submit-to-visible-row time and the first client click-to-DOM sample. Set `TRE_BROWSER_EXECUTABLE` to use an installed Chromium-based browser, such as Brave.

The Chromium run also checks enhanced navigation within one release, full-document recovery across releases, a lost POST response and a missing enhancement module. The Linux connector includes this probe in `all` and exposes it separately as `giong-first`.

With `wrk` installed, set `TRE_GIONG_FIRST_WRK=1` to load the same PostgreSQL-backed SSR route after browser verification. The defaults are 2 client threads, 50 connections and 10 seconds. `TRE_WRK_THREADS`, `TRE_WRK_CONNECTIONS`, `TRE_WRK_DURATION`, `TRE_WORKERS`, `TRE_DB_POOL_PER_WORKER` and `TRE_BENCH_DRIVER` control the run. Record the load generator and database placement when comparing results across runs.

## Tre browser contracts

From the repository root, build the CLI and run the same fixture in Chromium,
Firefox and WebKit.

```sh
cargo build --locked -p tre-cli
cd bench/fixtures/tre-browser
bun install --frozen-lockfile
bunx --no-install playwright-core install chromium firefox webkit
bun run test
```

The fixture starts local `tre serve` and `tre dev` instances and removes its
temporary routes after the suite. It checks form submission with and without JS,
draft preservation after a 503, overlapping navigation, history and the editor
link for a thrown TSX handler. Set `TRE_CLI` to test a different CLI build, or pass
a browser name to `node browser.mjs` to run one engine.

## Tre SaaS against Qwik City

The Tre app is generated by `tre init --template saas`. Install Rust, Bun,
Node.js, curl and Docker. The harness builds the Tre CLI and both apps
natively. Docker runs one disposable PostgreSQL 17 container bound to
loopback, with a separate database per app. The Qwik adapter and lockfile
come from the existing Qwik City fixture.

```sh
bash bench/saas-frameworks.sh --smoke
bash bench/saas-frameworks.sh
```

The benchmark checks that both dashboards return the same project rows,
filters, page links, activity and persisted form submission. It exercises
validation and draft recovery with JavaScript enabled and disabled.
The full run checks Chromium, Firefox and WebKit. The smoke uses Chromium
and a short load lane to verify the wiring.

The timed workload is a public dashboard GET and a filtered, sorted second
page. Each app queries the same seed of 240 generated projects plus the
starter's seed row and the same activity data. The harness uses one Tre
worker and the same PostgreSQL pool limit on both sides. It warms each arm
and alternates order across repetitions at 50, 150 and 300 GET/s over
HTTP/1.1 loopback. Scheduled-arrival latency includes client scheduling lag.
A pair with dropped or failed arrivals has no p99 comparison ratio.

For three Tre/Qwik pairs in that order at 300 GET/s per route, set
`TRE_SAAS_RUNS=3 TRE_SAAS_RATES=300 TRE_SAAS_PAIR_ORDER=ab`. Set
`TRE_SAAS_LOADER_LIMIT=96 TRE_SAAS_POOL=2` to exercise the Tre SaaS launch
profile with the same pool size on both servers. A loader admission 503
emits `loader-overload` in `tre-server.log`. Its `wait_ms` is the time
since the worker reached its limit. The rejected request leaves immediately.

`target/saas-benchmark/` contains the environment, build time, emitted
directory sizes, session-level cold Chromium timings and transfer totals,
CPU time, RSS before/after each run, the Linux process RSS high-water mark,
and raw scheduled-arrival
outcomes. Review `summary.md`, `parity.jsonl`, `browser.jsonl`,
`load.jsonl` and `load-samples.jsonl`. `inputs.sha256` records the main
fixture, seed and dependency inputs. The smoke is a harness check.
Chromium reports lab paint timings, encoded bytes for external scripts,
and raw inline executable script bytes separately. CPU and RSS are for
the two app processes. Emitted directory sizes use each stack's
build output and exclude the CLI, Bun and installed npm dependencies.

This fixture compares dashboard reads and the native create form. Auth,
SSE delivery, HTTP/3 and gRPC need their own parity fixtures. Background SSE is
blocked during browser timing, while any framework script bytes the page
requests remain in the transfer totals.

Useful settings include `TRE_SAAS_CLI` for a prebuilt binary,
`TRE_SAAS_DRIVER=epoll|io_uring` on Linux, `TRE_SAAS_RATES=50,150,300`,
`TRE_SAAS_RUNS`, `TRE_SAAS_SECONDS`, `TRE_SAAS_BROWSER_RUNS`,
`TRE_SAAS_POOL`, `TRE_SAAS_TRE_PORT`, `TRE_SAAS_QWIK_PORT` and
`TRE_SAAS_OUTPUT_DIR` for a new output directory.
Set `TRE_SAAS_BROWSERS_READY=1` when the pinned browser builds are installed.
A Linux machine that lacks browser system libraries can install them using
`bunx playwright install --with-deps` in the pinned Qwik City fixture.

For a Linux runner container, point `TRE_SAAS_DATABASE_URL` and
`TRE_SAAS_QWIK_DATABASE_URL` at two fresh databases on one reachable
PostgreSQL instance. This path needs no Docker client inside the runner.
Each run seeds both databases and verifies the selected driver in Tre's
startup log.

On Linux, set `TRE_SAAS_APP_CPUSET` and `TRE_SAAS_LOAD_CPU` together to
reserve one vCPU for the load generator. Keep the PostgreSQL process off
that vCPU as well. The load generator keeps its scheduled deadline and
yields for I/O between arrivals. The option leaves browser measurements
on the default CPU set. Each load window records Linux user and kernel
CPU per successful GET for the app process. PostgreSQL CPU is outside
these counters.
