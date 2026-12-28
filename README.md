<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/tre-logo-on-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/tre-logo.svg">
    <img src="assets/tre-logo-on-dark.svg" alt="Tre Framework — Bụi Tre emblem" width="112" height="112">
  </picture>

  <h1>Tre Framework</h1>
  <p><strong>Build in TSX. Run on Gióng.</strong></p>
  <p>A compiler-driven TSX web framework with native HTML, optional headless enhancements, and Gióng’s Rust runtime.</p>

  <p>
    <a href="https://concacotdua.github.io/tre-framework/">Website</a> ·
    <a href="https://concacotdua.github.io/tre-framework/quickstart.html">Quickstart</a> ·
    <a href="https://concacotdua.github.io/tre-framework/ui.html">Tre UI</a> ·
    <a href="https://concacotdua.github.io/tre-framework/benchmarks.html">Benchmarks</a> ·
    <a href="docs/ROADMAP.md">Roadmap</a>
  </p>
</div>

---

## Tre v0.3.0 candidate

[Release draft](docs/launch/RELEASE_NOTES_0.3.0.md) · [Current release v0.2.0](https://github.com/concacotdua/tre-framework/releases/tag/v0.2.0)

* **HTML-first forms and routes** work with JavaScript disabled. The optional `@tre/headless` layer adds progressive interactions. Search URLs, `422` draft recovery, and `303` redirects use native HTTP.
* **SSE Live Regions** update read-only HTML fragments from PostgreSQL `LISTEN/NOTIFY`. Tre renders the fragment once and shares the payload across TCP HTTP/1 streams through Gióng.
* **Linux deployment** uses [Gióng](https://github.com/giong-run/Giong). The [v0.2.0 benchmark report](https://concacotdua.github.io/tre-framework/benchmarks.html) covers the Gióng idle-cache probe and the five-hour Catalog workload.

```tsx
import { LiveRegion } from "@tre/live";
import { Button, Card, Field, Form } from "@tre/ui";

export default function LiveBoard({ tasks }) {
  return (
    <Card title="New task">
      <Form>
        <Field name="title" label="Task title" required maxLength={80} />
        <Button>Add task</Button>
      </Form>
      <LiveRegion id="task-list" topic="board:main">
        <ul>{tasks.map((t) => <li key={t.id}>{t.title}</li>)}</ul>
      </LiveRegion>
    </Card>
  );
}
```

See the complete 36-line real-time PostgreSQL starter in [`examples/tre-live-board`](examples/tre-live-board/README.md).

---

## Run locally

Install Rust and Bun. On macOS, install Xcode Command Line Tools.
Clone with submodules and build the CLI from source:

```sh
git submodule update --init --recursive
cargo build --locked --release -p tre-cli
install -d "$HOME/.local/bin"
install -m 0755 target/release/tre-cli "$HOME/.local/bin/tre"
export PATH="$HOME/.local/bin:$PATH"
tre --version
tre init tre-dots
cd tre-dots
```

Set `TRE_DATABASE_URL` to a disposable PostgreSQL database you control, run the migration, and start the app:

```sh
tre migrate --file migrations/001_notes.sql
tre check src/routes
tre build src/routes dist
tre serve dist 127.0.0.1:8080
```

Open `http://127.0.0.1:8080/notes`, save a note, and open its detail route.
For live editing use `tre dev --inspect`. macOS uses Gióng’s `kqueue` driver. Linux release archives default to `epoll` and can use `io_uring` on supported hosts. See [Installation](docs/INSTALL.md).


### Tre SaaS starter

Create a local PostgreSQL dashboard with typed search and pagination, a project
creation form, and a live activity feed:

```sh
tre init --template saas my-saas
cd my-saas
```

Follow the generated README to set the database URL, migrate, and run the
dashboard on loopback. The [starter guide](crates/tre-cli/embedded/starters/saas/README.md)
covers both development and local production builds.

---

## Contributing & License

Tre runs on infrastructure you control. The CLI, compiler, runtime, and dev tools are MIT-licensed, with no Tre account or license key. Run `./scripts/test-local.sh` before submitting a change.

* [Contributor guide](CONTRIBUTING.md)
* [Roadmap (`v0.3.0` → `v1.0.0`)](docs/ROADMAP.md)
* [Release runbook](docs/launch/RELEASE_RUNBOOK.md)

Tre is MIT-licensed. Gióng and other dependencies retain their own licenses.
