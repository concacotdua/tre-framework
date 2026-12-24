use std::time::Duration;

use giong::net::TcpListener;
use giong_web::Server;
use tre_demo::{build_worker_app, compile_demo_bundle};
use tre_live::LiveHub;
use tre_mcp::TreMcpConfig;
use tre_router::TreTelemetryHub;

fn main() -> std::io::Result<()> {
    let bundle = compile_demo_bundle();
    let telemetry = TreTelemetryHub::new();
    let live_hub = LiveHub::new();

    let rt = giong::Builder::new()
        .shutdown_on_signals(true)
        .shutdown_grace(Duration::from_secs(5))
        .build()?;

    let _mcp = TreMcpConfig::tcp("127.0.0.1:7777", telemetry.clone(), live_hub.clone())
        .allow_unauthenticated()
        .runtime(rt.handle())
        .start()
        .expect("start tre-mcp");

    eprintln!("tre-demo listening on http://127.0.0.1:8080 (mcp at http://127.0.0.1:7777/mcp)");

    rt.run(move |_worker| {
        let bundle = bundle.clone();
        let telemetry = telemetry.clone();
        let live_hub = live_hub.clone();
        async move {
            let app = build_worker_app(&bundle, telemetry, live_hub);
            let listener = TcpListener::bind("127.0.0.1:8080").expect("bind 8080");
            Server::new().serve(listener, app).await;
        }
    })
}
