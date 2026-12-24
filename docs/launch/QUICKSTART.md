# Build your first Tre-framework app

Tre publishes Linux AMD64 and ARM64 archives with `epoll` as the default driver. On Apple Silicon macOS, build from source to use `kqueue`. Use a disposable PostgreSQL database for Tre Dots and install the CLI from the verified archive for your version when available.

## Build the candidate from source

From a Linux checkout of the candidate with the Gióng submodule present and a Rust toolchain installed:

```sh
git submodule update --init --recursive
cargo build --locked --release -p tre-cli
TRE="$PWD/target/release/tre-cli"
"$TRE" --version
```

When using the packaged `tre` CLI, verify the archive against its SHA-256 file, extract it, and set `TRE` to the absolute path of the extracted executable.

## Create a PostgreSQL app

Set `TRE_DATABASE_URL` to the URL of your disposable database. From the directory where you want the project:

```sh
"$TRE" init tre-dots
cd tre-dots
"$TRE" migrate --file migrations/001_notes.sql
"$TRE" check src/routes
"$TRE" build src/routes dist
GIONG_DRIVER=epoll TRE_REQUIRE_DATABASE=1 "$TRE" serve dist 127.0.0.1:8080
```

Open `http://127.0.0.1:8080/notes` and add a note. Check `http://127.0.0.1:8080/_tre/ready` to verify readiness. Edit a TSX route, then rebuild `dist` and restart the app to test the compiled release.

`tre check` validates the routes. `tre build` produces the versioned application artifact. `tre serve` loads the built artifact. Preserve the asset generations used by the current and previous builds during an upgrade.

The starter is intended for local development with a disposable database. For a deployed app, set up authentication and authorization for private data, configure your database credentials through the environment, and use the [release runbook](RELEASE_RUNBOOK.md).
