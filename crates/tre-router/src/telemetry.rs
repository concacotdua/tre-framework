use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tre_core::TreManifest;

/// Phase timing breakdown (microseconds) for a single SSR/route execution.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SsrProfileSample {
    pub match_us: u64,
    pub preload_us: u64,
    pub loader_us: u64,
    pub shell_us: u64,
    pub total_us: u64,
}

/// Aggregated per-route runtime metrics exposed to `tre-mcp`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RouteMetricsSnapshot {
    pub pattern: String,
    pub requests: u64,
    pub errors: u64,
    pub total_us: u64,
    pub max_us: u64,
    pub avg_us: u64,
    pub preload_hints_emitted: u64,
    pub last_ssr: SsrProfileSample,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTelemetrySnapshot {
    pub url: String,
    pub containers_total: usize,
    pub containers_resumed: usize,
    #[serde(default)]
    pub loaded_qrls: Vec<String>,
    pub total_snapshot_bytes: usize,
    pub initial_js_bytes: usize,
    pub hydration_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Default)]
struct InnerTelemetry {
    manifest: Option<TreManifest>,
    routes: BTreeMap<String, RouteMetricsSnapshot>,
    browser: Option<BrowserTelemetrySnapshot>,
}

/// Thread-safe telemetry hub shared between Gióng workers and `tre-mcp`.
#[derive(Clone, Default)]
pub struct TreTelemetryHub {
    inner: Arc<Mutex<InnerTelemetry>>,
}

impl TreTelemetryHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_manifest(&self, manifest: TreManifest) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for pattern in manifest.routes.keys() {
            g.routes
                .entry(pattern.clone())
                .or_insert_with(|| RouteMetricsSnapshot {
                    pattern: pattern.clone(),
                    ..Default::default()
                });
        }
        g.manifest = Some(manifest);
    }

    pub fn manifest(&self) -> Option<TreManifest> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.manifest.clone()
    }

    pub fn record_preload_hints(&self, route: &str, count: u64) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = g
            .routes
            .entry(route.to_string())
            .or_insert_with(|| RouteMetricsSnapshot {
                pattern: route.to_string(),
                ..Default::default()
            });
        entry.preload_hints_emitted += count;
    }

    pub fn record_ssr(&self, route: &str, sample: SsrProfileSample, is_error: bool) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = g
            .routes
            .entry(route.to_string())
            .or_insert_with(|| RouteMetricsSnapshot {
                pattern: route.to_string(),
                ..Default::default()
            });
        entry.requests += 1;
        if is_error {
            entry.errors += 1;
        }
        entry.total_us += sample.total_us;
        if sample.total_us > entry.max_us {
            entry.max_us = sample.total_us;
        }
        entry.avg_us = entry.total_us / entry.requests.max(1);
        entry.last_ssr = sample;
    }

    pub fn route_snapshots(&self) -> Vec<RouteMetricsSnapshot> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.routes.values().cloned().collect()
    }

    pub fn record_browser_inspect(&self, snap: BrowserTelemetrySnapshot) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.browser = Some(snap);
    }

    pub fn browser_inspect(&self) -> Option<BrowserTelemetrySnapshot> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.browser.clone()
    }
}
