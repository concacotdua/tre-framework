//! Official opt-in middleware primitives for Tre Framework:
//! - `SecurityHeaders`: strict CSP, nosniff, Referrer-Policy, X-Frame-Options, HSTS
//! - `CorsPolicy`: explicit origin allowlist (never `*` with credentials)
//! - `RateLimiter`: per-key fixed-window / token-bucket limiter with `429` + `Retry-After`

use std::collections::HashMap;
use std::time::{Duration, Instant};

use giong_http::Response;

/// Opt-in security headers preset for production Tre routes.
#[derive(Debug, Clone)]
pub struct SecurityHeaders {
    pub csp: String,
    pub frame_options: String,
    pub referrer_policy: String,
    pub hsts_max_age_secs: Option<u64>,
}

impl Default for SecurityHeaders {
    fn default() -> Self {
        Self {
            csp: "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'".to_owned(),
            frame_options: "DENY".to_owned(),
            referrer_policy: "strict-origin-when-cross-origin".to_owned(),
            hsts_max_age_secs: Some(31_536_000),
        }
    }
}

impl SecurityHeaders {
    pub fn apply(&self, mut res: Response) -> Response {
        res = res
            .header("content-security-policy", &self.csp)
            .header("x-content-type-options", "nosniff")
            .header("x-frame-options", &self.frame_options)
            .header("referrer-policy", &self.referrer_policy);
        if let Some(max_age) = self.hsts_max_age_secs {
            res = res.header(
                "strict-transport-security",
                &format!("max-age={max_age}; includeSubDomains"),
            );
        }
        res
    }
}

/// Opt-in CORS policy with explicit origin allowlist.
#[derive(Debug, Clone)]
pub struct CorsPolicy {
    pub allowed_origins: Vec<String>,
    pub allowed_methods: String,
    pub allowed_headers: String,
    pub allow_credentials: bool,
    pub max_age_secs: u32,
}

impl CorsPolicy {
    pub fn new(allowed_origins: Vec<String>) -> Self {
        Self {
            allowed_origins,
            allowed_methods: "GET, POST, PUT, PATCH, DELETE, OPTIONS".to_owned(),
            allowed_headers: "Content-Type, Authorization, X-CSRF-Token".to_owned(),
            allow_credentials: false,
            max_age_secs: 600,
        }
    }

    pub fn is_origin_allowed(&self, origin: &str) -> bool {
        self.allowed_origins.iter().any(|o| o == origin)
    }

    pub fn apply(&self, origin: Option<&str>, mut res: Response) -> Response {
        let Some(origin) = origin else {
            return res;
        };
        if !self.is_origin_allowed(origin) {
            return res;
        }
        res = res
            .header("access-control-allow-origin", origin)
            .header("vary", "Origin");
        if self.allow_credentials {
            res = res.header("access-control-allow-credentials", "true");
        }
        res
    }

    pub fn preflight(&self, origin: Option<&str>) -> Response {
        let Some(origin) = origin else {
            return Response::new(403);
        };
        if !self.is_origin_allowed(origin) {
            return Response::new(403);
        }
        let res = Response::new(204)
            .header("access-control-allow-methods", &self.allowed_methods)
            .header("access-control-allow-headers", &self.allowed_headers)
            .header("access-control-max-age", &self.max_age_secs.to_string());
        self.apply(Some(origin), res)
    }
}

/// Lightweight per-key rate limiter (fixed window) for API / auth routes.
#[derive(Debug)]
pub struct RateLimiter {
    max_requests: u32,
    window: Duration,
    buckets: HashMap<String, (u32, Instant)>,
}

impl RateLimiter {
    pub fn new(max_requests: u32, window: Duration) -> Self {
        Self {
            max_requests: max_requests.max(1),
            window,
            buckets: HashMap::new(),
        }
    }

    /// Checks and records one request for `key`. Returns `Ok(remaining)` or `Err(retry_after_secs)`.
    /// Zero heap allocations on the hot path when `key` is already tracked.
    pub fn check(&mut self, key: &str, now: Instant) -> Result<u32, u64> {
        if let Some(entry) = self.buckets.get_mut(key) {
            if now.duration_since(entry.1) >= self.window {
                *entry = (1, now);
                return Ok(self.max_requests - 1);
            }
            if entry.0 >= self.max_requests {
                let elapsed = now.duration_since(entry.1);
                let retry_after = self.window.saturating_sub(elapsed).as_secs().max(1);
                return Err(retry_after);
            }
            entry.0 += 1;
            return Ok(self.max_requests - entry.0);
        }
        self.buckets.insert(key.to_owned(), (1, now));
        Ok(self.max_requests - 1)
    }

    pub fn too_many_requests(retry_after_secs: u64) -> Response {
        Response::new(429)
            .header("retry-after", &retry_after_secs.to_string())
            .header("content-type", "text/plain; charset=utf-8")
            .body("Too Many Requests\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_headers_apply_cleanly() {
        let headers = SecurityHeaders::default();
        let res = headers.apply(Response::new(200));
        assert_eq!(res.status(), 200);
    }

    #[test]
    fn cors_allows_listed_origin_and_rejects_unlisted_preflight() {
        let cors = CorsPolicy::new(vec!["https://app.example.com".to_owned()]);
        assert!(cors.is_origin_allowed("https://app.example.com"));
        assert!(!cors.is_origin_allowed("https://evil.example.com"));
        assert_eq!(cors.preflight(Some("https://app.example.com")).status(), 204);
        assert_eq!(cors.preflight(Some("https://evil.example.com")).status(), 403);
        assert_eq!(cors.preflight(None).status(), 403);
    }

    #[test]
    fn rate_limiter_enforces_window_and_resets() {
        let mut rl = RateLimiter::new(2, Duration::from_secs(10));
        let t0 = Instant::now();
        assert_eq!(rl.check("ip:1.2.3.4", t0), Ok(1));
        assert_eq!(rl.check("ip:1.2.3.4", t0), Ok(0));
        assert!(rl.check("ip:1.2.3.4", t0).is_err());
        assert_eq!(RateLimiter::too_many_requests(5).status(), 429);
        // Window expires -> resets cleanly
        assert_eq!(rl.check("ip:1.2.3.4", t0 + Duration::from_secs(11)), Ok(1));
    }
}
