//! # tre-router
//!
//! Per-worker lock-free routing, Markov `modulepreload` predictor, CSRF-guarded
//! progressive `<Form>` actions, RFC 9457 error responses, and `/_tre/*` QRL asset
//! serving built directly on [`giong_web::Router`] and [`tre_ssr`].

mod app;
mod cache;
pub mod csrf;
pub mod media;
pub mod middleware;
pub mod otel;
pub mod predictor;
mod region;
pub mod telemetry;
pub mod transport;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;

use giong_http::Response;
pub use giong_postgres as postgres;
pub use giong_tls as tls;
use giong_web::{Error as GiongWebError, Req, Router};
use tre_core::{TreCode, TreError, TreManifest};
use tre_ssr::{render_streaming_response, SsrPageSpec};

pub use app::{route_form_action, route_page, FormFields};
pub use cache::{CacheResource, CachedRegion, PublicRegionCache, PublicRegionInvalidations};
pub use csrf::{header_str, parse_action_fields, verify_same_origin, wants_html};
pub use predictor::EarlyHintPredictor;
pub use region::{route_region_action, Region, RegionAction, RegionProjection, RegionRemoval};
pub use telemetry::{
    BrowserTelemetrySnapshot, RouteMetricsSnapshot, SsrProfileSample, TreTelemetryHub,
};

/// Per-worker Tre application state (`!Send`, lock-free on the Gióng worker).
pub struct TreContext<U = ()> {
    pub manifest: Rc<TreManifest>,
    pub assets: Rc<BTreeMap<String, Vec<u8>>>,
    pub predictor: Rc<RefCell<EarlyHintPredictor>>,
    pub telemetry: TreTelemetryHub,
    pub user: U,
}

impl<U> TreContext<U> {
    pub fn new(
        manifest: TreManifest,
        assets: BTreeMap<String, Vec<u8>>,
        telemetry: TreTelemetryHub,
        user: U,
    ) -> Self {
        let predictor = Rc::new(RefCell::new(EarlyHintPredictor::from_manifest(&manifest)));
        telemetry.set_manifest(manifest.clone());
        Self {
            manifest: Rc::new(manifest),
            assets: Rc::new(assets),
            predictor,
            telemetry,
            user,
        }
    }

    /// Computes preload hints for `route`, optionally learning from `x-tre-from` header.
    pub fn preload_hints_for<S>(&self, req: &Req<S>, route: &str, limit: usize) -> Vec<String> {
        let from_route = header_str(req, "x-tre-from").map(str::to_string);
        let mut pred = self.predictor.borrow_mut();
        if let Some(prev) = from_route {
            pred.observe_transition(&prev, route);
        }
        let hints = pred.predict_chunks(route, limit);
        self.telemetry.record_preload_hints(route, hints.len() as u64);
        hints
    }

    /// Streams an SSR page while automatically recording route telemetry & preload hints.
    pub fn stream_page(&self, route: &str, spec: SsrPageSpec, loader_us: u64, total_us: u64) -> Response {
        self.telemetry.record_ssr(
            route,
            SsrProfileSample {
                loader_us,
                total_us,
                ..Default::default()
            },
            false,
        );
        render_streaming_response(spec)
    }

    /// Records SSR timing breakdown for a route request.
    pub fn record_ssr(&self, route: &str, sample: SsrProfileSample, is_error: bool) {
        self.telemetry.record_ssr(route, sample, is_error);
    }
}

/// Converts a [`TreError`] into a `giong_http::Response` carrying RFC 9457 `application/problem+json`.
pub fn tre_error_response(err: &TreError) -> Response {
    let body = err.to_problem_json().to_string();
    Response::new(err.status)
        .header("content-type", "application/problem+json; charset=utf-8")
        .header("cache-control", "no-store")
        .body(body)
}

/// Converts a [`TreError`] into a [`giong_web::Error`] preserving status and `TRE-Qxxxx` code.
pub fn into_giong_error(err: TreError) -> GiongWebError {
    GiongWebError::new(err.status, err.code.as_str(), err.explain())
}

/// Registers built-in Tre QRL & kernel asset routes (`/_tre/{*path}`) and dev telemetry endpoint
/// (`POST /_tre/dev-telemetry`) onto a [`giong_web::Router`].
pub fn mount_tre_assets<U: 'static>(router: Router<TreContext<U>>) -> Router<TreContext<U>> {
    router
        .post("/_tre/dev-telemetry", ingest_dev_telemetry::<U>)
        .get("/_tre/{*path}", serve_tre_asset::<U>)
}

async fn ingest_dev_telemetry<U>(req: Req<TreContext<U>>) -> Result<Response, GiongWebError> {
    let snap: BrowserTelemetrySnapshot = req.json()?;
    req.state().telemetry.record_browser_inspect(snap);
    Ok(Response::new(204))
}

async fn serve_tre_asset<U>(req: Req<TreContext<U>>) -> Result<Response, GiongWebError> {
    let start = Instant::now();
    let rel: String = req.param("path")?;
    let key = format!("/_tre/{rel}");
    let Some(bytes) = req.state().assets.get(&key) else {
        let err = TreError::from_code(
            TreCode::Q0301,
            format!("QRL asset `{key}` not found in bundle"),
        );
        req.state().telemetry.record_ssr(
            "/_tre/{*path}",
            SsrProfileSample {
                total_us: start.elapsed().as_micros() as u64,
                ..Default::default()
            },
            true,
        );
        return Ok(tre_error_response(&err));
    };

    let content_type = if key.ends_with(".wasm") {
        "application/wasm"
    } else if key.ends_with(".css") {
        "text/css; charset=utf-8"
    } else {
        "application/javascript; charset=utf-8"
    };

    req.state().telemetry.record_ssr(
        "/_tre/{*path}",
        SsrProfileSample {
            total_us: start.elapsed().as_micros() as u64,
            ..Default::default()
        },
        false,
    );

    Ok(Response::new(200)
        .header("content-type", content_type)
        .header("cache-control", "no-cache")
        .body(bytes.clone()))
}
