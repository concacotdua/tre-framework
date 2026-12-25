# Tre Dots PostgreSQL starter

Run `tre init tre-dots` to scaffold the Bụi Tre notebook. The starter uses an empty PostgreSQL database and the built-in TSX `get` and `post` handlers. `/notes` uses both layouts and submits a form with or without JavaScript. `/notes/:id` reads the saved row. Run it locally or in a private test network. The example has no user accounts.

Build the CLI from the same Tre checkout as this starter. It provides the bundled `@tre/ui` views used by the notebook.

- **DataTable** renders PostgreSQL rows. Search, sort order and page live in the URL so the same view works on reload, with shared links and with JavaScript disabled.
- **Form** posts to the current route action. Return `{ status: 422, errors: { title: "..." } }` to restore the submitted draft and mark the invalid field. A successful write redirects back to the notebook.
- The dynamic detail route reads the stored row by ID and returns HTTP 404 when it is absent.

With `tre` on `PATH`, set `TRE_DATABASE_URL` to the app database and run from the app root:

```sh
tre --version
tre migrate --file migrations/001_notes.sql
tre dev src/routes
# In a second terminal:
tre doctor --no-js src/routes
tre check src/routes
tre build src/routes dist
tre serve dist 127.0.0.1:8081
```

The app owns its migrations. Run each file explicitly in order. `tre migrate --file` sends one SQL file to PostgreSQL and exits nonzero on failure. It does not record migration history. The starter migration runs in a transaction and can be applied twice.

Check `/_tre/health` for liveness and `/_tre/ready` for database readiness. When a write response is lost or PostgreSQL is unavailable, check the stored result before submitting the same mutation again.

To build the OCI image from the app root, set `TRE_SOURCE` to an absolute path to the Tre checkout with its Giong submodule initialized. Commit the app files first so the image records their revision:

```sh
docker build --target application --build-context tre_app=. \
  -f "$TRE_SOURCE/docker/Dockerfile.release" \
  --build-arg TRE_IMAGE_VERSION=0.3.0 \
  --build-arg TRE_REVISION="$(git -C "$TRE_SOURCE" rev-parse HEAD)" \
  --build-arg GIONG_REVISION="$(git -C "$TRE_SOURCE/Giong" rev-parse HEAD)" \
  --build-arg TRE_APP_REVISION="$(git rev-parse HEAD)" \
  -t tre-dots:0.3.0 "$TRE_SOURCE"
```

With `TRE_DATABASE_URL` exported and PostgreSQL reachable on a Docker network named `tre-dots-net`, apply the migration from the image, then start the same image:

```sh
docker run --rm --network tre-dots-net -e TRE_DATABASE_URL \
  --entrypoint tre tre-dots:0.3.0 migrate --file /app/migrations/001_notes.sql
docker run --rm --network tre-dots-net -e TRE_DATABASE_URL \
  -p 127.0.0.1:8080:8080 tre-dots:0.3.0
```

The Chromium smoke test requires Bun, Playwright and a running app. Use a fresh label in each run because it inserts two rows. `bun test/browser.mjs http://127.0.0.1:8080 pilot-1` checks draft recovery, the native and enhanced POST, a filtered DataTable, the dynamic route's 404 and the persisted note after reload.
