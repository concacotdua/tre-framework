# Tre Framework

Tre is a community-built TypeScript and TSX framework on the Gióng runtime.
The CLI compiles route files into a deployable app. Tre Dots is the PostgreSQL
starter for testing file-based layouts, dynamic routes and a persistent form.

## 0.1.0 developer release

The preview covers the Tre CLI, native development on Apple Silicon macOS,
TSX builds and the Tre Dots starter. Linux AMD64 and ARM64 releases are gated
on the same archive passing installation, migration, serving and a PostgreSQL
form write followed by a read. See the [release notes](docs/launch/RELEASE_NOTES_0.1.0.md)
for the tested scope and current verification status.

## Run locally

Install Rust and Bun. On macOS, install Xcode Command Line Tools.
Clone with submodules and build the CLI from source.

```sh
git submodule update --init --recursive
cargo install --locked --path crates/tre-cli
tre --version
tre init tre-dots
cd tre-dots
```

Set `TRE_DATABASE_URL` to a disposable PostgreSQL database you control.
Run the migration and start the app.

```sh
tre migrate --file migrations/001_notes.sql
tre check src/routes
tre build src/routes dist
tre serve dist 127.0.0.1:8080
```

Open `http://127.0.0.1:8080/notes`, save a note and open its detail route.
For live editing use `tre dev src/routes`. macOS uses Gióng's `kqueue`
driver. Linux packages use `epoll`. [Installation](docs/INSTALL.md)

## Contributing

Tre runs on infrastructure you control. The CLI, compiler, runtime and dev
tools are MIT-licensed, with no Tre account or license key. Local development
and the default CI use free tools on personal machines and standard public
GitHub Actions runners. Run `./scripts/test-local.sh` before submitting a change.
[Contributor guide](CONTRIBUTING.md) · [Roadmap](docs/ROADMAP.md)

The preview CI verifies Linux package compatibility and runs a five-hour
accelerated test on native AMD64 and ARM64 runners. That test exercises the Catalog
read workload at 300 GET/s. The extended 24-hour continuous run is tracked
under Community Verification. The starter is for disposable development data.
Read the [release runbook](docs/launch/RELEASE_RUNBOOK.md) for test scope and results.

Tre is MIT-licensed. Gióng and other dependencies retain their own licenses.
