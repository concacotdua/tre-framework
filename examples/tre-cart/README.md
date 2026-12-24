# Cart with typed region updates

`tre-cart` is a separate Rust application for the route and rendering contract in `tre-router`. A quantity edit returns the changed product line and the total. Both come from the same `UPDATE … RETURNING` statement.

The declaration in `src/main.rs` maps fields of `CartUpdate` to typed regions. It generates the route mount and a manifest for inspection. Rust checks each projection type, and const evaluation rejects duplicate region names. The browser test also checks that the declared regions exist on the page. The fixture stores each cart and its lines together in one PostgreSQL row. Individual line revisions allow editing two different items from the same page, and the cart revision keeps a delayed response from restoring an older total.

The remove action declares `LINE => remove(line)` and `SUMMARY => summary`. Its committed result carries a `RegionRemoval<CartLine>` plus the updated summary. An enhanced removal leaves a revisioned, inert `<template>` so older responses cannot restore the row. Removing the last row leaves an empty cart.

The add action declares `LINE => insert(line)` and `SUMMARY => summary`. `LINE.write_list` mounts the list that accepts those rows in numeric key order. The cart revision and product key protect the update against stale forms and duplicate rows. A newer insertion can replace a removal marker for the same key. When responses arrive out of order, the browser compares the revision of each region separately so a delayed insertion can still supply its row while the newer total stays visible. The manifest exposes all three actions and their operations. Native add and remove forms return to the cart via `303`.

On Linux, set `TRE_DATABASE_URL` to a disposable PostgreSQL database and run these commands from the Tre workspace root:

```sh
cargo run --locked --release -p tre-cart -- --migrate
cargo run --locked --release -p tre-cart -- --manifest
cargo run --locked --release -p tre-cart
```

Open `http://127.0.0.1:8098/carts/1`. Set `TRE_CART_ADDR` to bind a different address. The schema and seed use their own `tre_region_carts` table.

Run the benchmark with any disposable PostgreSQL database:

```sh
TRE_BENCH_DRIVER=epoll bash bench/cart-regions.sh benchmark
TRE_BENCH_DRIVER=io_uring bash bench/cart-regions.sh benchmark
```

The benchmark reuses the Notes load generator. It compares the generated patch, a patch written by hand and a full document redirect. Each trial warms up 30 carts of 12 lines. The same Rust mutation, HTTP form boundary and Gióng worker back each variant. The timed window records the number of issued SQL statements, uncompressed response body bytes, CPU time and peak RSS for the app process, and HTTP latency. The Linux connector's `giong-first` suite runs this benchmark and the Chromium scenario, including out-of-order responses.

The quantity benchmark uses its original UI for comparison. The mutation tests use isolated carts. They check one update with zero reads for enhanced add and remove, verify native redirects, and exercise duplicate submissions, stale and delayed responses, adding in the middle of the list, and adding to an empty cart. With the pinned Qwik City Playwright dependencies installed, run `bash bench/cart-regions.sh mutation` on Linux.

For the two-product fixture, adding the third product returns 943 uncompressed HTML bytes. Removing a product returns 517 bytes while a product remains, or 542 bytes when the response includes the empty-cart message. Each enhanced action makes one POST and issues one SQL statement. A native action follows its POST with a `303` and a GET that reads the cart once.
