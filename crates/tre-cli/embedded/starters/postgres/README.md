# Tre Dots PostgreSQL starter

Tre Dots is a private notebook with sign-in, search, multi-tag filtering, pagination, and note editing. All reads and writes use the signed-in account. The six combinations of Chromium, Firefox and WebKit with JavaScript on and off use the same routes and form actions.

## Run locally

Build the CLI from the same Tre checkout. It bundles the server-side `@tre/params` codecs and `@tre/ui` views.

```sh
tre init tre-dots
cd tre-dots
# Export TRE_DATABASE_URL for your app database first.
tre migrate --file migrations/001_notes.sql
tre migrate --file migrations/002_sessions.sql
```

Use a PostgreSQL role that can install the `pgcrypto` extension for migration. Create your first account from the same environment:

```sh
tre auth create you@example.com
```

Tre prompts for confirmation and hides password input. Use a unique password of 8–72 UTF-8 bytes. For disposable automation, `tre auth create you@example.test --password-stdin` reads one UTF-8 line from standard input.

Use the loopback HTTP option for local work. Open `http://127.0.0.1:8080` or use the address printed by the CLI.

```sh
export TRE_AUTH_LOCAL_HTTP=1 TRE_AUTH_AFTER_LOGIN=/notes
tre doctor --no-js src/routes
tre dev src/routes 127.0.0.1:8080

# To test the compiled app:
tre build src/routes dist
tre serve dist 127.0.0.1:8081
```

For deployment, serve the browser over HTTPS and omit `TRE_AUTH_LOCAL_HTTP` so Tre uses a Secure, HttpOnly host-only cookie. `TRE_AUTH_AFTER_LOGIN` accepts a same-site path and defaults to `/`. The starter provisions accounts through PostgreSQL. A deployment must set up its own account recovery and monitoring. Existing notes from the earlier starter have no owner and stay hidden until an administrator assigns each note to the intended account.

## Build a route

- Export `session = "required"` from a private page. Read `ctx.user.id` and use it in every SQL read and write for owned resources. The starter uses `session = "login"` on `/login` and `session = "logout"` on `/logout`.
- Parse `ctx.searchParams` with `defineParams`. It contains ordered name/value pairs, including repeated `tag` parameters. `params.href()` carries the parsed filters across pagination links, and submitting the filter form starts on page 1.
- Use `<Form>` to include the session-bound POST token. Use `<Form native>` to keep a full document navigation on authentication boundaries. Return `{ status: 422, errors: { title: "…" } }` for native and enhanced validation. `<Field value={props.title}>` uses the saved value on GET and the submitted draft on 422.
- Tre Dots compiles its icons into a per-route SVG sprite. The notes layout opts into `@tre/motion` for native same-origin transitions and decorative parallax.
- Session routes use private, uncached HTML and opt out of HTTP response compression to keep session-bound form tokens separate from shared representations. Public Live Regions and MCP tools cannot be declared by session routes. Successful writes redirect with 303.
- The app owns its migrations. Apply each file in order. `/_tre/health` checks liveness and `/_tre/ready` checks the database connection.

## Browser regression

Use a disposable database. Provision two test accounts, then execute the fixture as the database owner with the same account emails:

```sh
psql "$TRE_DATABASE_URL" -v ON_ERROR_STOP=1 \
  -v first_email="$TRE_TEST_EMAIL" -v second_email="$TRE_TEST_SECOND_EMAIL" -f test/fixtures.sql
npm install --no-save playwright
npx playwright install chromium firefox webkit
node test/browser.mjs http://127.0.0.1:8081 a-unique-test-label
```

Export `TRE_TEST_EMAIL`, `TRE_TEST_PASSWORD`, `TRE_TEST_SECOND_EMAIL` and `TRE_TEST_SECOND_PASSWORD` with values from your disposable accounts. The fixture gives the first account two pages of notes tagged `ideas` and `work`, and gives the second account an isolated note.

## OCI

Use `docker/Dockerfile.release` from a Tre source checkout with its Giong submodule initialized. Set the application build context to the starter, include both migrations and set the artifact revision arguments from your checkouts. Run the two migrations against the same database the image will use, then start the image behind HTTPS for browser access.
