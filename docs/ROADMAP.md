# Tre Framework Roadmap (`v0.3.0` → `v1.0.0`)

**Vision:** *Build in TSX. Run on Gióng.*
Tre combines ahead-of-time TSX ergonomics, native HTML resilience (*JavaScript optional*), and the **Full Gióng Stack** (Rust + Linux `io_uring`, HTTP/3, PostgreSQL, and gRPC) in a single lightweight binary.

---

## Release Milestones

| Version | Theme | Core Deliverables | Exit Gate |
| :--- | :--- | :--- | :--- |
| **`v0.3.0`** *(Candidate)* | **Clean DX, Headless UI & 50k SSE** | • Barrel imports (`@tre/ui`, `@tre/live`, `@tre/headless`), auto-IDs for `<Card title>` / `<Form>` / `<Field name>`, implicit `422` draft & error binding<br>• `@tre/headless` (**1.14 KB** gzipped) + flagship **Bụi Tre** dark theme (`ui.css`)<br>• `<LiveRegion>` SSE over Gióng `io_uring` with zero-copy `Arc<[u8]>` (`send_shared`), per-channel locks, 40ms burst coalescing, and PostgreSQL `LISTEN/NOTIFY`<br>• 36-line real-time starter (`examples/tre-live-board`) | • `tre-live` & `tre-compiler` 100% green<br>• 50,000 concurrent SSE clients on Linux `io_uring`<br>• Verified across Chromium, Firefox, WebKit (JS on & off) |
| **`v0.4.0`** | **Core Primitives & Zero-JS Craft** | • **`@tre/params`**: Typed URL search params (SSR + Zero-JS replacement for `nuqs`)<br>• **`@tre/auth`**: PostgreSQL-backed HTTP-only sessions, `tre auth create` and automatic CSRF protection for `<Form>`<br>• **`@tre/icons`**: Compile-time SVG sprite extraction (0 bytes JS)<br>• **`@tre/motion`**: CSS View Transitions + CSS Scroll-Driven Parallax (0 bytes JS)<br>• CLI **`tre doctor --no-js`** automated progressive audit | • Full CRUD + Search + Auth flows pass 100% with JS disabled<br>• 0 bytes client JS added for icons & page transitions |
| **`v0.5.0`** | **Full Gióng Stack (`HTTP/3` + `gRPC`)** | • **Edge / Browser:** **`giong-quic` (HTTP/3 + 0-RTT)** to minimize mobile/high-RTT latency<br>• **Internal BFF:** Built-in **`giong-grpc`** client (`ctx.grpc`) + gRPC Server Streaming into `RegionHub`<br>• **Micro-Directives (`< 1 KB`):** `tre:optimistic`, `tre:debounce`, `tre:shortcut="mod+k"`, `tre:copy`<br>• **`ctx.files`**: Zero-buffer multipart streaming uploads over `io_uring` | • Single Rust binary sharing one `io_uring` event loop across HTTP/3, SSE, Postgres, and gRPC<br>• Measurable p99 reduction for multi-service SSR aggregation |
| **`v0.6.0`** | **App Shells & Production Ops** | • Starter templates (`tre init --template ...`): **`tre-saas`** (Sidebar + Auth + DataTable + `Cmd+K`), **`tre-store`**, **`tre-docs`**<br>• Built-in CLI **`tre routes`** and **`tre bench`**<br>• 1-command Linux VPS / Container deploy presets (`< 25 MB` Docker image for Fly.io, Hetzner, Coolify) | • Production SaaS dashboard scaffolded in `< 5 minutes`<br>• Container `< 25 MB`, cold start `< 50 ms` |
| **`v1.0.0`** | **GA & Head-to-Head Dogfooding** | • Frozen stable APIs across `@tre/ui`, `@tre/headless`, `@tre/params`, `@tre/live`, `@tre/auth`<br>• **Public Head-to-Head Dogfooding:** Tre v1.0 vs Qwik City on an identical production app (`tre-saas` / `tre-store`)<br>• Full benchmark evidence & migration guides | • Clear wins over Qwik City across **HTML/JS payload**, **100% JS-Off compliance**, **50k SSE + HTTP/3 p99/RAM**, and **LOC** |

---

## Architectural Positioning & Explicit Trade-offs

* **Built for:** Linux VPS, containers, and bare-metal deployments (`io_uring`) running SaaS dashboards, commerce, admin tools, docs, and real-time boards.
* **Intentional trade-offs:** Tre does not run client-heavy React npm libraries or target syscall-restricted serverless sandboxes; instead it prioritizes native web standards, zero hydration overhead, and a single high-efficiency Rust binary.
