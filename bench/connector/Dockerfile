FROM rust:bookworm AS rust
FROM oven/bun:1.4.3 AS bun
FROM mcr.microsoft.com/playwright:v1.56.1-noble

COPY --from=rust /usr/local/cargo /usr/local/cargo
COPY --from=rust /usr/local/rustup /usr/local/rustup
COPY --from=bun /usr/local/bin/bun /usr/local/bin/bun

ENV CARGO_HOME=/usr/local/cargo \
    RUSTUP_HOME=/usr/local/rustup \
    PATH=/usr/local/cargo/bin:$PATH \
    PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1

RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential ca-certificates cmake curl libssl-dev pkg-config python3 \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /work
