//! Full Gióng Stack transport configuration for HTTP/3 (`giong-quic`) and
//! internal BFF gRPC (`giong-grpc`).

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

#[cfg(feature = "grpc")]
pub use giong_grpc as grpc;
#[cfg(feature = "http3")]
pub use giong_quic as quic;

/// Configuration for advertising and serving HTTP/3 over `giong-quic`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Http3Config {
    pub listen_addr: SocketAddr,
    pub alt_svc_port: u16,
    pub max_age_secs: u32,
}

impl Http3Config {
    pub fn from_env() -> io::Result<Option<Self>> {
        let Ok(raw) = std::env::var("TRE_HTTP3_ADDR") else {
            return Ok(None);
        };
        let listen_addr: SocketAddr = raw.parse().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid TRE_HTTP3_ADDR socket address")
        })?;
        let alt_svc_port = std::env::var("TRE_HTTP3_ALT_SVC_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or_else(|| listen_addr.port());
        Ok(Some(Self {
            listen_addr,
            alt_svc_port,
            max_age_secs: 86_400,
        }))
    }

    /// Returns the RFC 7838 `Alt-Svc` header value advertising HTTP/3.
    pub fn alt_svc_header(&self) -> String {
        format!("h3=\":{}\"; ma={}", self.alt_svc_port, self.max_age_secs)
    }
}

/// Configuration for the built-in `ctx.grpc` BFF client over `giong-grpc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrpcConfig {
    pub endpoint: String,
    pub timeout: Duration,
}

impl GrpcConfig {
    pub fn from_env() -> io::Result<Option<Self>> {
        let Ok(endpoint) = std::env::var("TRE_GRPC_ENDPOINT") else {
            return Ok(None);
        };
        if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "TRE_GRPC_ENDPOINT must start with http:// or https://",
            ));
        }
        let timeout_ms = std::env::var("TRE_GRPC_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|ms| (50..=60_000).contains(ms))
            .unwrap_or(3_000);
        Ok(Some(Self {
            endpoint,
            timeout: Duration::from_millis(timeout_ms),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http3_alt_svc_formats_rfc7838_header() {
        let cfg = Http3Config {
            listen_addr: "0.0.0.0:8443".parse().unwrap(),
            alt_svc_port: 443,
            max_age_secs: 86_400,
        };
        assert_eq!(cfg.alt_svc_header(), "h3=\":443\"; ma=86400");
    }
}
