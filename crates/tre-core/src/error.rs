use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Stable error codes for Tre Framework (`TRE-Qxxxx`).
///
/// Mirrors Gióng's `GIONG-Exxxx` philosophy: every error carries a deterministic
/// code, what failed, why it failed, and how to fix it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TreCode {
    /// `TRE-Q0001`: Invalid QRL identifier or malformed `tre:on` binding syntax.
    Q0001,
    /// `TRE-Q0002`: Corrupt, truncated, or oversized TRES binary snapshot payload.
    Q0002,
    /// `TRE-Q0003`: Unsupported snapshot value tag or excessive nesting depth.
    Q0003,
    /// `TRE-Q0101`: Client QRL boundary captures a server-only symbol (secret/DB/runtime leak).
    Q0101,
    /// `TRE-Q0102`: QRL boundary captures a non-serializable value (function, Promise, class, socket).
    Q0102,
    /// `TRE-Q0103`: Compiler narrowed an outer object capture to only the fields accessed in AST.
    Q0103,
    /// `TRE-Q0104`: Invalid TSX/TS syntax or unsupported `$()` boundary nesting.
    Q0104,
    /// `TRE-Q0201`: SSR stream cancelled mid-flight by client disconnect or timeout.
    Q0201,
    /// `TRE-Q0202`: Missing resumable container or Suspense boundary mismatch.
    Q0202,
    /// `TRE-Q0301`: Route not found in Tre router manifest.
    Q0301,
    /// `TRE-Q0302`: Form action or `server$` RPC payload validation failed.
    Q0302,
    /// `TRE-Q0303`: CSRF Origin/Referer validation failed on mutating action.
    Q0303,
    /// `TRE-Q0304`: A required route dependency is temporarily unavailable.
    Q0304,
    /// `TRE-Q0401`: Live signal topic not registered on worker broker.
    Q0401,
    /// `TRE-Q0402`: Live signal subscriber closed due to slow-consumer backpressure.
    Q0402,
    /// `TRE-Q0501`: MCP endpoint authentication or loopback/Host check failed.
    Q0501,
    /// `TRE-Q0502`: MCP tool called with invalid arguments or unknown error code.
    Q0502,
}

impl TreCode {
    /// Complete list of all Tre diagnostic codes.
    pub const ALL: &'static [TreCode] = &[
        Self::Q0001,
        Self::Q0002,
        Self::Q0003,
        Self::Q0101,
        Self::Q0102,
        Self::Q0103,
        Self::Q0104,
        Self::Q0201,
        Self::Q0202,
        Self::Q0301,
        Self::Q0302,
        Self::Q0303,
        Self::Q0304,
        Self::Q0401,
        Self::Q0402,
        Self::Q0501,
        Self::Q0502,
    ];

    /// Returns the canonical string code, e.g. `"TRE-Q0101"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Q0001 => "TRE-Q0001",
            Self::Q0002 => "TRE-Q0002",
            Self::Q0003 => "TRE-Q0003",
            Self::Q0101 => "TRE-Q0101",
            Self::Q0102 => "TRE-Q0102",
            Self::Q0103 => "TRE-Q0103",
            Self::Q0104 => "TRE-Q0104",
            Self::Q0201 => "TRE-Q0201",
            Self::Q0202 => "TRE-Q0202",
            Self::Q0301 => "TRE-Q0301",
            Self::Q0302 => "TRE-Q0302",
            Self::Q0303 => "TRE-Q0303",
            Self::Q0304 => "TRE-Q0304",
            Self::Q0401 => "TRE-Q0401",
            Self::Q0402 => "TRE-Q0402",
            Self::Q0501 => "TRE-Q0501",
            Self::Q0502 => "TRE-Q0502",
        }
    }

    /// Parses a code string such as `"TRE-Q0101"` or `"Q0101"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_uppercase();
        let suffix = normalized.strip_prefix("TRE-").unwrap_or(&normalized);
        match suffix {
            "Q0001" => Some(Self::Q0001),
            "Q0002" => Some(Self::Q0002),
            "Q0003" => Some(Self::Q0003),
            "Q0101" => Some(Self::Q0101),
            "Q0102" => Some(Self::Q0102),
            "Q0103" => Some(Self::Q0103),
            "Q0104" => Some(Self::Q0104),
            "Q0201" => Some(Self::Q0201),
            "Q0202" => Some(Self::Q0202),
            "Q0301" => Some(Self::Q0301),
            "Q0302" => Some(Self::Q0302),
            "Q0303" => Some(Self::Q0303),
            "Q0304" => Some(Self::Q0304),
            "Q0401" => Some(Self::Q0401),
            "Q0402" => Some(Self::Q0402),
            "Q0501" => Some(Self::Q0501),
            "Q0502" => Some(Self::Q0502),
            _ => None,
        }
    }

    /// Default HTTP status associated with this code.
    pub const fn default_status(self) -> u16 {
        match self {
            Self::Q0001 | Self::Q0002 | Self::Q0003 | Self::Q0502 => 400,
            Self::Q0101 | Self::Q0102 | Self::Q0103 | Self::Q0104 | Self::Q0202 => 500,
            Self::Q0201 => 499,
            Self::Q0301 | Self::Q0401 => 404,
            Self::Q0302 => 422,
            Self::Q0303 => 403,
            Self::Q0304 | Self::Q0402 => 503,
            Self::Q0501 => 401,
        }
    }

    /// Short title for RFC 9457 `title` and MCP `explain_code`.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Q0001 => "Invalid QRL Identifier",
            Self::Q0002 => "Corrupt Binary Snapshot",
            Self::Q0003 => "Unsupported Snapshot Type",
            Self::Q0101 => "Server-Only Symbol Captured in Client QRL",
            Self::Q0102 => "Non-Serializable Value Captured in QRL",
            Self::Q0103 => "Oversized Capture Narrowed by Compiler",
            Self::Q0104 => "Invalid TSX/TS or Boundary Syntax",
            Self::Q0201 => "SSR Stream Cancelled",
            Self::Q0202 => "Missing Resumable Container",
            Self::Q0301 => "Route Not Found",
            Self::Q0302 => "Action Validation Failed",
            Self::Q0303 => "Cross-Origin Action Rejected",
            Self::Q0304 => "Route Dependency Unavailable",
            Self::Q0401 => "Live Signal Topic Not Found",
            Self::Q0402 => "Live Signal Subscriber Backpressure",
            Self::Q0501 => "MCP Unauthorized",
            Self::Q0502 => "Invalid MCP Tool Arguments",
        }
    }

    /// Detailed documentation entry `(cause, fix)` used by CLI and `tre-mcp`'s `explain_code`.
    pub const fn docs(self) -> (&'static str, &'static str) {
        match self {
            Self::Q0001 => (
                "A QRL reference or `tre:on` attribute does not match `<event>:<qrl_id>[#slot0,slot1]`.",
                "Ensure QRL IDs are generated by `tre-compiler` (`c_<16-hex>`) and slots are unsigned integers.",
            ),
            Self::Q0002 => (
                "The binary TRES snapshot header, length prefix, or UTF-8 payload is malformed or truncated.",
                "Do not hand-edit `<script type=\"tre/bin\">`; re-render from `tre-ssr` or verify base64url encoding.",
            ),
            Self::Q0003 => (
                "The TRES decoder encountered an unknown type tag or nesting depth above 64.",
                "Flatten deeply nested structures or upgrade `@tre/core` and `tre-core` to the same protocol version.",
            ),
            Self::Q0101 => (
                "A client `$()` closure (e.g. `onClick$`) references a server-only binding such as a database pool, `process.env`, or `giong_*` resource.",
                "Move the sensitive logic into `server$(...)`, `routeLoader$(...)`, or `routeAction$(...)`, and pass only serialized DTO primitives to the client.",
            ),
            Self::Q0102 => (
                "A `$()` closure captures a runtime value (raw function, Promise, WeakMap, class instance, socket) that cannot cross the SSR-to-browser boundary.",
                "Wrap signals in `useSignal(...)`, extract plain serializable properties before `$()`, or move the callback into its own `$()` QRL.",
            ),
            Self::Q0103 => (
                "A `$()` closure captured an outer object identifier while only accessing a subset of its fields.",
                "Tre automatically narrowed the capture to accessed fields; destructure explicitly if you want to silence this notice.",
            ),
            Self::Q0104 => (
                "The Oxc parser failed to parse the TSX/TS file or encountered an illegal `$()` boundary nesting.",
                "Fix the syntax error reported at the highlighted span and keep server-only `$` hooks at top-level or component root.",
            ),
            Self::Q0201 => (
                "The HTTP client disconnected or timed out while `tre-ssr` was streaming Suspense chunks.",
                "Normal for aborted browser navigations; wrap irreversible writes in `giong::spawn` instead of post-await SSR steps.",
            ),
            Self::Q0202 => (
                "A resumable child slot or Suspense placeholder referenced a container ID that was not initialized.",
                "Ensure every `ContainerRenderer` calls `begin_container` before emitting `tre:on` or `tre:t` bindings.",
            ),
            Self::Q0301 => (
                "No registered Tre route matched the incoming HTTP path.",
                "Check `tre routes` or the `routes` MCP tool to inspect registered patterns.",
            ),
            Self::Q0302 => (
                "Form or JSON input sent to a `routeAction$` or `server$` failed typed schema validation.",
                "Inspect `field_errors` in the RFC 9457 response body and correct the submitted fields.",
            ),
            Self::Q0303 => (
                "A mutating POST action failed Origin/Host/CSRF verification.",
                "Submit forms from the same origin or include a matching `Origin` header for RPC calls.",
            ),
            Self::Q0304 => (
                "A route dependency could not complete the operation.",
                "Check dependency readiness and pool health. Confirm the result of a write before retrying it.",
            ),
            Self::Q0401 => (
                "The requested `useLiveSignal$` topic has no active producer on this worker.",
                "Register the topic on `LiveBroker` at worker startup before subscribing.",
            ),
            Self::Q0402 => (
                "A live SSE subscriber lagged behind `Body::channel()` capacity and was dropped to protect worker RAM.",
                "Reconnect with `Last-Event-ID` or reduce delta publish rate on the server topic.",
            ),
            Self::Q0501 => (
                "The MCP request lacked a valid Bearer token, used a non-loopback Host, or failed Origin checks.",
                "Pass `Authorization: Bearer <TRE_MCP_TOKEN>` (16+ chars) and connect to `127.0.0.1` / `::1`.",
            ),
            Self::Q0502 => (
                "An MCP `tools/call` payload failed schema validation or asked for an unknown identifier.",
                "Check the tool's `inputSchema` from `tools/list` and pass valid fields.",
            ),
        }
    }
}

impl fmt::Display for TreCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Self-explaining structured error used across Tre compiler, SSR, router, live broker, and MCP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreError {
    pub code: TreCode,
    pub status: u16,
    pub what: String,
    pub why: String,
    pub fix: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub field_errors: BTreeMap<String, String>,
}

impl TreError {
    pub fn new(
        code: TreCode,
        what: impl Into<String>,
        why: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            code,
            status: code.default_status(),
            what: what.into(),
            why: why.into(),
            fix: fix.into(),
            location: None,
            request_id: None,
            field_errors: BTreeMap::new(),
        }
    }

    /// Creates a `TreError` pre-populated with default `(why, fix)` documentation for `code`.
    pub fn from_code(code: TreCode, what: impl Into<String>) -> Self {
        let (why, fix) = code.docs();
        Self::new(code, what, why, fix)
    }

    pub fn with_location(mut self, loc: impl Into<String>) -> Self {
        self.location = Some(loc.into());
        self
    }

    pub fn with_request_id(mut self, id: impl Into<String>) -> Self {
        self.request_id = Some(id.into());
        self
    }

    pub fn with_field_error(
        mut self,
        field: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        self.field_errors.insert(field.into(), message.into());
        self
    }

    /// Formats the diagnostic for CLI/compiler/agent output.
    pub fn explain(&self) -> String {
        let mut out = format!("[{}] {}: {}", self.code, self.code.title(), self.what);
        if let Some(loc) = &self.location {
            out.push_str(&format!("\n  at: {loc}"));
        }
        out.push_str(&format!("\n  why: {}\n  fix: {}", self.why, self.fix));
        out
    }

    /// Serializes as an RFC 9457 `application/problem+json` object.
    pub fn to_problem_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("type".into(), serde_json::json!(format!("https://tre.giong.run/errors/{}", self.code)));
        map.insert("status".into(), serde_json::json!(self.status));
        map.insert("code".into(), serde_json::json!(self.code.as_str()));
        map.insert("title".into(), serde_json::json!(self.code.title()));
        map.insert("detail".into(), serde_json::json!(self.what));
        map.insert("fix".into(), serde_json::json!(self.fix));
        if let Some(loc) = &self.location {
            map.insert("location".into(), serde_json::json!(loc));
        }
        if let Some(req_id) = &self.request_id {
            map.insert("request_id".into(), serde_json::json!(req_id));
        }
        if !self.field_errors.is_empty() {
            map.insert("field_errors".into(), serde_json::json!(self.field_errors));
        }
        serde_json::Value::Object(map)
    }
}

impl fmt::Display for TreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.explain())
    }
}

impl std::error::Error for TreError {}
