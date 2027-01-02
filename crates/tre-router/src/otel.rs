//! Opt-in OpenTelemetry / W3C Trace Context (`traceparent`) propagation.
//! Zero overhead when `TRE_OTEL_ENDPOINT` is unset.

use std::time::{SystemTime, UNIX_EPOCH};

/// Parsed W3C `traceparent` header (`00-<32-hex trace_id>-<16-hex span_id>-<2-hex flags>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceContext {
    pub trace_id: String,
    pub parent_span_id: String,
    pub flags: String,
}

impl TraceContext {
    /// Parses a W3C `traceparent` header if valid.
    pub fn parse(header: &str) -> Option<Self> {
        let parts: Vec<&str> = header.trim().split('-').collect();
        if parts.len() != 4 || parts[0] != "00" {
            return None;
        }
        let (trace_id, parent_span_id, flags) = (parts[1], parts[2], parts[3]);
        if trace_id.len() != 32
            || parent_span_id.len() != 16
            || flags.len() != 2
            || !trace_id.bytes().all(|b| b.is_ascii_hexdigit())
            || !parent_span_id.bytes().all(|b| b.is_ascii_hexdigit())
            || !flags.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        if trace_id.bytes().all(|b| b == b'0') || parent_span_id.bytes().all(|b| b == b'0') {
            return None;
        }
        Some(Self {
            trace_id: trace_id.to_ascii_lowercase(),
            parent_span_id: parent_span_id.to_ascii_lowercase(),
            flags: flags.to_ascii_lowercase(),
        })
    }

    /// Formats a child `traceparent` header for downstream Postgres/gRPC/HTTP calls.
    pub fn child_header(&self, child_span_id: &str) -> String {
        format!("00-{}-{}-{}", self.trace_id, child_span_id, self.flags)
    }
}

/// Returns the configured OTLP endpoint if `TRE_OTEL_ENDPOINT` is set and non-empty.
pub fn otel_endpoint() -> Option<String> {
    std::env::var("TRE_OTEL_ENDPOINT")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// Lightweight structured span record for `HTTP -> Route -> Loader -> Postgres/gRPC`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceSpan {
    pub trace_id: String,
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub name: String,
    pub start_unix_ns: u128,
    pub duration_us: u64,
    pub status_code: u16,
}

impl TraceSpan {
    pub fn now_unix_ns() -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    }

    pub fn to_otlp_json_line(&self) -> String {
        let parent = self
            .parent_span_id
            .as_deref()
            .map(|p| format!("\"{p}\""))
            .unwrap_or_else(|| "null".to_owned());
        format!(
            "{{\"traceId\":\"{}\",\"spanId\":\"{}\",\"parentSpanId\":{},\"name\":\"{}\",\"startTimeUnixNano\":{},\"durationUs\":{},\"httpStatus\":{}}}",
            self.trace_id,
            self.span_id,
            parent,
            self.name,
            self.start_unix_ns,
            self.duration_us,
            self.status_code,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_w3c_traceparent_and_rejects_malformed() {
        let valid = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        let ctx = TraceContext::parse(valid).expect("valid traceparent");
        assert_eq!(ctx.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(ctx.parent_span_id, "00f067aa0ba902b7");
        assert_eq!(
            ctx.child_header("1111222233334444"),
            "00-4bf92f3577b34da6a3ce929d0e0e4736-1111222233334444-01"
        );

        assert!(TraceContext::parse("00-00000000000000000000000000000000-00f067aa0ba902b7-01").is_none());
        assert!(TraceContext::parse("invalid-header").is_none());
    }

    #[test]
    fn formats_otlp_json_span_line() {
        let span = TraceSpan {
            trace_id: "4bf92f3577b34da6a3ce929d0e0e4736".to_owned(),
            span_id: "1111222233334444".to_owned(),
            parent_span_id: Some("00f067aa0ba902b7".to_owned()),
            name: "GET /notes/{id}".to_owned(),
            start_unix_ns: 1_700_000_000_000_000_000,
            duration_us: 840,
            status_code: 200,
        };
        let line = span.to_otlp_json_line();
        assert!(line.contains("\"traceId\":\"4bf92f3577b34da6a3ce929d0e0e4736\""));
        assert!(line.contains("\"durationUs\":840"));
        assert!(line.contains("\"httpStatus\":200"));
    }
}
