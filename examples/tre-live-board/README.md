# Tre live task board

Run from this directory with a disposable PostgreSQL database and the Tre CLI
on PATH.

```sh
export TRE_DATABASE_URL='postgresql://USER:PASSWORD@127.0.0.1:5432/tre_live_board'
export TRE_LIVE_PG_CHANNEL=tre_live
tre migrate --file migrations/001_tasks.sql
tre doctor --no-js
tre dev
```

Open two copies of the board. A task saved in one tab updates the task list in
the other. In a tab with JavaScript disabled, the server renders the full list
and the ordinary form still works. Use the refresh link or wait for the optional
30-second refresh.

The SQL action sends `pg_notify` as part of the write statement. PostgreSQL
publishes the notification after commit, and Tre reruns the public loader
with no request cookies, query filters or user session. Text in the database
is escaped before it reaches the region. Mark only public, read-only HTML as
a live region. Keep forms and interactive controls outside the region.

To invalidate from a route action without PostgreSQL notifications, call
`await ctx.live.invalidate("board:main")` after the write commits. This signal
is scoped to the current Tre process. PostgreSQL NOTIFY is available when
multiple processes read the same database. Tre refreshes all registered topics
after reconnecting to PostgreSQL.

The first refresh after an idle period runs immediately. Further notifications
within 40 ms after a refresh are grouped by topic. A PostgreSQL listener
reconnect uses randomized exponential backoff up to 15 seconds and refreshes
every registered topic after it has subscribed again.

In `tre dev --inspect`, open **Gióng runtime** to see active subscribers, slow
clients pruned, oversized updates, PostgreSQL reconnects and notification resyncs.
A rendered region over 64 KiB is discarded, with a rate-limited warning
identifying the region and its rendered size. Existing clients keep the last
valid update.
