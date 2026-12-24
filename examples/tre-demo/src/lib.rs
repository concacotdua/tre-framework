use std::time::{Duration, Instant};

use giong_web::middleware::{RequestId, Timeout};
use giong_web::{App, Error as GiongWebError, Req, Response, Router};
use tre_bundler::{bundle_routes, BundleArtifact, BundleOptions, CompiledRouteModule};
use tre_compiler::compile_module;
use tre_core::{ContainerId, QrlId, QrlRef, Snapshot, SnapshotValue, TreCode, TreError};
use tre_live::{LiveBroker, LiveHub};
use tre_router::{
    mount_tre_assets, parse_action_fields, tre_error_response, verify_same_origin, wants_html,
    TreContext, TreTelemetryHub,
};
use tre_ssr::{HtmlWriter, SsrPageSpec, SuspenseResult};

/// Per-worker demo state (`!Send`).
pub struct DemoWorkerState {
    pub live: LiveBroker,
    pub live_hub: LiveHub,
}

/// Compiles the demo `.tsx` route via `tre-compiler` + `tre-bundler`.
pub fn compile_demo_bundle() -> BundleArtifact {
    let index_tsx = r#"
import { component$, useSignal, useLiveSignal$, routeAction$ } from '@tre/city';

export const useAddNote = routeAction$(async () => ({ ok: true }));

export const DemoHome = component$(() => {
  const count = useSignal(0);
  const price = useLiveSignal$('ticker:tre');
  return (
    <main>
      <button onClick$={() => { count.value++; }}>{count.value}</button>
      <span>{price.value}</span>
    </main>
  );
});
"#;
    let compiled = compile_module("src/routes/index.tsx", index_tsx).expect("demo tsx compiles");
    bundle_routes(
        &[CompiledRouteModule {
            route_pattern: "/".into(),
            output: compiled,
        }],
        BundleOptions::default(),
    )
}

/// Builds a per-worker `giong_web::App` combining Tre SSR streaming, QRL assets,
/// progressive `<Form>` actions, and Live Signal SSE streams.
pub fn build_worker_app(
    bundle: &BundleArtifact,
    telemetry: TreTelemetryHub,
    live_hub: LiveHub,
) -> App<TreContext<DemoWorkerState>> {
    let rx = live_hub.register_worker(32);
    let broker = LiveBroker::new(live_hub.clone());
    broker.register_topic("ticker:tre", SnapshotValue::I64(100));
    broker.spawn_hub_pump(rx);

    let ctx = TreContext::new(
        bundle.manifest.clone(),
        bundle.assets.clone(),
        telemetry,
        DemoWorkerState {
            live: broker,
            live_hub,
        },
    );

    mount_tre_assets(Router::new())
        .get("/", home_ssr)
        .post("/actions/note", post_note)
        .get("/_tre/live", live_sse)
        .layer(RequestId::new())
        .layer(Timeout::new(Duration::from_secs(10)))
        .build(ctx)
}

async fn home_ssr(req: Req<TreContext<DemoWorkerState>>) -> Result<Response, GiongWebError> {
    let start = Instant::now();
    let preload_links = req.state().preload_hints_for(&req, "/", 4);
    let preload_strs: Vec<&str> = preload_links.iter().map(String::as_str).collect();

    let click_qrl_id = req
        .state()
        .manifest
        .chunks
        .values()
        .find(|c| c.symbol.contains("_onClick$"))
        .map(|c| QrlId::parse(&c.id).expect("valid id"))
        .unwrap_or_else(|| QrlId::from_symbol("src/routes/index.tsx", "onClick$_1"));

    let qref = QrlRef::new(click_qrl_id, "/_tre/chunk.js", "onClick$_1", vec![0]);

    let cid = ContainerId::new("demo-root");
    let mut prefix = HtmlWriter::new();
    prefix.doctype_head(
        "Tre Framework Demo",
        &preload_strs,
        r#"<script type="module">import {bootLive} from '/_tre/enhance.js'; bootLive(document);</script>"#,
    );
    prefix.begin_container(&cid);
    prefix.push_raw("<h1>Tre Framework on Gióng</h1><button");
    prefix.event_attr("click", &qref);
    prefix.push_raw(">Count: ");
    prefix.signal_text(0, "0");
    prefix.push_raw("</button><div>Live: ");
    prefix.live_signal_text("ticker:tre", "100");
    prefix.push_raw("</div><form method=\"POST\" action=\"/actions/note\"><input name=\"note\" /><button type=\"submit\">Save</button></form>");
    prefix.suspense_placeholder(1, "Loading async feed...");

    let mut snap = Snapshot::new();
    snap.insert(0, SnapshotValue::I64(0));
    let _ = prefix.snapshot_script(&cid, &snap);
    prefix.end_container();

    let feed_task = Box::pin(async {
        giong::time::sleep(Duration::from_millis(10)).await;
        SuspenseResult {
            slot_id: 1,
            html: "<section id=\"feed\">Async Feed Loaded on Gióng Worker</section>".into(),
            delta: None,
        }
    });

    let mut suffix = HtmlWriter::new();
    suffix.end_document(Some("/_tre/kernel.js"));

    let total_us = start.elapsed().as_micros() as u64;
    Ok(req.state().stream_page(
        "/",
        SsrPageSpec {
            shell_prefix: prefix.into_bytes(),
            shell_suffix: suffix.into_bytes(),
            preload_links,
            suspense_tasks: vec![feed_task],
            heartbeat: Some(Duration::from_secs(15)),
        },
        0,
        total_us.max(1),
    ))
}

async fn post_note(req: Req<TreContext<DemoWorkerState>>) -> Result<Response, GiongWebError> {
    if let Err(err) = verify_same_origin(&req) {
        return Ok(tre_error_response(&err));
    }
    let fields = match parse_action_fields(&req) {
        Ok(f) => f,
        Err(err) => return Ok(tre_error_response(&err)),
    };
    let note = fields.get("note").cloned().unwrap_or_default();
    if note.trim().is_empty() {
        let err = TreError::from_code(TreCode::Q0302, "note cannot be empty")
            .with_field_error("note", "please enter a note");
        return Ok(tre_error_response(&err));
    }
    req.state()
        .user
        .live_hub
        .broadcast("ticker:tre", SnapshotValue::String(note.clone()));

    if wants_html(&req) {
        Ok(Response::new(303).header("location", "/"))
    } else {
        Ok(Response::new(200)
            .header("content-type", "application/json")
            .body(serde_json::json!({ "ok": true, "note": note }).to_string()))
    }
}

async fn live_sse(req: Req<TreContext<DemoWorkerState>>) -> Result<Response, GiongWebError> {
    let topics = req.query_param::<String>("topics")?.or(req.query_param::<String>("topic")?)
        .unwrap_or_else(|| "ticker:tre".to_string());
    let topics: Vec<_> = topics.split(',').map(str::to_owned).collect();
    match req.state().user.live.subscribe_sse_from(&topics, req.header_str("last-event-id")) {
        Ok(resp) => Ok(resp),
        Err(err) => Ok(tre_error_response(&err)),
    }
}
