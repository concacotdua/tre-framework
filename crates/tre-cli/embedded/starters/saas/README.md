# Tre SaaS

A Tre dashboard for exploring PostgreSQL-backed routes, typed URL filters,
forms, and live activity. Search, pagination, and project creation work with
JavaScript disabled. Live activity refreshes with SSE when JavaScript is available.

Use a local PostgreSQL database. The demo dashboard and create form are public
within the app. Keep the starter bound to loopback until you add authentication
and authorization for your workspace.

```sh
cd my-saas
export TRE_DATABASE_URL='postgresql://USER:PASSWORD@127.0.0.1:5432/tre_saas'
export TRE_LIVE_PG_CHANNEL=tre_saas_live

tre migrate --file migrations/001_saas.sql
tre doctor --no-js src/routes
tre dev src/routes 127.0.0.1:8080
```

Open http://127.0.0.1:8080 and create a project. To serve a production build
locally, stop the dev server and run:

```sh
tre build src/routes dist
export TRE_MAX_PENDING_LOADERS_PER_WORKER=96
export TRE_DB_POOL_PER_WORKER=2
tre serve dist 127.0.0.1:8080
```

This launch profile gives short database stalls room to drain. Tre still
bounds concurrent loaders per worker and keeps the same deadline. Recheck
tail latency and memory with your own workload before using these settings
for another app.

Measure a running copy using scheduled HTTP GETs:

```sh
tre bench http://127.0.0.1:8080/ --rps 300 --seconds 10 --json
```

The report includes status counts, latency percentiles and missed arrivals.
The command exits unsuccessfully if any planned GET fails or is dropped.

For a small non-root deployment image, build from a Tre source checkout
with its Gióng submodule initialized. Point the named context at the
generated application directory:

```sh
docker build -f docker/Dockerfile.release --target application-slim \
  --build-context tre_app=/absolute/path/to/my-saas -t tre-saas:local .
```

The image includes the compiled app and migrations. Run migrations with
`--entrypoint tre` and pass `TRE_DATABASE_URL` to both migration and serve
containers. Use the host name of the PostgreSQL service reachable from
the container.

For an app image built from the versioned Tre CLI on crates.io:

```sh
tre build --docker
docker build -t tre-saas dist
docker run --rm -p 8080:8080 -e TRE_DATABASE_URL -e TRE_REQUIRE_DATABASE=1 tre-saas
```

Apply database migrations before serving. Use the build output as the Docker
context, including when choosing a custom output path. Tre generates
`.tre/routes.d.ts` during build and dev.
