# Tre SaaS (`tre-saas`) — Flagship App Shell Starter

A production-ready **Bụi Tre** SaaS dashboard starter built to dogfood Tre `v0.4.0` → `v1.0.0` (and benchmark head-to-head against Qwik City).

## Included Primitives
* **App Shell:** Responsive Sidebar + Sticky Topbar + `Cmd+K` Command Palette (`<dialog>` + `tre:shortcut="mod+k"`).
* **Typed URL State (`@tre/params`):** Search, status filter, sort, and pagination stored cleanly in the URL — works identically with JavaScript disabled.
* **Signed Cookie Auth (`@tre/auth`):** HMAC-SHA256 HTTP-only cookie sessions + session-bound CSRF tokens.
* **Real-time Activity (`@tre/live`):** `<LiveRegion id="activity-feed" topic="saas:activity">` backed by PostgreSQL `LISTEN/NOTIFY` and Gióng SSE.
* **Zero-JS Craft:** `@tre/icons` + `@tre/motion` (CSS View Transitions) + Bụi Tre Flagship CSS.

## Quickstart
```sh
export TRE_DATABASE_URL='postgresql://USER:PASSWORD@127.0.0.1:5432/tre_saas'
export TRE_SESSION_SECRET='replace-with-32-byte-random-secret'
export TRE_LIVE_PG_CHANNEL='tre_saas_live'

tre migrate --file migrations/001_saas.sql
tre doctor --no-js src/routes
tre dev --inspect src/routes
```


## Production build

```sh
tre build --docker
docker build -t tre-saas dist
docker run --rm -p 8080:8080 -e TRE_DATABASE_URL -e TRE_REQUIRE_DATABASE=1 tre-saas
```

Migrate the PostgreSQL database before serving, and use a database URL that
is reachable from inside the container. The image runs as UID 65532. Use
the build output folder as Docker's context, including when choosing a
custom output path. Tre generates `.tre/routes.d.ts` during build and dev.
