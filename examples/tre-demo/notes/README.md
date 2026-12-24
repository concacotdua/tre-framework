# Notes with typed region updates

The list at `/notes` and the detail page at `/notes/1` share the same Rust rename action. The list renders a row region, and the detail page renders a heading and form region. Both render their region from the same typed PostgreSQL row on initial load and after a successful rename.

On Linux, set `TRE_DATABASE_URL` to a disposable PostgreSQL database, then run these commands from the Tre workspace root:

```sh
cargo run --locked --release -p tre-demo --bin tre-notes-regions -- --migrate
cargo run --locked --release -p tre-demo --bin tre-notes-regions
```

Open `http://127.0.0.1:8094/notes`. Set `TRE_NOTES_ADDR` to use another address. The migration creates a dedicated `tre_region_notes` table and seeds two rows.

With JavaScript, a successful rename returns one revisioned HTML region from `UPDATE … RETURNING`. Native forms follow a `303` to the current page. A stale edit returns `409` and requires the editor to reload before retrying.

The Linux connector's `giong-first` suite runs the browser scenario on both screens. To run it directly with the same pinned browser fixture on Linux:

```sh
(cd bench/fixtures/qwik-city && bun install --frozen-lockfile && bunx playwright install chromium)
bash bench/notes-regions.sh
```

To measure SQL calls, response bytes, CPU, RSS and HTTP latency for either screen, see the [rename benchmark](../../../bench/README.md#notes-rename-benchmark).
