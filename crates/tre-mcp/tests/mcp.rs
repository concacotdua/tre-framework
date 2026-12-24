use std::collections::BTreeMap;

use giong_http::client::Client;
use serde_json::{json, Value};
use tre_bundler::{bundle_routes, BundleOptions, CompiledRouteModule};
use tre_compiler::compile_module;
use tre_core::{SnapshotValue, TreCode};
use tre_live::LiveHub;
use tre_mcp::TreMcpConfig;
use tre_router::{SsrProfileSample, TreTelemetryHub};

#[test]
fn rejects_non_loopback_and_short_tokens() {
    let tel = TreTelemetryHub::new();
    let live = LiveHub::new();

    let err = TreMcpConfig::tcp("0.0.0.0:7777", tel.clone(), live.clone())
        .token("0123456789abcdef")
        .start()
        .err()
        .expect("must refuse 0.0.0.0");
    assert_eq!(err.code, TreCode::Q0501);

    let err_short = TreMcpConfig::tcp("127.0.0.1:0", tel.clone(), live.clone())
        .token("short")
        .start()
        .err()
        .expect("must refuse short token");
    assert_eq!(err_short.code, TreCode::Q0501);

    let err_missing = TreMcpConfig::tcp("127.0.0.1:0", tel, live)
        .start()
        .err()
        .expect("must refuse missing token unless allow_unauthenticated");
    assert_eq!(err_missing.code, TreCode::Q0501);
}

#[test]
fn route_tools_require_a_token_and_unique_names() {
    let config = TreMcpConfig::tcp("127.0.0.1:0", TreTelemetryHub::new(), LiveHub::new());
    let call = |_, args| async move { Ok(args) };
    for names in [vec!["overview"], vec!["route_tool", "route_tool"], vec!["invalid name"]] {
        let tools = names.into_iter().map(|name| (name.to_owned(), String::new()));
        let error = config.clone().route_tools(tools, call).err().expect("invalid tool name");
        assert_eq!(error.code, TreCode::Q0501);
    }

    let error = config.route_tools([("route_tool".into(), String::new())], call).unwrap()
        .allow_unauthenticated().start().err().expect("route tools require authentication");
    assert_eq!(error.code, TreCode::Q0501);
}

#[test]
fn serves_unified_mcp_tools_resources_and_auth_over_giong() {
    let compiled = compile_module(
        "src/routes/index.tsx",
        r#"export const Home = component$(() => {
          const n = useSignal(0);
          return <button onClick$={() => { n.value++; }}>{n.value}</button>;
        });"#,
    )
    .expect("compile");
    let bundle = bundle_routes(
        &[CompiledRouteModule {
            route_pattern: "/".into(),
            output: compiled,
        }],
        BundleOptions::default(),
    );

    let tel = TreTelemetryHub::new();
    tel.set_manifest(bundle.manifest);
    tel.record_ssr(
        "/",
        SsrProfileSample {
            match_us: 12,
            preload_us: 8,
            loader_us: 450,
            shell_us: 80,
            total_us: 550,
        },
        false,
    );

    let live = LiveHub::new();
    live.broadcast("metrics:cpu", SnapshotValue::I64(42));

    let rt = giong::Builder::new().workers(1).build().expect("rt");
    let rt_handle = rt.handle();
    let rt_thread = std::thread::spawn(move || {
        let _ = rt.run(|_| async {
            giong::shutdown_signal().await;
        });
    });
    // Briefly wait for worker 0 to start.
    std::thread::sleep(std::time::Duration::from_millis(30));

    let token = "tre-secret-token-123456";
    tel.record_browser_inspect(tre_router::BrowserTelemetrySnapshot {
        url: "http://127.0.0.1/".into(),
        containers_total: 2,
        containers_resumed: 1,
        loaded_qrls: vec!["c_1234".into()],
        total_snapshot_bytes: 64,
        initial_js_bytes: 0,
        hydration_ms: 0,
        updated_at_ms: 1_795_000_000_000,
    });

    let mcp = TreMcpConfig::tcp("127.0.0.1:0", tel, live)
        .token(token)
        .runtime(rt_handle.clone())
        .start()
        .expect("start tre-mcp");
    let url = mcp.url();

    giong::block_on(async move {
        let client = Client::new();

        // 1. Unauthorized without Bearer token -> 401
        let unauth = client
            .post(&url)
            .header("content-type", "application/json")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
            .send()
            .await
            .expect("post unauth");
        assert_eq!(unauth.status(), 401);

        // 2. Non-loopback Origin rejected -> 403
        let bad_origin = client
            .post(&url)
            .header("authorization", &format!("Bearer {token}"))
            .header("origin", "https://evil.example")
            .header("content-type", "application/json")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
            .send()
            .await
            .expect("post evil origin");
        assert_eq!(bad_origin.status(), 403);

        // 3. Initialize handshake
        let init_resp = client
            .post(&url)
            .header("authorization", &format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
            .send()
            .await
            .expect("init");
        assert_eq!(init_resp.status(), 200);
        let init_json: Value = serde_json::from_str(init_resp.text().unwrap()).unwrap();
        assert_eq!(init_json["result"]["serverInfo"]["name"], "tre-mcp");

        // 4. Call tools: overview, workers, tasks, sources, profile, qrl_graph, signals_trace, browser_inspect, ssr_profile, explain_code
        for (id, name, args) in [
            (2, "overview", json!({})),
            (3, "workers", json!({})),
            (4, "tasks", json!({})),
            (5, "sources", json!({})),
            (6, "profile", json!({ "duration_ms": 30 })),
            (7, "qrl_graph", json!({ "route": "/" })),
            (8, "signals_trace", json!({})),
            (9, "browser_inspect", json!({})),
            (10, "ssr_profile", json!({})),
            (11, "explain_code", json!({ "code": "TRE-Q0101" })),
        ] {
            let payload = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            });
            let resp = client
                .post(&url)
                .header("authorization", &format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(payload.to_string())
                .send()
                .await
                .expect("tool call");
            assert_eq!(resp.status(), 200);
            let v: Value = serde_json::from_str(resp.text().unwrap()).unwrap();
            assert_eq!(v["result"]["isError"], false, "tool {name} failed: {v}");
            if name == "qrl_graph" {
                assert_eq!(v["result"]["structuredContent"]["chunks"].as_array().unwrap().len(), 2);
            } else if name == "workers" {
                assert_eq!(v["result"]["structuredContent"]["workers"].as_array().unwrap().len(), 1);
            } else if name == "browser_inspect" {
                assert_eq!(v["result"]["structuredContent"]["browser"]["hydrationMs"], 0);
            } else if name == "ssr_profile" {
                assert_eq!(v["result"]["structuredContent"]["profiles"][0]["last_ssr"]["loader_us"], 450);
            } else if name == "explain_code" {
                assert_eq!(v["result"]["structuredContent"]["code"], "TRE-Q0101");
            }
        }

        // 5. Read tre://llms.txt resource
        let res_resp = client
            .post(&url)
            .header("authorization", &format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(r#"{"jsonrpc":"2.0","id":6,"method":"resources/read","params":{"uri":"tre://llms.txt"}}"#)
            .send()
            .await
            .expect("resource read");
        assert_eq!(res_resp.status(), 200);
        let res_json: Value = serde_json::from_str(res_resp.text().unwrap()).unwrap();
        let text = res_json["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(text.contains("Tre Framework"));
    });

    let _ = BTreeMap::<String, String>::new();
    mcp.shutdown();
    rt_handle.shutdown();
    let _ = rt_thread.join();
}
