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
tre serve dist 127.0.0.1:8080
```
