# Tre v0.3.0 — Headless UI, Live Regions and Clean TSX DX

Tre v0.3.0 brings ahead-of-time TSX, HTML-first headless UI and real-time SSE
Live Regions together on Gióng 1.6.37. This source release follows the
`0.3.0` crates already published to crates.io.

- **TSX DX** gets barrel imports for `@tre/ui`, `@tre/live` and `@tre/headless`.
  Cards, forms and fields get accessible IDs and labels, and drafts survive a
  `422` response.
- **Tre Dots** has PostgreSQL-backed sign-in, typed multi-tag filters, pagination
  and native create, read, update and delete forms. Use `tre auth create` to
  provision an account and `tre doctor --no-js` to check the route structure.
- **Bụi Tre UI** supports native dialogs and popovers. Icons compile to SVG
  sprites and motion uses native CSS where the browser supports it.
- **Live Regions** render SSE fragments and refresh them from PostgreSQL
  `LISTEN/NOTIFY`. This release uses the Gióng 1.6.37 stream and listener APIs.
  The zero-copy path and 50,000-client release benchmark are tracked separately.

## Installation

Download the archive for the host architecture and verify its accompanying
SHA-256 file. Rust users can install the matching registry version with:

```sh
cargo install tre-cli --version 0.3.0 --locked
```

See the [Tre website](https://concacotdua.github.io/tre-framework/) for the
quickstart and package links.

## Release evidence
