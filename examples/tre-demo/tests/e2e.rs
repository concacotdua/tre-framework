use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use giong::net::TcpListener;
use giong_http::client::Client;
use giong_web::Server;
use serde_json::{json, Value};
use tre_demo::{build_worker_app, compile_demo_bundle};
use tre_live::LiveHub;
use tre_mcp::TreMcpConfig;
use tre_router::TreTelemetryHub;

#[test]
fn end_to_end_multiworker_giong_ssr_assets_form_and_mcp() {
    let bundle = compile_demo_bundle();
    let qrl_chunk_path = bundle.assets.keys().next().unwrap().clone();
    let telemetry = TreTelemetryHub::new();
    let live_hub = LiveHub::new();

    let rt = giong::Builder::new().workers(2).build().expect("rt");
    let rt_handle = rt.handle();

    let mcp = TreMcpConfig::tcp("127.0.0.1:0", telemetry.clone(), live_hub.clone())
        .token("tre-e2e-token-123456")
        .runtime(rt_handle.clone())
        .start()
        .expect("mcp start");
    let mcp_url = mcp.url();

    let (port_tx, port_rx) = mpsc::channel::<u16>();
    let srv_thread = thread::spawn(move || {
        let _ = rt.run(move |worker| {
            let bundle = bundle.clone();
            let telemetry = telemetry.clone();
            let live_hub = live_hub.clone();
            let port_tx = port_tx.clone();
            async move {
                let app = build_worker_app(&bundle, telemetry, live_hub);
                let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
                if worker == 0 {
                    let _ = port_tx.send(listener.local_addr().unwrap().port());
                }
                Server::new().serve(listener, app).await;
            }
        });
    });

    let app_port = port_rx.recv_timeout(Duration::from_secs(5)).expect("port");
    let base_url = format!("http://127.0.0.1:{app_port}");

    giong::block_on(async move {
        let client = Client::new();

        // 1. Streaming SSR `/` includes preload Link header, resumable container, binary snapshot & async Suspense chunk
        let ssr = client.get(&format!("{base_url}/")).send().await.expect("ssr");
        assert_eq!(ssr.status(), 200);
        assert!(ssr.header("link").unwrap().contains("rel=modulepreload"));
        let html = ssr.text().unwrap().to_string();
        assert!(html.contains("tre:container=\"demo-root\""));
        assert!(html.contains("<script type=\"tre/bin\" tre:c=\"demo-root\">"));
        assert!(html.contains("Async Feed Loaded on Gióng Worker"));
        assert!(html.contains("__tre_swap(1)"));

        // 2. Fetch compiled QRL JS chunk & Oxc-transpiled /_tre/kernel.js
        let chunk = client
            .get(&format!("{base_url}{qrl_chunk_path}"))
            .send()
            .await
            .expect("chunk");
        assert_eq!(chunk.status(), 200);
        assert!(chunk.text().unwrap().contains("useLexicalScope"));

        let kernel = client
            .get(&format!("{base_url}/_tre/kernel.js"))
            .send()
            .await
            .expect("kernel.js");
        assert_eq!(kernel.status(), 200);
        assert!(kernel.text().unwrap().contains("bootResumableKernel"));

        // 2b. Simulate @tre/dev-bridge posting browser telemetry to /_tre/dev-telemetry
        let dev_tel = client
            .post(&format!("{base_url}/_tre/dev-telemetry"))
            .header("content-type", "application/json")
            .body(r#"{"url":"/","containersTotal":1,"containersResumed":0,"loadedQrls":[],"totalSnapshotBytes":24,"initialJsBytes":0,"hydrationMs":0,"updatedAtMs":1795000000000}"#)
            .send()
            .await
            .expect("dev-telemetry");
        assert_eq!(dev_tel.status(), 204);

        // 3. Submit action JSON & verify LiveHub update + RFC 9457 error on empty note
        let ok_action = client
            .post(&format!("{base_url}/actions/note"))
            .header("content-type", "application/json")
            .body(r#"{"note":"Bamboo Power"}"#)
            .send()
            .await
            .expect("post note");
        assert_eq!(ok_action.status(), 200);
        assert!(ok_action.text().unwrap().contains("Bamboo Power"));

        let bad_action = client
            .post(&format!("{base_url}/actions/note"))
            .header("content-type", "application/json")
            .body(r#"{"note":""}"#)
            .send()
            .await
            .expect("post bad note");
        assert_eq!(bad_action.status(), 422);
        assert!(bad_action.text().unwrap().contains("TRE-Q0302"));

        // 4. Query tre-mcp `overview` and `routes` to inspect live 2-worker Gióng runtime & Tre route hits
        let mcp_overview = client
            .post(&mcp_url)
            .header("authorization", "Bearer tre-e2e-token-123456")
            .header("content-type", "application/json")
            .body(
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "tools/call",
                    "params": { "name": "overview", "arguments": {} }
                })
                .to_string(),
            )
            .send()
            .await
            .expect("mcp overview");
        assert_eq!(mcp_overview.status(), 200);
        let ov_json: Value = serde_json::from_str(mcp_overview.text().unwrap()).unwrap();
        assert_eq!(ov_json["result"]["structuredContent"]["workers_count"], 2);

        let mcp_routes = client
            .post(&mcp_url)
            .header("authorization", "Bearer tre-e2e-token-123456")
            .header("content-type", "application/json")
            .body(
                json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/call",
                    "params": { "name": "routes", "arguments": {} }
                })
                .to_string(),
            )
            .send()
            .await
            .expect("mcp routes");
        let routes_json: Value = serde_json::from_str(mcp_routes.text().unwrap()).unwrap();
        let routes_arr = routes_json["result"]["structuredContent"]["routes"]
            .as_array()
            .unwrap();
        assert!(routes_arr.iter().any(|r| r["pattern"] == "/" && r["requests"].as_u64().unwrap() >= 1));
    });

    mcp.shutdown();
    rt_handle.shutdown();
    let _ = srv_thread.join();
}
