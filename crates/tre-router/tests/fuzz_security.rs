//! Deterministic adversarial fuzzing suite for Tre Framework minor-release gate.
//! Exercises 10,000+ randomized & hostile inputs against:
//! - Media mount confinement, segment matchers, allowlists & HTTP Range parsing
//! - W3C traceparent parsing
//! - CORS & RateLimiter edge cases
//! - Hybrid Client Island attribute XSS escaping

use std::fs;
use std::time::{Duration, Instant};

use tre_core::island::{render_island_host, ClientHydrationMode, ClientIslandMeta};
use tre_router::media::{parse_byte_range, serve_mounted_file, MediaMountConfig};
use tre_router::middleware::{CorsPolicy, RateLimiter};
use tre_router::otel::TraceContext;

/// Simple deterministic xorshift64 PRNG so fuzz runs are 100% reproducible in CI.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn ascii_bytes(&mut self, max_len: usize) -> String {
        let len = (self.next() as usize) % (max_len + 1);
        let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789/.-_\\:\0<>\"'&%$#@!*? \t\r\n";
        (0..len)
            .map(|_| alphabet[(self.next() as usize) % alphabet.len()] as char)
            .collect()
    }
}

#[test]
fn fuzz_media_mounts_and_byte_ranges_3000_cases() {
    let base = std::env::temp_dir().join(format!("tre-fuzz-media-{}", std::process::id()));
    let root = base.join("runs");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&root).unwrap();

    let mount = MediaMountConfig {
        prefix: "/media/runs".to_owned(),
        root: root.clone(),
        segments: Some("{hex32}/{version}".to_owned()),
        allow: vec!["cut.mp4".to_owned()],
        cache_control: "private, max-age=60".to_owned(),
    };

    let mut rng = Rng(0xDEAD_BEEF_CAFE_BABE);
    let hostile_paths = [
        "../etc/passwd",
        "..\\..\\windows\\win.ini",
        "0123456789abcdef0123456789abcdef/v1/plan.json",
        "0123456789abcdef0123456789abcdef/v1/",
        "0123456789abcdef0123456789abcdef/v1/cut.mp4\0.txt",
        "/etc/passwd",
        "",
        "/////",
    ];
    for p in hostile_paths {
        let res = serve_mounted_file(&mount, p, "GET", None, None);
        assert!(
            matches!(res.status(), 400 | 403 | 404),
            "hostile path `{p:?}` returned unexpected status {}",
            res.status()
        );
    }

    for _ in 0..3_000 {
        let rel = rng.ascii_bytes(96);
        let range = rng.ascii_bytes(48);
        let _ = parse_byte_range(&range, (rng.next() % 10_000) as u64);
        let res = serve_mounted_file(&mount, &rel, "GET", Some(&range), None);
        assert!(
            matches!(res.status(), 400 | 403 | 404 | 416),
            "fuzzed path `{rel:?}` returned unexpected status {}",
            res.status()
        );
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn fuzz_traceparent_and_cors_and_ratelimiter_5000_cases() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF0);
    let cors = CorsPolicy::new(vec!["https://trusted.example".to_owned()]);
    let mut rl = RateLimiter::new(50, Duration::from_secs(60));
    let t0 = Instant::now();

    for i in 0..5_000 {
        let s = rng.ascii_bytes(80);
        // Must never panic on arbitrary input
        let _ = TraceContext::parse(&s);
        if s != "https://trusted.example" {
            assert!(!cors.is_origin_allowed(&s));
            assert_eq!(cors.preflight(Some(&s)).status(), 403);
        }
        let key = format!("ip:{}", i % 20);
        let _ = rl.check(&key, t0 + Duration::from_millis((i as u64) * 5));
    }
}

#[test]
fn fuzz_client_island_xss_escaping_2000_cases() {
    let mut rng = Rng(0xFEED_FACE_CAFE_0001);
    for _ in 0..2_000 {
        let hostile = format!("\"><script>alert(1)</script>{}", rng.ascii_bytes(40));
        let meta = ClientIslandMeta {
            id: hostile.clone(),
            module: hostile.clone(),
            mode: ClientHydrationMode::Visible,
            props_json: Some(hostile),
        };
        let html = render_island_host(&meta, "<span>safe</span>");
        assert!(
            !html.contains("<script>"),
            "unescaped <script> leaked into island host attributes: {html}"
        );
    }
}
