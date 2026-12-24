use std::cell::RefCell;
use std::cmp::Reverse;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use giong::observe::{self, RequestRecord};
use giong_web::{Error, Req, Response};
use serde::Serialize;
use serde_json::{json, Value};
use tre_core::TreError;

pub(crate) const SCRIPT: &str = r#"<script defer src="/_tre/dev-indicator.js"></script>"#;
pub(crate) const TRACE_TOOL: &str = "tre_dev_request_trace";
pub(crate) const BUILD_TOOL: &str = "tre_dev_build_status";
pub(crate) const MCP_TOOLS: [(&str, &str); 2] = [
    (TRACE_TOOL, "Read the latest Tre Dev request capture, Gióng timings and TSX handler locations. Start a capture from Tre Dev."),
    (BUILD_TOOL, "Read the last Tre compiler attempt, the active build generation and source diagnostics."),
];
const TRACE_WINDOW: Duration = Duration::from_secs(5);
const TRACE_LIMIT: usize = 12;

#[derive(Clone, Serialize)]
pub(crate) struct BuildStatus {
    attempt: u64,
    generation: u64,
    duration_ms: u64,
    errors: usize,
    diagnostics: Vec<Diagnostic>,
}

impl BuildStatus {
    pub(crate) fn initial(duration: Duration) -> Self {
        Self { attempt: 1, generation: 1, duration_ms: duration.as_millis() as u64, errors: 0, diagnostics: Vec::new() }
    }

    pub(crate) fn finish(&mut self, duration: Duration, diagnostics: Vec<Diagnostic>, errors: usize) {
        self.attempt += 1;
        self.generation += u64::from(errors == 0);
        self.duration_ms = duration.as_millis() as u64;
        self.errors = errors;
        self.diagnostics = diagnostics;
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Diagnostic {
    code: String,
    message: String,
    source: Option<SourceExcerpt>,
}

pub(crate) fn diagnostics(root: &Path, errors: &[TreError]) -> Vec<Diagnostic> {
    errors.iter().take(8).map(|error| Diagnostic {
        code: error.code.to_string(),
        message: error.what.chars().take(500).collect(),
        source: error.location.as_deref().and_then(|location| source_excerpt(root, location)),
    }).collect()
}

#[derive(Clone, Serialize)]
pub(crate) struct SourceExcerpt {
    file: String,
    editor_path: String,
    line: usize,
    column: usize,
    lines: Vec<SourceLine>,
}

#[derive(Clone, Serialize)]
struct SourceLine {
    number: usize,
    text: String,
}

fn source_excerpt(root: &Path, location: &str) -> Option<SourceExcerpt> {
    let (location, column) = location.rsplit_once(':')?;
    let (file, line) = location.rsplit_once(':')?;
    let line = line.parse::<usize>().ok()?.checked_sub(1)?;
    let column = column.parse::<usize>().ok()?.checked_sub(1)?;
    excerpt(root, file, line, column, None)
}

pub(crate) fn mapped_source(root: &Path, map: &str, line: u32, column: u32) -> Option<SourceExcerpt> {
    let (line, column) = (line.checked_sub(1)?, column.checked_sub(1)?);
    let map = oxc_sourcemap::SourceMap::from_json_string(map).ok()?;
    let table = map.generate_lookup_table();
    let token = map.lookup_token(&table, line, column)?;
    if token.get_dst_line() != line {
        return None;
    }
    let source = token.get_source_id()?;
    excerpt(root, map.get_source(source)?, token.get_src_line() as usize,
            token.get_src_col() as usize, Some(map.get_source_content(source)?))
}

fn excerpt(root: &Path, file: &str, line: usize, column: usize, compiled_source: Option<&str>) -> Option<SourceExcerpt> {
    let file = root.join(file).canonicalize().ok()?;
    let relative = file.strip_prefix(root).ok()?;
    if !matches!(file.extension()?.to_str()?, "ts" | "tsx") {
        return None;
    }
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 256 * 1024 {
        return None;
    }
    let source = std::fs::read_to_string(&file).ok()?;
    let source = source.replace("\r\n", "\n");
    let lines: Vec<_> = source.split(['\n', '\r', '\u{2028}', '\u{2029}']).collect();
    let text = lines.get(line)?;
    let editor_column = if let Some(original) = compiled_source {
        // The map column is already UTF-16. An edited file no longer owns this frame.
        if original.replace("\r\n", "\n") != source || column > text.encode_utf16().count() {
            return None;
        }
        column + 1
    } else {
        text.chars().take(column).map(char::len_utf16).sum::<usize>() + 1
    };
    let first = line.saturating_sub(2);
    let last = (line + 3).min(lines.len());
    Some(SourceExcerpt {
        file: relative.to_str()?.to_owned(),
        editor_path: file.to_str()?.to_owned(),
        line: line + 1,
        column: editor_column,
        lines: (first..last).map(|index| SourceLine {
            number: index + 1,
            text: lines[index].trim_end_matches('\r').chars().take(300).collect(),
        }).collect(),
    })
}

#[derive(Clone)]
pub(crate) struct TraceCapture {
    runtime: giong::Handle,
    state: Rc<RefCell<TraceState>>,
    root: Arc<PathBuf>,
}

#[derive(Default)]
enum TraceState {
    #[default]
    Idle,
    Recording,
    Ready {
        generation: Arc<super::ProjectGeneration>,
        completed: u64,
        abandoned: u64,
        requests: Vec<TraceRequest>,
    },
}

#[derive(Clone)]
pub(crate) struct HandlerSource {
    pub file: String,
    pub source: Arc<str>,
    pub offset: u32,
}

impl HandlerSource {
    fn location(&self, root: &Path) -> Option<Value> {
        let file = root.join(&self.file).canonicalize().ok()?;
        let relative = file.strip_prefix(root).ok()?;
        let source = std::fs::File::open(&file).ok()?;
        let metadata = source.metadata().ok()?;
        if !metadata.is_file() || metadata.len() != self.source.len() as u64 {
            return None;
        }
        use std::io::Read;
        let mut current = String::new();
        source.take(self.source.len() as u64 + 1).read_to_string(&mut current).ok()?;
        if current != self.source.as_ref() {
            return None;
        }
        let prefix = self.source.get(..self.offset as usize)?.replace("\r\n", "\n");
        let mut lines = prefix.split(['\n', '\r', '\u{2028}', '\u{2029}']);
        let tail = lines.next_back()?;
        Some(json!({
            "file": relative.to_str()?,
            "editor_path": file.to_str()?,
            "line": lines.count() + 1,
            "column": tail.encode_utf16().count() + 1,
        }))
    }
}

#[derive(Serialize)]
pub(crate) struct TraceRequest {
    route: String,
    status: u16,
    total_us: u64,
    read_us: u64,
    poll_us: u64,
    pool_us: u64,
    query_us: u64,
    upstream_us: u64,
    other_us: u64,
    write_us: u64,
    blocked_us: u64,
}

impl TraceCapture {
    pub(crate) fn new(runtime: giong::Handle, root: PathBuf) -> Self {
        Self { runtime, state: Rc::default(), root: Arc::new(root) }
    }

    pub(crate) fn report(&self, current: &Arc<super::ProjectGeneration>) -> Value {
        match &*self.state.borrow() {
            TraceState::Idle => json!({ "state": "idle" }),
            TraceState::Recording => json!({ "state": "recording" }),
            TraceState::Ready { generation, completed, abandoned, requests } => {
                if !Arc::ptr_eq(generation, current) {
                    return json!({ "state": "stale" });
                }
                let requests: Vec<_> = requests.iter().map(|request| {
                    let mut item = json!(request);
                    if let Some(source) = generation.dev_handlers.get(&request.route)
                        .and_then(|handler| handler.location(&self.root))
                    {
                        item["source"] = source;
                    }
                    item
                }).collect();
                json!({ "state": "ready", "completed": completed, "abandoned": abandoned, "requests": requests })
            }
        }
    }

    pub(crate) fn start(&self, generation: Arc<super::ProjectGeneration>) -> bool {
        if self.runtime.is_request_tracing() || matches!(*self.state.borrow(), TraceState::Recording) {
            return false;
        }
        let _ = observe::take_requests();
        *self.state.borrow_mut() = TraceState::Recording;
        self.runtime.set_request_tracing(true);
        let capture = self.clone();
        // The bounded capture outlives the HTTP request that started it.
        drop(giong::spawn(async move {
            giong::time::sleep(TRACE_WINDOW).await;
            capture.runtime.set_request_tracing(false);
            let mut requests = Vec::new();
            let mut completed = 0;
            let mut abandoned = 0;
            for route in observe::take_requests().routes {
                let name = route.route.as_ref().map_or("(unmatched)", observe::Route::as_str);
                if name.split_once(' ').is_some_and(|(_, path)| path.starts_with("/_tre/")) {
                    continue;
                }
                completed += route.requests;
                abandoned += route.abandoned;
                requests.extend(route.slowest.into_iter().map(|row| TraceRequest::new(name, row)));
            }
            requests.sort_by_key(|request| Reverse(request.total_us));
            requests.truncate(TRACE_LIMIT);
            *capture.state.borrow_mut() = TraceState::Ready { generation, completed, abandoned, requests };
        }));
        true
    }
}

impl TraceRequest {
    fn new(route: &str, record: RequestRecord) -> Self {
        let us = |duration: Duration| duration.as_micros() as u64;
        Self {
            route: route.to_owned(), status: record.status, total_us: us(record.total),
            read_us: us(record.read), poll_us: us(record.poll), pool_us: us(record.pool.total),
            query_us: us(record.query.total), upstream_us: us(record.upstream.total),
            other_us: us(record.other), write_us: us(record.write), blocked_us: us(record.blocked),
        }
    }
}

pub(crate) fn loopback(authority: &str) -> bool {
    if let Ok(address) = authority.parse::<SocketAddr>() {
        return address.ip().is_loopback();
    }
    if let Ok(ip) = authority.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        return ip.is_loopback();
    }
    authority.eq_ignore_ascii_case("localhost")
        || authority.rsplit_once(':').is_some_and(|(host, port)| {
            host.eq_ignore_ascii_case("localhost") && port.parse::<u16>().is_ok()
        })
}

pub(crate) fn local_request<S>(req: &Req<S>) -> bool {
    req.header_str("host").is_some_and(loopback)
}

pub(crate) async fn js<S>(req: Req<S>) -> Result<Response, Error> {
    if !local_request(&req) {
        return Ok(Response::new(404));
    }
    Ok(asset("text/javascript; charset=utf-8", include_str!("dev_indicator.js")))
}

pub(crate) async fn css<S>(req: Req<S>) -> Result<Response, Error> {
    if !local_request(&req) {
        return Ok(Response::new(404));
    }
    Ok(asset("text/css; charset=utf-8", include_str!("dev_indicator.css")))
}

fn asset(content_type: &'static str, body: &'static str) -> Response {
    Response::new(200)
        .header("content-type", content_type)
        .header("cache-control", "no-store")
        .body(body.as_bytes().to_vec())
}
