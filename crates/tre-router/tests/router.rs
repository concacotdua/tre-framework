use std::collections::BTreeMap;

use giong_http::Request;
use giong_web::{Error as GiongWebError, Req, Response, Router};
use tre_bundler::{bundle_routes, BundleOptions, CompiledRouteModule};
use tre_compiler::compile_module;
use tre_core::{TreCode, TreError};
use tre_router::{
    mount_tre_assets, parse_action_fields, tre_error_response, verify_same_origin, wants_html,
    TreContext, TreTelemetryHub,
};

async fn submit_form(req: Req<TreContext>) -> Result<Response, GiongWebError> {
    if let Err(err) = verify_same_origin(&req) {
        return Ok(tre_error_response(&err));
    }
    let fields = match parse_action_fields(&req) {
        Ok(f) => f,
        Err(err) => return Ok(tre_error_response(&err)),
    };
    let name = fields.get("name").cloned().unwrap_or_default();
    if name.trim().is_empty() {
        let err = TreError::from_code(TreCode::Q0302, "name is required")
            .with_field_error("name", "cannot be empty");
        return Ok(tre_error_response(&err));
    }
    if wants_html(&req) {
        Ok(Response::new(303).header("location", "/thanks"))
    } else {
        Ok(Response::new(200)
            .header("content-type", "application/json")
            .body(format!(r#"{{"ok":true,"name":"{name}"}}"#)))
    }
}

#[test]
fn serves_compiled_qrl_assets_and_enforces_csrf_and_progressive_forms() {
    let compiled = compile_module(
        "src/routes/index.tsx",
        r#"export const Page = component$(() => {
          const n = useSignal(1);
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
    let chunk_path = bundle.assets.keys().next().unwrap().clone();
    let telemetry = TreTelemetryHub::new();

    giong::block_on(async move {
        let ctx = TreContext::new(bundle.manifest, bundle.assets, telemetry.clone(), ());
        let app = mount_tre_assets(Router::new())
            .post("/submit", submit_form)
            .build(ctx);

        // 1. Immutable QRL chunk served
        let req_bytes = format!("GET {chunk_path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let resp = app
            .handle(Request::from_bytes(req_bytes.as_bytes()).unwrap())
            .await;
        assert_eq!(resp.status(), 200);
        assert!(resp
            .get_header("cache-control")
            .unwrap()
            .contains("no-cache"));

        // 2. Cross-origin CSRF blocked with TRE-Q0303
        let csrf_req = "POST /submit HTTP/1.1\r\nHost: example.com\r\nOrigin: https://evil.test\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 8\r\n\r\nname=Ada";
        let csrf_resp = app
            .handle(Request::from_bytes(csrf_req.as_bytes()).unwrap())
            .await;
        assert_eq!(csrf_resp.status(), 403);
        let csrf_body = std::str::from_utf8(csrf_resp.body_bytes()).unwrap();
        assert!(csrf_body.contains("TRE-Q0303"));

        // 2b. Missing Origin but cross-origin Referer is also blocked with TRE-Q0303
        let referer_req = "POST /submit HTTP/1.1\r\nHost: example.com\r\nReferer: https://evil.test/steal\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 8\r\n\r\nname=Ada";
        let referer_resp = app
            .handle(Request::from_bytes(referer_req.as_bytes()).unwrap())
            .await;
        assert_eq!(referer_resp.status(), 403);
        assert!(std::str::from_utf8(referer_resp.body_bytes()).unwrap().contains("TRE-Q0303"));

        // 3. Zero-JS progressive HTML form submission returns 303 redirect
        let html_form = "POST /submit HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nAccept: text/html\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 10\r\n\r\nname=Giong";
        let form_resp = app
            .handle(Request::from_bytes(html_form.as_bytes()).unwrap())
            .await;
        assert_eq!(form_resp.status(), 303);
        assert_eq!(form_resp.get_header("location"), Some("/thanks"));

        // 4. JSON RPC validation failure returns RFC 9457 field_errors
        let bad_json = "POST /submit HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"name\":\"\"}";
        let bad_resp = app
            .handle(Request::from_bytes(bad_json.as_bytes()).unwrap())
            .await;
        assert_eq!(bad_resp.status(), 422);
        let bad_body = std::str::from_utf8(bad_resp.body_bytes()).unwrap();
        assert!(bad_body.contains("TRE-Q0302"));
        assert!(bad_body.contains("field_errors"));
    });
}

#[test]
fn markov_predictor_learns_route_transitions() {
    let compiled_a = compile_module("a.tsx", "export const A = component$(() => <div />);").unwrap();
    let compiled_b = compile_module("b.tsx", "export const B = component$(() => <div />);").unwrap();
    let bundle = bundle_routes(
        &[
            CompiledRouteModule {
                route_pattern: "/a".into(),
                output: compiled_a,
            },
            CompiledRouteModule {
                route_pattern: "/b".into(),
                output: compiled_b,
            },
        ],
        BundleOptions::default(),
    );

    let ctx = TreContext::new(bundle.manifest, BTreeMap::new(), TreTelemetryHub::new(), ());
    {
        let mut pred = ctx.predictor.borrow_mut();
        pred.observe_transition("/a", "/b");
        pred.observe_transition("/a", "/b");
        let predicted = pred.predict_chunks("/a", 4);
        assert_eq!(predicted.len(), 2, "expected /a chunk + predicted /b chunk");
    }
}

#[test]
fn serves_resumable_ssr_over_https_and_http2_alpn_with_giong_tls() {
    use giong::net::TcpListener;
    use giong_http::client::Client;
    use giong_web::Server;
    use tre_router::tls::{Certificates, TlsAcceptor, TlsConnector};
    use tre_ssr::HtmlWriter;

    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let cert_pem = cert.cert.pem();
    let key_pem = cert.key_pair.serialize_pem();

    let certificates = Certificates::from_pem(cert_pem.as_bytes(), key_pem.as_bytes()).unwrap();
    let acceptor = TlsAcceptor::with_certificates(&certificates).unwrap();
    let connector = TlsConnector::with_root_pem(cert_pem.as_bytes()).unwrap();

    let compiled = compile_module(
        "src/routes/tls.tsx",
        "export const TlsPage = component$(() => <h1>HTTPS H2 Tre</h1>);",
    )
    .unwrap();
    let bundle = bundle_routes(
        &[CompiledRouteModule {
            route_pattern: "/".into(),
            output: compiled,
        }],
        BundleOptions::default(),
    );

    let rt = giong::Builder::new().workers(1).build().unwrap();
    let rt_handle = rt.handle();
    let (tx, rx) = std::sync::mpsc::channel::<u16>();

    let srv_thread = std::thread::spawn(move || {
        let _ = rt.run(move |_| {
            let acceptor = acceptor.clone();
            let bundle = bundle.clone();
            let tx = tx.clone();
            async move {
                let ctx = TreContext::new(
                    bundle.manifest.clone(),
                    bundle.assets.clone(),
                    TreTelemetryHub::new(),
                    (),
                );
                let app = mount_tre_assets(Router::new())
                    .get("/", |req: Req<TreContext>| async move {
                        let links = req.state().preload_hints_for(&req, "/", 4);
                        let mut w = HtmlWriter::new();
                        w.doctype_head("TLS Tre", &[], "");
                        w.push_raw("<h1>HTTPS H2 Tre</h1>");
                        w.end_document(Some("/_tre/kernel.js"));
                        Ok(req.state().stream_page(
                            "/",
                            tre_ssr::SsrPageSpec {
                                shell_prefix: w.into_bytes(),
                                shell_suffix: Vec::new(),
                                preload_links: links,
                                suspense_tasks: Vec::new(),
                                heartbeat: None,
                            },
                            0,
                            10,
                        ))
                    })
                    .build(ctx);

                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let _ = tx.send(listener.local_addr().unwrap().port());
                Server::new().serve_tls(listener, acceptor, app).await;
            }
        });
    });

    let port = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();

    giong::block_on(async move {
        let client = Client::builder().tls(connector).http2(true).build();
        let resp = client
            .get(&format!("https://localhost:{port}/"))
            .send()
            .await
            .expect("https h2 get");
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.version(), giong_http::Version::Http2);
        assert!(resp.header("link").unwrap().contains("rel=modulepreload"));
        assert!(resp.text().unwrap().contains("<h1>HTTPS H2 Tre</h1>"));

        // Verify transpiled /_tre/kernel.js also serves over HTTP/2 TLS
        let kernel = client
            .get(&format!("https://localhost:{port}/_tre/kernel.js"))
            .send()
            .await
            .expect("kernel js over h2");
        assert_eq!(kernel.status(), 200);
        assert!(kernel.text().unwrap().contains("bootResumableKernel"));
    });

    rt_handle.shutdown();
    let _ = srv_thread.join();
}

#[test]
fn postgres_route_loader_queries_on_same_giong_worker_when_configured() {
    let Ok(pg_url) = std::env::var("TRE_TEST_PG_URL") else {
        eprintln!("skipping postgres_route_loader_queries_on_same_giong_worker_when_configured (set TRE_TEST_PG_URL to run)");
        return;
    };

    use giong::net::TcpListener;
    use giong_http::client::Client;
    use giong_web::Server;
    use tre_router::postgres::{Config as PgConfig, Pool as PgPool};
    use tre_ssr::HtmlWriter;

    let cfg = PgConfig::from_url(&pg_url).expect("pg url");
    giong::block_on(async move {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let pool = PgPool::new(cfg, 2);
        let ctx = TreContext::new(
            tre_core::TreManifest::new(),
            BTreeMap::new(),
            TreTelemetryHub::new(),
            pool,
        );

        let app = Router::new()
            .get("/db/{id}", |req: Req<TreContext<PgPool>>| async move {
                let start = std::time::Instant::now();
                let id: i64 = req.param("id")?;
                let rows = req
                    .state()
                    .user
                    .query("SELECT $1::bigint * 10 AS val, 'TrePostgres'::text AS tag", &[&id])
                    .await
                    .map_err(|e| GiongWebError::internal(e))?;
                let val: i64 = rows[0].get("val").map_err(|e| GiongWebError::internal(e))?;
                let tag: &str = rows[0].get("tag").map_err(|e| GiongWebError::internal(e))?;

                let mut w = HtmlWriter::new();
                w.doctype_head("PG Loader", &[], "");
                w.push_raw("<div id=\"db\">");
                w.push_text(&format!("{tag}:{val}"));
                w.push_raw("</div>");
                w.end_document(None);

                let loader_us = start.elapsed().as_micros() as u64;
                Ok(req.state().stream_page(
                    "/db/{id}",
                    tre_ssr::SsrPageSpec {
                        shell_prefix: w.into_bytes(),
                        shell_suffix: Vec::new(),
                        preload_links: Vec::new(),
                        suspense_tasks: Vec::new(),
                        heartbeat: None,
                    },
                    loader_us,
                    loader_us,
                ))
            })
            .build(ctx);

        let _srv = giong::spawn(async move {
            Server::new().serve(listener, app).await;
        });

        let client = Client::new();
        let resp = client
            .get(&format!("http://127.0.0.1:{port}/db/7"))
            .send()
            .await
            .expect("pg route get");
        assert_eq!(resp.status(), 200);
        let body = resp.text().unwrap();
        assert!(body.contains("TrePostgres:70"), "got {body}");
    });
}
