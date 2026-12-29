# Full Gióng Stack proof of work

These binaries are outside the Tre Cargo workspace and use its Gióng
submodule. The server and loader use Gióng. The HTTP/3 client uses the
separate `h3` and Quinn client libraries. All servers bind to loopback.

Use a Linux runner with at least six available CPUs, Rust, Python 3,
`taskset` and permission to open io_uring for that driver. The runner
records the driver selected by each server.

```sh
cargo build --locked --release --manifest-path bench/full-giong/Cargo.toml
bins="$PWD/bench/full-giong/target/release"
proof="$PWD/target/full-giong-pow/$(date -u +%Y%m%dT%H%M%SZ)"
for driver in epoll io_uring; do
    GIONG_DRIVER="$driver" python3 bench/full-giong/run.py h3 "$bins" "$proof/h3-$driver"
    GIONG_DRIVER="$driver" python3 bench/full-giong/run.py fanout "$bins" "$proof/fanout-$driver"
done
```

## Four parallel BFF calls

Each sample is a BFF loader call that concurrently fetches an inventory
row from four independent processes. Both arms verify the same row at
every service, use persistent clients, and avoid compression. JSON uses
HTTP/1.1. The gRPC server checks that the requests arrive over HTTP/2.

The driver runs five alternated pairs at concurrency 1 and 16. Each
window starts new processes, warms up with 240 loader calls, then
measures 1,600 calls by default. CPU affinity keeps the driver, BFF and
each service on separate Linux guest CPUs. The load is closed-loop, so
the concurrency and completed request counts are equal. Each arm's
achieved rate is available in its raw timings.

Report loader-only and end-to-end p99. Use the distribution over paired
windows and report how many improved. RSS samples cover the measured
window. PSS and private memory come from `smaps_rollup` at warmed idle
and just after the window. Group RSS can count shared pages more than once.
These metrics exclude the load generator.

To A/B a gRPC allocation change, build a second `fanout` binary from the
same benchmark source with the patched runtime. Keep the released
runtime binary as the baseline:

```sh
for driver in epoll io_uring; do
    GIONG_DRIVER="$driver" python3 bench/full-giong/run.py fanout \
        "$bins" "$proof/compare-$driver" --optimized-bin-dir "$patched_bins" --count 4000
done
```

This runs all six orderings of JSON, original gRPC, and patched gRPC at
each concurrency. Keep the machine idle and record the two binary
checksums and the runtime revision or patch alongside the raw samples.

## HTTP/3 smoke

For each of three starts, the runner makes a certificate-verified HTTPS
request over TCP and reads `Alt-Svc`. Quinn connects to the advertised
UDP port with the same trusted certificate and confirms ALPN `h3`.
Each start uses eight independent QUIC connections. Each connection
checks a batch of 24 HTTP/3 responses with up to eight in flight, covering
health, a 128 KiB response and 404. The test records handshake and request
timings. It exercises loopback interoperation and leaves browser behavior,
production traffic and extended soak for their own verification.

[Gióng gRPC API](https://github.com/giong-run/Giong/blob/v1.6.39/giong-grpc/README.md) ·
[Gióng HTTP/3 example](https://github.com/giong-run/Giong/blob/v1.6.39/giong-http/examples/h3.rs)

## Baseline on Gióng 1.6.39

Linux ARM64 on OrbStack completed 48 independent QUIC connections and
1,152 verified HTTP/3 responses across epoll and io_uring. Certificate
verification, the advertised UDP port and ALPN `h3` passed on both drivers.

Confirmation with 4,000 calls per window and concurrency 16:

| Driver | Loader p99 JSON / gRPC | gRPC wins over five pairs | Peak group RSS JSON / gRPC | Group PSS after load JSON / gRPC |
| --- | ---: | ---: | ---: | ---: |
| epoll | 529 / 396 µs | 5/5 | 26.27 / 26.95 MiB | 6.97 / 7.48 MiB |
| io_uring | 421 / 387 µs | 3/5 | 27.65 / 28.04 MiB | 8.34 / 8.59 MiB |

The throughput advantage at concurrency 16 came with higher group
memory. The concurrency-1 latency result also varied across runs.
The evidence supports the HTTP/3 smoke and leaves the dual p99 and
memory requirement for `ctx.grpc` open. Keep both experiments outside
the release candidate until the transport decision is made.
