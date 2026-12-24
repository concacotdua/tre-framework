//! # tre-mcp
//!
//! Unified AI-Agent MCP Server (Streamable HTTP, MCP 2025-11-25) built on a
//! dedicated single-worker `giong` runtime thread.
//!
//! Combines Gióng runtime introspection (`Handle::pulse`, `DriverKind`, live task counts)
//! with Tre Framework Web/Resumability observability (`routes`, `qrl_graph`, `ssr_profile`,
//! `live_streams`, `explain_code`, `tre://llms.txt`, `tre://manifest`).

use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use giong::net::TcpListener;
use giong::observe;
use giong::Handle;
pub use giong_mcp;
use giong_http::{Request, Response, Server};
use serde_json::{json, Value};
use tre_core::{TreCode, TreError};
use tre_live::LiveHub;
use tre_router::TreTelemetryHub;

const MIN_TOKEN_LEN: usize = 16;

type ToolFuture = Pin<Box<dyn Future<Output = Result<Value, String>>>>;
type RouteToolCall = dyn Fn(String, Value) -> ToolFuture + Send + Sync;

/// Definition of a route-exported MCP tool passed to [`TreMcpConfig::route_tools`].
#[derive(Debug, Clone)]
pub struct RouteToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Option<Value>,
}

/// Conversion into a [`RouteToolDef`] so callers can pass `(name, description)` or a full schema.
pub trait IntoRouteToolDef {
    fn into_route_tool_def(self) -> RouteToolDef;
}

impl IntoRouteToolDef for RouteToolDef {
    fn into_route_tool_def(self) -> RouteToolDef {
        self
    }
}

impl IntoRouteToolDef for (String, String) {
    fn into_route_tool_def(self) -> RouteToolDef {
        RouteToolDef {
            name: self.0,
            description: self.1,
            input_schema: None,
        }
    }
}

/// Returns `true` if `name` is syntactically valid for a route-scoped MCP tool and does not
/// shadow any built-in runtime inspection tool.
pub fn is_valid_route_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        && !tool_definitions()
            .as_array()
            .expect("built-in tools")
            .iter()
            .any(|tool| tool["name"].as_str() == Some(name))
}

#[derive(Clone)]
struct RouteTools {
    definitions: BTreeMap<String, Value>,
    call: Arc<RouteToolCall>,
}

/// Configuration for starting [`TreMcpServer`].
#[derive(Clone)]
pub struct TreMcpConfig {
    addr: String,
    token: Option<String>,
    allow_unauthenticated: bool,
    target_runtime: Option<Handle>,
    telemetry: TreTelemetryHub,
    live: LiveHub,
    route_tools: Option<Arc<RouteTools>>,
}

impl TreMcpConfig {
    pub fn tcp(addr: impl Into<String>, telemetry: TreTelemetryHub, live: LiveHub) -> Self {
        Self {
            addr: addr.into(),
            token: None,
            allow_unauthenticated: false,
            target_runtime: None,
            telemetry,
            live,
            route_tools: None,
        }
    }

    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    pub fn allow_unauthenticated(mut self) -> Self {
        self.allow_unauthenticated = true;
        self
    }

    /// Attaches a Gióng runtime [`Handle`] so `overview` reports live worker pulses & drivers.
    pub fn runtime(mut self, handle: Handle) -> Self {
        self.target_runtime = Some(handle);
        self
    }

    /// Registers globally named route tools and their worker dispatch function.
    pub fn route_tools<T, F, Fut>(
        mut self,
        definitions: impl IntoIterator<Item = T>,
        call: F,
    ) -> Result<Self, TreError>
    where
        T: IntoRouteToolDef,
        F: Fn(String, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value, String>> + 'static,
    {
        let mut registered = BTreeMap::new();
        for item in definitions {
            let RouteToolDef { name, description, input_schema } = item.into_route_tool_def();
            if !is_valid_route_tool_name(&name) || registered.contains_key(&name) {
                return Err(TreError::from_code(TreCode::Q0501, format!("invalid or conflicting MCP tool name `{name}`")));
            }
            let schema = input_schema
                .filter(|v| v.is_object())
                .unwrap_or_else(|| json!({ "type": "object" }));
            let definition = json!({ "name": name, "description": description, "inputSchema": schema });
            registered.insert(name, definition);
        }
        self.route_tools = Some(Arc::new(RouteTools {
            definitions: registered,
            call: Arc::new(move |name, args| Box::pin(call(name, args))),
        }));
        Ok(self)
    }

    /// Starts the dedicated MCP server thread. Dropping the returned [`TreMcpServer`] stops it.
    pub fn start(self) -> Result<TreMcpServer, TreError> {
        let sock_addr: SocketAddr = self.addr.parse().map_err(|e| {
            TreError::from_code(TreCode::Q0501, format!("invalid MCP TCP address `{}`: {e}", self.addr))
        })?;
        if !sock_addr.ip().is_loopback() {
            return Err(TreError::from_code(
                TreCode::Q0501,
                format!("MCP server refuses non-loopback address `{}`", sock_addr.ip()),
            ));
        }

        if let Some(tok) = &self.token {
            if tok.len() < MIN_TOKEN_LEN {
                return Err(TreError::from_code(
                    TreCode::Q0501,
                    format!("MCP Bearer token must be at least {MIN_TOKEN_LEN} characters"),
                ));
            }
        } else if !self.allow_unauthenticated || self.route_tools.is_some() {
            return Err(TreError::from_code(
                TreCode::Q0501,
                "MCP TCP server requires a Bearer token (only built-in tools allow unauthenticated mode)",
            ));
        }

        let (ready_tx, ready_rx) = mpsc::channel::<io::Result<(SocketAddr, Handle)>>();
        let expected_token = self.token;
        let target_rt = self.target_runtime;
        let telemetry = self.telemetry;
        let live = self.live;
        let route_tools = self.route_tools;

        let thread = thread::Builder::new()
            .name("tre-mcp".into())
            .spawn(move || {
                let rt = match giong::Builder::new().workers(1).build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let mcp_handle = rt.handle();
                let _ = rt.run(move |_w| {
                    let ready_tx = ready_tx.clone();
                    let mcp_handle = mcp_handle.clone();
                    let expected_token = expected_token.clone();
                    let target_rt = target_rt.clone();
                    let telemetry = telemetry.clone();
                    let live = live.clone();
                    let route_tools = route_tools.clone();
                    async move {
                        let listener = match TcpListener::bind(sock_addr) {
                            Ok(l) => l,
                            Err(e) => {
                                let _ = ready_tx.send(Err(e));
                                return;
                            }
                        };
                        let bound = match listener.local_addr() {
                            Ok(a) => a,
                            Err(e) => {
                                let _ = ready_tx.send(Err(e));
                                return;
                            }
                        };
                        let _ = ready_tx.send(Ok((bound, mcp_handle)));

                        let handler = move |req: Request| {
                            let token_cfg = expected_token.clone();
                            let rt_ref = target_rt.clone();
                            let tel = telemetry.clone();
                            let live_ref = live.clone();
                            let route_tools = route_tools.clone();
                            async move {
                                handle_mcp_http(
                                    req,
                                    token_cfg.as_deref(),
                                    rt_ref.as_ref(),
                                    &tel,
                                    &live_ref,
                                    route_tools.as_deref(),
                                )
                                .await
                            }
                        };
                        Server::new().serve(listener, handler).await;
                    }
                });
            })
            .map_err(|e| TreError::from_code(TreCode::Q0501, format!("failed to spawn tre-mcp thread: {e}")))?;

        let (bound_addr, mcp_handle) = ready_rx
            .recv()
            .map_err(|_| TreError::from_code(TreCode::Q0501, "tre-mcp thread exited before binding"))?
            .map_err(|e| TreError::from_code(TreCode::Q0501, format!("tre-mcp bind failed: {e}")))?;

        Ok(TreMcpServer {
            addr: bound_addr,
            mcp_handle,
            thread: Some(thread),
        })
    }
}

/// Running handle for `tre-mcp`; dropping stops the MCP runtime cleanly.
pub struct TreMcpServer {
    addr: SocketAddr,
    mcp_handle: Handle,
    thread: Option<JoinHandle<()>>,
}

impl TreMcpServer {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }

    pub fn shutdown(mut self) {
        self.mcp_handle.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for TreMcpServer {
    fn drop(&mut self) {
        self.mcp_handle.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn is_loopback_host(host: &str) -> bool {
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.split(']').next())
        .unwrap_or_else(|| host.split(':').next().unwrap_or(host));
    if bare.eq_ignore_ascii_case("localhost") {
        return true;
    }
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

async fn handle_mcp_http(
    req: Request,
    expected_token: Option<&str>,
    target_rt: Option<&Handle>,
    telemetry: &TreTelemetryHub,
    live: &LiveHub,
    route_tools: Option<&RouteTools>,
) -> Response {
    // 1. DNS rebinding protection: Host & Origin must be loopback.
    if let Some(host) = req.header("host").and_then(|b| std::str::from_utf8(b).ok()) {
        if !is_loopback_host(host) {
            return Response::new(403).body("non-loopback Host rejected by tre-mcp");
        }
    }
    if let Some(origin) = req.header("origin").and_then(|b| std::str::from_utf8(b).ok()) {
        let origin_host = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"))
            .unwrap_or(origin)
            .split('/')
            .next()
            .unwrap_or("");
        if !is_loopback_host(origin_host) {
            return Response::new(403).body("non-loopback Origin rejected by tre-mcp");
        }
    }

    // 2. Bearer token authentication.
    if let Some(expected) = expected_token {
        let auth_ok = req
            .header("authorization")
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|tok| constant_time_eq(tok.as_bytes(), expected.as_bytes()));
        if !auth_ok {
            return Response::new(401)
                .header("www-authenticate", "Bearer")
                .body("unauthorized");
        }
    }

    if req.path() != "/mcp" {
        return Response::new(404).body("not found");
    }
    if req.method() != "POST" {
        return Response::new(405)
            .header("allow", "POST")
            .body("method not allowed");
    }

    let msg: Value = match serde_json::from_slice(req.body()) {
        Ok(v) => v,
        Err(e) => {
            return json_rpc_response(
                200,
                json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {e}") }
                }),
            );
        }
    };

    // JSON-RPC Notification (no `id`) -> 202 Accepted
    let Some(id) = msg.get("id").cloned() else {
        return Response::new(202);
    };

    let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false }
            },
            "serverInfo": {
                "name": "tre-mcp",
                "version": env!("CARGO_PKG_VERSION"),
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => {
            let mut tools = tool_definitions();
            if let Some(routes) = route_tools {
                tools.as_array_mut().expect("built-in tools").extend(routes.definitions.values().cloned());
            }
            Ok(json!({ "tools": tools }))
        }
        "tools/call" => dispatch_tool_call(&params, target_rt, telemetry, live, route_tools).await,
        "resources/list" => Ok(json!({
            "resources": [
                {
                    "uri": "tre://llms.txt",
                    "name": "Tre Framework LLMs Guide",
                    "mimeType": "text/markdown"
                },
                {
                    "uri": "tre://manifest",
                    "name": "Tre Route & QRL Build Manifest",
                    "mimeType": "application/json"
                }
            ]
        })),
        "resources/read" => dispatch_resource_read(&params, telemetry),
        other => Err((-32601, format!("method `{other}` not found"))),
    };

    match result {
        Ok(res) => json_rpc_response(
            200,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": res
            }),
        ),
        Err((code, message)) => json_rpc_response(
            200,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": message }
            }),
        ),
    }
}

async fn collect_worker_snapshots(rt: &Handle) -> Vec<Result<observe::Snapshot, String>> {
    let mut handles = Vec::with_capacity(rt.workers());
    for w in 0..rt.workers() {
        handles.push(rt.spawn_on(w, || async { observe::snapshot() }));
    }
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        match giong::time::timeout(Duration::from_millis(500), h).await {
            Ok(Ok(s)) => out.push(Ok(s)),
            Ok(Err(e)) => out.push(Err(format!("snapshot join failed: {e:?}"))),
            Err(_) => out.push(Err("worker snapshot timed out (worker may be blocked)".to_string())),
        }
    }
    out
}

async fn dispatch_tool_call(
    params: &Value,
    target_rt: Option<&Handle>,
    telemetry: &TreTelemetryHub,
    live: &LiveHub,
    route_tools: Option<&RouteTools>,
) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or((-32602, "missing tool `name`".to_string()))?;
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    if let Some(routes) = route_tools.filter(|tools| tools.definitions.contains_key(name)) {
        if !args.is_object() {
            return Err((-32602, "tool `arguments` must be an object".to_owned()));
        }
        return Ok(match (routes.call)(name.to_owned(), args).await {
            Ok(value) => {
                let structured = if value.is_object() { value } else { json!({ "value": value }) };
                json!({ "content": [{ "type": "text", "text": structured.to_string() }],
                        "structuredContent": structured, "isError": false })
            }
            Err(message) => json!({ "content": [{ "type": "text", "text": message }], "isError": true }),
        });
    }

    let structured = match name {
        "overview" => {
            let workers: Vec<Value> = if let Some(rt) = target_rt {
                (0..rt.workers())
                    .map(|w| {
                        let p = rt.pulse(w);
                        json!({
                            "worker": p.worker,
                            "state": format!("{:?}", p.state),
                            "driver": p.driver.map(|d| format!("{d:?}")),
                            "ticks": p.ticks,
                            "polls": p.polls,
                            "tasks": p.tasks,
                            "runnable": p.runnable,
                            "idle_ms": p.idle.as_millis(),
                            "polling": p.polling.map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())),
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let routes = telemetry.route_snapshots();
            let manifest = telemetry.manifest().unwrap_or_default();
            let live_metrics = live.metrics();
            json!({
                "framework": "tre",
                "workers_count": workers.len(),
                "workers": workers,
                "routes_count": routes.len(),
                "qrl_chunks_count": manifest.chunks.len(),
                "live_subscribers": live_metrics.active_subscribers,
            })
        }
        "workers" => {
            let list: Vec<Value> = if let Some(rt) = target_rt {
                let snaps = collect_worker_snapshots(rt).await;
                snaps
                    .into_iter()
                    .enumerate()
                    .map(|(w, res)| match res {
                        Ok(s) => json!({
                            "worker": s.worker,
                            "driver": s.driver.name(),
                            "tasks": s.tasks,
                            "runnable": s.runnable,
                            "timers": s.timers,
                            "io_in_flight": s.io_in_flight,
                            "recv_buffers": s.recv_buffers,
                            "recv_buffers_free": s.recv_buffers_free,
                            "draining": s.draining,
                        }),
                        Err(err) => json!({ "worker": w, "snapshot_error": err }),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            json!({ "workers": list })
        }
        "tasks" => {
            let mut by_loc: BTreeMap<String, usize> = BTreeMap::new();
            let mut total = 0usize;
            if let Some(rt) = target_rt {
                for res in collect_worker_snapshots(rt).await.into_iter().flatten() {
                    total += res.tasks;
                    for (loc, count) in res.tasks_by_location {
                        let key = format!("{}:{}:{}", loc.file(), loc.line(), loc.column());
                        *by_loc.entry(key).or_insert(0) += count;
                    }
                }
            }
            let locations: Vec<Value> = by_loc
                .into_iter()
                .map(|(location, count)| json!({ "location": location, "count": count }))
                .collect();
            json!({ "total_tasks": total, "by_location": locations })
        }
        "sources" => {
            let mut sources = Vec::new();
            if let Some(rt) = target_rt {
                for res in collect_worker_snapshots(rt).await.into_iter().flatten() {
                    for src in res.sources {
                        let stats_map: BTreeMap<&str, u64> = src.stats.into_iter().collect();
                        sources.push(json!({
                            "worker": res.worker,
                            "kind": src.kind,
                            "name": src.name,
                            "stats": stats_map,
                        }));
                    }
                }
            }
            json!({ "sources": sources })
        }
        "profile" => {
            let duration_ms = args
                .get("duration_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(100)
                .clamp(20, 5_000);
            let mut sites: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
            if let Some(rt) = target_rt {
                rt.set_profiling(true);
                giong::time::sleep(Duration::from_millis(duration_ms)).await;
                rt.set_profiling(false);
                for w in 0..rt.workers() {
                    if let Ok(Ok(profs)) = giong::time::timeout(
                        Duration::from_millis(500),
                        rt.spawn_on(w, || async { observe::take_profile() }),
                    )
                    .await
                    {
                        for p in profs {
                            let loc = format!(
                                "{}:{}:{}",
                                p.location.file(),
                                p.location.line(),
                                p.location.column()
                            );
                            let entry = sites.entry(loc).or_insert((0, 0, 0));
                            entry.0 += p.polls;
                            entry.1 += p.total.as_micros() as u64;
                            entry.2 = entry.2.max(p.max.as_micros() as u64);
                        }
                    }
                }
            }
            let list: Vec<Value> = sites
                .into_iter()
                .map(|(location, (polls, total_us, max_us))| {
                    json!({ "location": location, "polls": polls, "total_us": total_us, "max_us": max_us })
                })
                .collect();
            json!({ "duration_ms": duration_ms, "sites": list })
        }
        "routes" => {
            let routes = telemetry.route_snapshots();
            json!({ "routes": routes })
        }
        "qrl_graph" => {
            let route_filter = args.get("route").and_then(|v| v.as_str());
            let manifest = telemetry.manifest().unwrap_or_default();
            let chunks: Vec<Value> = manifest
                .chunks
                .values()
                .filter(|c| {
                    route_filter.is_none_or(|r| {
                        manifest
                            .routes
                            .get(r)
                            .is_some_and(|rm| rm.qrl_ids.contains(&c.id))
                    })
                })
                .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
                .collect();
            let total_gzip_bytes: usize = manifest.chunks.values().map(|c| c.gzip_bytes).sum();
            json!({
                "chunks": chunks,
                "early_hints": manifest.early_hints,
                "total_gzip_bytes": total_gzip_bytes,
            })
        }
        "signals_trace" => {
            let manifest = telemetry.manifest().unwrap_or_default();
            let total_captures: usize = manifest.chunks.values().map(|c| c.captures.len()).sum();
            let chunks_with_captures: Vec<Value> = manifest
                .chunks
                .values()
                .filter(|c| !c.captures.is_empty())
                .map(|c| {
                    json!({
                        "id": c.id,
                        "symbol": c.symbol,
                        "captures": c.captures,
                        "raw_bytes": c.raw_bytes,
                    })
                })
                .collect();
            json!({
                "total_captures": total_captures,
                "chunks": chunks_with_captures,
                "browser": telemetry.browser_inspect(),
            })
        }
        "browser_inspect" => {
            json!({ "browser": telemetry.browser_inspect() })
        }
        "ssr_profile" => {
            let routes = telemetry.route_snapshots();
            let profiles: Vec<Value> = routes
                .into_iter()
                .map(|r| {
                    json!({
                        "pattern": r.pattern,
                        "requests": r.requests,
                        "avg_us": r.avg_us,
                        "max_us": r.max_us,
                        "preload_hints_emitted": r.preload_hints_emitted,
                        "last_ssr": r.last_ssr,
                    })
                })
                .collect();
            json!({ "profiles": profiles })
        }
        "live_streams" => serde_json::to_value(live.metrics()).unwrap_or(Value::Null),
        "explain_code" => {
            let raw_code = args
                .get("code")
                .and_then(|v| v.as_str())
                .ok_or((-32602, "missing `arguments.code`".to_string()))?;
            let Some(code) = TreCode::parse(raw_code) else {
                return Err((
                    -32602,
                    TreError::from_code(
                        TreCode::Q0502,
                        format!("unknown Tre error code `{raw_code}`"),
                    )
                    .explain(),
                ));
            };
            let (why, fix) = code.docs();
            json!({
                "code": code.as_str(),
                "status": code.default_status(),
                "title": code.title(),
                "why": why,
                "fix": fix,
            })
        }
        other => return Err((-32602, format!("unknown tool `{other}`"))),
    };

    Ok(json!({
        "content": [
            { "type": "text", "text": structured.to_string() }
        ],
        "structuredContent": structured,
        "isError": false
    }))
}

fn dispatch_resource_read(
    params: &Value,
    telemetry: &TreTelemetryHub,
) -> Result<Value, (i32, String)> {
    let uri = params
        .get("uri")
        .and_then(|v| v.as_str())
        .ok_or((-32602, "missing `uri`".to_string()))?;

    if uri == "tre://llms.txt" {
        return Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "text/markdown",
                "text": LLMS_TXT,
            }]
        }));
    }
    if uri == "tre://manifest" {
        let manifest = telemetry.manifest().unwrap_or_default();
        let text = serde_json::to_string_pretty(&manifest).unwrap_or_default();
        return Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "application/json",
                "text": text,
            }]
        }));
    }
    if let Some(code_str) = uri.strip_prefix("tre://errors/") {
        if let Some(code) = TreCode::parse(code_str) {
            let (why, fix) = code.docs();
            let text = format!("# {} — {}\n\n- Status: {}\n- Why: {}\n- Fix: {}\n", code, code.title(), code.default_status(), why, fix);
            return Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "text/markdown",
                    "text": text,
                }]
            }));
        }
    }
    Err((-32002, format!("resource `{uri}` not found")))
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "overview",
            "title": "Tre & Gióng Runtime Overview",
            "description": "Inspect Gióng worker states, I/O drivers (io_uring/epoll), task counts, plus Tre routes/QRL/live stream totals.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "workers",
            "title": "Gióng Worker Snapshots",
            "description": "Detailed per-worker snapshot: timers, io_in_flight, recv_buffers, tasks, runnable, draining.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "tasks",
            "title": "Live Tasks by Spawn Location",
            "description": "Group live tasks across Gióng workers by #[track_caller] spawn location to detect async leaks.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "sources",
            "title": "Registered Gióng Observe Sources",
            "description": "Read statistics from registered giong::observe::Source instances (DB/Redis pools, custom caches).",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "profile",
            "title": "Worker Task Poll Profiler",
            "description": "Enable poll timing for duration_ms (20..5000) and report hot spawn locations.",
            "inputSchema": {
                "type": "object",
                "properties": { "duration_ms": { "type": "integer" } },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "routes",
            "title": "Tre Routes Telemetry",
            "description": "List registered Tre routes with request counts, errors, avg/max latency, and preload hint counts.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "qrl_graph",
            "title": "QRL Chunk & Early Hint Graph",
            "description": "Inspect compiled QRL chunks, raw/gzip byte sizes, captured slots, and predictive Early Hint edges.",
            "inputSchema": {
                "type": "object",
                "properties": { "route": { "type": "string" } },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "signals_trace",
            "title": "Signals & Snapshot Capture Trace",
            "description": "Inspect QRL lexical captures and live browser snapshot byte overhead.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "browser_inspect",
            "title": "Live Browser Resumability Inspector",
            "description": "Read live @tre/dev-bridge report: resumed vs unresumed containers, loaded QRLs, and 0ms hydration verification.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "ssr_profile",
            "title": "SSR Phase Timing Profile",
            "description": "Breakdown of route SSR phases (loader_us, shell_us, total_us) and preload hit telemetry.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "live_streams",
            "title": "Live Signal Streams",
            "description": "Inspect active useLiveSignal$ topics, SSE subscribers, published deltas, and dropped slow subscribers.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        },
        {
            "name": "explain_code",
            "title": "Explain TRE-Qxxxx Error Code",
            "description": "Look up exact cause and remediation for any TRE-Qxxxx framework or compiler diagnostic code.",
            "inputSchema": {
                "type": "object",
                "properties": { "code": { "type": "string" } },
                "required": ["code"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
        }
    ])
}

fn json_rpc_response(status: u16, val: Value) -> Response {
    Response::new(status)
        .header("content-type", "application/json")
        .body(val.to_string())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Concise machine-readable guide served at `tre://llms.txt` and `tre llms-txt`.
pub const LLMS_TXT: &str = r#"# Tre Framework (`tre`) — Agent Reference
- Built on Gióng (`io_uring` thread-per-core Linux runtime + `epoll` fallback).
- Workers are `!Send`: keep per-worker state in `Rc<RefCell<...>>`, never block a worker thread.
- Resumability boundaries: `component$`, `onClick$`/`on*$`, `$`, `useTask$`, `routeLoader$`, `routeAction$`, `server$`, `useLiveSignal$`, `wasm$`.
- Static compiler rules:
  - `TRE-Q0101`: Never capture server-only bindings (`db`, `*Pool`, `process.env`, server imports) inside client QRLs.
  - `TRE-Q0102`: Never capture non-serializable values (raw functions, `Promise`, `WeakMap`, arbitrary class instances) in `$()`.
  - `TRE-Q0103`: Object captures accessing only static fields are automatically narrowed (`user` -> `user.id`).
- Binary Snapshot format (`TRES` v1) embedded in `<script type="tre/bin" tre:c="...">` and streamed per Suspense chunk.
- Errors follow RFC 9457 `application/problem+json` with stable `TRE-Qxxxx` codes.
"#;
