# Live Regions SSE benchmark

The Linux harness uses HTTP/1.1, the real PostgreSQL task board and the Gióng
`io_uring` driver. It opens connections over loopback from multiple source
addresses to fit within Linux's ephemeral port ranges. Run it on a dedicated
test machine or a Linux guest. Keep the disposable PostgreSQL service
reachable over TCP.

```sh
cargo build --locked --release -p tre-cli
export TRE_DATABASE_URL='postgresql://USER:PASSWORD@127.0.0.1:5432/tre_live_board'
bash bench/live-regions/run-linux.sh target/live-regions
```

The default is 50,000 clients, six Tre workers and 30 idle seconds. To run a
smaller smoke, set `TRE_LIVE_BENCH_CONNECTIONS=500`. The harness requires the
client count plus 2,048 descriptors and raises the soft limit within the
runner's hard limit when needed. The script records the
kernel, Tre binary SHA-256, selected drivers, per-client delivery times and
process RSS and file descriptors before idle, after idle and after disconnect.
A pass requires every connection to receive a keepalive and the committed
PostgreSQL update, and the descriptor count to recover within 55 seconds after a graceful close.
Gióng HTTP/1.1 observes peer shutdown on writes, and a graceful TCP close can
take two 25-second heartbeat writes to be observed. Tre drops its subscription
as soon as the body writer reports closure. The drain interval includes a
five-second write budget.

The p99 includes the POST, database commit, NOTIFY handling, server rendering,
delivery and scheduling by the same-machine Python client. The memory field
shows Tre process RSS. This fixture does not measure kernel cache, WAN traffic,
TLS or concurrent writes at steady state.

Tre renders each affected region once per invalidation batch and shares an
encoded frame across worker queues. Gióng 1.6.37 accepts an owned buffer at the
HTTP body writer, so each connection copies the frame at that boundary.
