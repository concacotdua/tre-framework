# Tre Linux connector

Local MCP over stdio. The server checks Docker access, starts one Tre test suite at a time and exposes status with the last 12 KB of its log. The available suites are `all`, `test`, `workers`, `streaming`, `giong-first`, `compare`, `dogfood`, `pilot-release`, and `pilot-capacity`. Choose `epoll`, `io_uring`, or `both` to run the two drivers in sequence.

The `streaming` suite builds the TSX order board, checks Chromium panel order and full-page recovery, and sends SIGTERM during an SSR response. The `giong-first` suite checks PostgreSQL-backed form submissions, document fallback across releases, unavailable browser assets and [public catalog region caching](../README.md#catalog-region-cache). Selecting `giong-first` explicitly also runs the [direct `giong-web` comparison](../README.md#direct-comparison-with-giong-web). With a test database configured, `workers` also verifies that a task survives a clean server restart.

## Registration

Open the local `giong-ecos` project or the Tre Framework folder in Codex to load the [project configuration](../../.codex/config.toml). It starts the Tre connector with the `orbstack` Docker context. Other MCP clients can register the same local stdio server:

```toml
[mcp_servers.tre-linux]
command = "python3"
args = ["/path/to/tre-framework/bench/connector/server.py"]
```

Call `docker_status` to check OrbStack and `chromium_status` to render a test document. The project sets `TRE_BROWSER_RUNTIME=tre-linux-container` so the check runs directly in the existing Tre Linux image without network access or workspace mounts, avoiding macOS Mach port denial (1100). Without that setting, the check tries host Chromium first and falls back to Linux on that denial. The result identifies the runtime. Build the image with a verification run before the first container browser check. For the full suite, call `run_verification` with `{"suite":"all","driver":"both"}` and read `verification_status`. The Linux kernel must allow `io_uring` for that part of the run.

For the same runner without MCP, from the Tre workspace:

```sh
docker --context orbstack compose -p tre-framework -f bench/connector/compose.yml \
  run --rm -T --name tre-linux tre-linux bash bench/connector/run-linux.sh all both
```

The Compose service builds its own verification image and uses ephemeral services for the benchmark processes. The active Docker context must be reachable from the process running the connector. Chromium is sourced from Playwright's Linux image, and browser package versions in the fixtures must match that image.

MCP and CLI runs share the `tre-framework` project, the `tre-framework-tre-linux:latest` image and the same Cargo and Qwik cache volumes. Both use the `tre-linux` container name and remove that container on exit. PostgreSQL remains available for subsequent runs. The runner writes per-stage logs and a tab-separated status table under `target-linux/verification/`. If installing one Qwik fixture fails, the runner records that failure and runs the independent suites.

MCP verification reuses the toolchain image when installed (without `--build`); source code is always bind-mounted from the current checkout. Rebuild explicitly after changing the Dockerfile or toolchain versions. If the image is absent, MCP builds it and stores Buildx state under `target-linux/buildx` (or an explicitly configured `BUILDX_CONFIG`) rather than writing to `~/.docker/buildx`.

The restricted `tre-orbstack` profile allows `auth.docker.io`, `registry-1.docker.io`, and `mcr.microsoft.com` for registry authentication and image metadata. With the network proxy enabled, `network.enabled = true` alone does not allow these domains; a missing domain rule causes `403 Forbidden` when BuildKit requests a Docker Hub token. No Docker login is needed for these public base images.

To rebuild with fresh registry metadata under the restricted profile, from the Tre workspace:

```sh
codex sandbox -P tre-orbstack -C "$PWD" /usr/bin/env \
  DOCKER_CONTEXT=orbstack BUILDX_CONFIG="$PWD/target-linux/buildx" \
  docker compose --progress plain -f bench/connector/compose.yml build --pull tre-linux
```

`--pull` refreshes base-image metadata while retaining valid build-cache layers. Registry access by the Docker daemon is separate from the local command proxy.

## Pilot release gate

Run `bash bench/connector/run-linux.sh pilot-release epoll` from the Linux container for the 24-hour Catalog gate. The workspace lock allows one `pilot-release` run at a time. The run checks Rust, cache coherence across two workers, byte-matched Gióng Web and selective handler preload before staging Catalog over TLS. The `epoll-rc` archive is frozen before traffic and identified by SHA-256. `pilot_archive_verified` is emitted after the gate passes.

- Place a previously verified Catalog archive and its `SHA256SUMS` in `target-linux/pilot-baseline/`, or set `TRE_PILOT_PREVIOUS_DIR` for an explicit baseline directory. Both the prior archive and its contents are verified. The gate starts its CLI separately and exercises rollback against the migrated test database. If generation names match, the asset bytes must also match. Without an archive the probe uses a synthetic app generation, which covers asset retention.
- `soak-start` records the start of the load proper. `soak-window` is emitted every 30 seconds with offered load, failures, scheduled and post-send latency, CPU, RSS and open descriptors. `soak-checkpoint` summarizes each completed hour. `soak-complete` is the terminal SLO verdict. A partial log provides progress and diagnostics.
- For a one-hour infrastructure check, pass `-e TRE_PILOT_SOAK_SECONDS=3600` to `docker compose run`. `giong-first epoll` uses the short gate by default. `all epoll` runs the correctness subset. The `pilot_performance` workflow targets the dedicated `tre-pilot-perf` runner.
- Run `pilot-capacity epoll` to verify a Catalog archive, sweep load across two replicas using a fixed database connection budget, and capture what happens after killing one replica. It finishes without starting a soak. To build a committed candidate while continuing to edit the main checkout, place a clean Tre checkout with its Gióng submodule at `target-linux/pilot-candidate/` or link to it with a relative symlink within the mounted workspace. The capacity stage rejects dirty changes in that checkout.

See the [Catalog runbook](../../apps/giong-catalog/README.md#gate-release-candidate).
