# Install Tre 1.3.1

## Install with Cargo

```sh
cargo install tre-cli --version 1.3.1 --locked
tre-cli --version
```

Cargo installs the command as `tre-cli`. The prebuilt archives use `tre`.

## Client islands

Use a literal same-origin URL for the module and serve that file as JavaScript
from your app origin. For example, `<tre-island client:load="/chart.js">Chart
summary</tre-island>` renders the summary on the server. The module at
`/chart.js` exports `mount(host, props)` to enhance the element in the browser.
Without JavaScript, the summary stays visible. Use `client:visible` to defer
the import until the island is in view, or `client:idle` to wait for idle time.

## macOS development from source

On Apple Silicon, use the native Rust toolchain, Bun and Xcode Command Line Tools.
From a Tre checkout with its pinned Gióng submodule, run:

```sh
git submodule update --init --recursive
cargo build --locked --release -p tre-cli
install -d "$HOME/.local/bin"
install -m 0755 target/release/tre-cli "$HOME/.local/bin/tre"
export PATH="$HOME/.local/bin:$PATH"
tre --version
```

Tre uses Gióng's `kqueue` driver by default on macOS. Leave `GIONG_DRIVER`
unset to select the local driver. The PostgreSQL starter also needs a database
URL if you want to use its read and write routes.

For the local test loop, run `./scripts/test-local.sh` from the Tre checkout
with Bun installed. It reuses Cargo's build cache and runs the compiler,
bundler, CLI integration tests, and browser runtime unit tests. Use
`./scripts/test-local.sh full` to cover the full Rust workspace. Set
`TRE_TEST_DATABASE_URL` to a disposable PostgreSQL database to exercise the
database-backed cases. Both commands use the checkout's locked Gióng
dependencies and select `kqueue` on macOS.

Run `tre dev --inspect` from an app directory to show the floating Tre Dev
button. It displays the current path, the last rebuild result and duration,
and the Gióng worker's driver, task count and outstanding I/O.

- Choose **Capture next 5s**, then reload, navigate, or submit a form. Open a
  request to see Gióng's timing breakdown, including connection-pool wait,
  database queries, and response writes. The panel retains up to 12 of the
  slowest completed app requests from the last capture. TSX routes with a
  compiled loader or action link to that handler's declaration in VS Code.
  Capture again after a rebuild to see the new source locations.
- After a failed rebuild, open the reported `file:line:column` to see the
  highlighted source line. Select **Open in VS Code** to jump to it when
  VS Code is installed on the same machine. Tre keeps serving the last good
  build, and initial startup errors are printed in the terminal.

The panel reads the development server only while open. It is available with
a loopback bind such as `127.0.0.1:8080`. The `TRE_DEV_INDICATOR=1`
environment option also enables it. `tre build` and `tre serve` omit it.

For the same capture in an MCP client, export a local `TRE_MCP_TOKEN` of at
least 16 characters and run:

```sh
tre dev --inspect --mcp 127.0.0.1:8082
```

Connect to `http://127.0.0.1:8082/mcp` with the bearer token. In Tre Dev,
capture a request, then call `tre_dev_request_trace` with empty arguments.
The result includes the route, status, Gióng phase timings and any current
handler location. The tool reads the bounded capture and is registered only
in a loopback development session with Tre Dev enabled and a token set.
`tre_dev_build_status` reports the latest compiler attempt, the serving
generation, elapsed compilation time and source diagnostics. A failed rebuild
advances the attempt counter and keeps serving the last successful generation.

From a Tre checkout, run `node scripts/verify-dev-trace.mjs http://127.0.0.1:8080 http://127.0.0.1:8082 <routes-dir>`
with that same exported token to verify exact handler locations for 30 requests
against a disposable Tre Dots database. The verifier inserts 20 notes.

If the active linker rejects the selected macOS SDK, set `SDKROOT` to an
installed SDK that matches the linker for the build command. For example,
`SDKROOT="$(xcrun --sdk macosx26.5 --show-sdk-path)" cargo build --locked --release -p tre-cli`
uses the macOS 26.5 SDK when it is installed.

## Linux release archive

The Linux release archive contains a `tre` binary, these instructions, and `BUILD_INFO` with the Tre and Gióng revisions. Use the archive for your architecture (`linux-amd64` or `linux-arm64`) on a glibc Linux distribution compatible with Debian 12. Tre uses the system OpenSSL 3 and CA certificates. Use `epoll` as the default release driver. Select `io_uring` only on a supported Linux kernel and container policy.

On Debian 12, install the runtime libraries with your package manager first:

```sh
sudo apt-get install ca-certificates libgcc-s1 libssl3
```

For example, to install the `linux-arm64` archive into your own account:

```sh
archive=tre-1.3.1-linux-arm64.tar.gz
sha256sum -c "$archive.sha256"
tar -xzf "$archive"
install -d "$HOME/.local/bin"
install -m 0755 "${archive%.tar.gz}/tre" "$HOME/.local/bin/tre"
export PATH="$HOME/.local/bin:$PATH"
tre --version
```

Create an app in a new directory. Set `TRE_DATABASE_URL` to a PostgreSQL database reserved for the app. Use a separate migration role in production and provide the database URL through your deploy environment.

```sh
tre init tre-dots
cd tre-dots
tre migrate --file migrations/001_notes.sql
tre migrate --file migrations/002_sessions.sql
tre auth create you@example.com
tre doctor --no-js src/routes
tre build --docker
TRE_AUTH_LOCAL_HTTP=1 TRE_AUTH_AFTER_LOGIN=/notes GIONG_DRIVER=epoll TRE_REQUIRE_DATABASE=1 tre serve dist 127.0.0.1:8080
```

Sign in at `http://127.0.0.1:8080/login` and add a note. The migration role needs access to install `pgcrypto`. Terminate HTTPS at the reverse proxy for a container deployment and omit `TRE_AUTH_LOCAL_HTTP` so session cookies use the production policy. The generated README covers migrations and container packaging.

Production builds use a compile-time small-CSS plan by default. Tre inlines at most 4 KiB of conservative, self-contained CSS per document, preserves stylesheet order, retains immutable original CSS assets for cache/rollback, and omits the unused snapshot encoder from the generated release browser kernel. URL-bearing, quoted, escaped, raw-text-sensitive or otherwise unsupported CSS remains external. Use `tre build src/routes dist --css=external` for a strict external-only deployment (including legacy CSP policies). If deploying a CSP with inline CSS, collect the exact `csp_sha256` values in each route's `inline_styles` in `tre-manifest.json` and include the quoted hash sources in `style-src`; no unsafe-inline permission is required. Enhanced navigation reuses identical inline style sets and falls back to full document navigation on a changed inline set to receive the destination CSP. The public TypeScript snapshot codec API remains complete, and older release artifacts are still supported by the new CLI.

For deployment, run migration before routing traffic to the new version. Use `GET /_tre/health` for process liveness and `GET /_tre/ready` for readiness. For the PostgreSQL starter, `TRE_REQUIRE_DATABASE=1` requires a database URL at startup and readiness includes a database round trip. Terminate TLS at the reverse proxy, trust only controlled ingress, and keep assets from the previous release through the rollback window. Preserve the previous image and use schema changes compatible with both versions during rollout.

Tre gives PostgreSQL operations one shared one-second budget per built-in route handler, including pool wait, connection and SQL time. Expiry returns `503` with `TRE-Q0304`. A write can commit before its response is lost. Tre does not automatically retry it. Use appropriate PostgreSQL statement limits and verify a write's outcome before submitting it again.

Database-backed releases admit at most 32 concurrent GET loader futures per worker by default. Set `TRE_MAX_PENDING_LOADERS_PER_WORKER` to a positive integer to tune that bound for your workload. Excess GET loaders fail fast with `503 TRE-Q0304` before starting JavaScript or SQL; success, error, or cancellation releases the slot. This limit is not a global HTTP/connection limit and does not apply to POST actions, deferred panels, tool calls or readiness probes. Tune it under representative load; it trades waiting capacity for bounded work during dependency stalls.

Keep `TRE_SPIN_BEFORE_PARK_US` unset in normal deployments. It accepts 0–200 microseconds and is intended for measured latency tuning on dedicated CPU capacity. Compare the latency and CPU budget before choosing a nonzero value.
