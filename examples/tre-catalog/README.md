# Catalog with public region caching

`tre-catalog` demonstrates server-side caching for public HTML regions. `/catalog` renders a featured product and `/products/{id}` renders a compiled resumable detail component. `/admin/products/{id}` edits the name through the Tre form contract with an HTML patch or a native `303`. This is a loopback-only fixture with an unauthenticated editor. Use a disposable PostgreSQL database.

```sh
cargo run --locked --release -p tre-catalog -- --migrate
cargo run --locked --release -p tre-catalog -- --manifest
cargo run --locked --release -p tre-catalog
```

Open `http://127.0.0.1:8104/catalog`. Set `TRE_CATALOG_PORT` to change the port. The database seed uses `tre_catalog_products` and preserves existing rows. The manifest shows that both public regions read `product` and that the edit invalidates it.

`CacheResource<Product, ProductId>` binds both projections to the same typed key. A successful write uses the committed row to expire just that product's entries after `UPDATE … RETURNING`. Each affected view reloads on its next read. The resumable detail fragment includes the rendered HTML and its initial TRES snapshot. Each browser resumes from its own DOM and snapshot, so local interaction never changes the cached fragment.

The cache is opt-in and worker-local. This example sets a 30-second TTL, a limit of 32 entries and a maximum retained fragment size of 8 KiB. Concurrent readers share an ongoing load for the same fragment. Fill results made obsolete by a local invalidation are discarded. The HTTP documents and edit responses use `no-store`; the benchmark measures the origin cache only. Writes outside this worker rely on TTL unless an application supplies a separate invalidation mechanism. The first request after expiration waits for fresh data.

## Verification

On Linux with PostgreSQL and the pinned Playwright dependencies from `bench/fixtures/qwik-city`, run `bash bench/catalog-cache.sh`. It runs Chromium against the cached catalog, then alternates uncached and cached runs of the same binary at 1,200 reads/s. `TRE_BENCH_DRIVER`, `TRE_CATALOG_REPEATS`, `TRE_CATALOG_READS` and `TRE_CATALOG_RATE` override the defaults. The Linux connector includes this stage in `giong-first`. See the [measurement report](../../bench/results/catalog-cache-2026-11-20.md).
