use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use giong::net::TcpListener;
use giong_http::client::Client;
use giong_web::{Req, Response, Router, Server};
use tre_bundler::{bundle_routes, BundleOptions, CompiledRouteModule};
use tre_compiler::compile_module;
use tre_core::{ContainerId, SnapshotValue};
use tre_router::{mount_tre_assets, TreContext, TreTelemetryHub};
use tre_ssr::{render_aot_component, AotRenderContext, HtmlWriter};

fn percentile(sorted: &[u64], pct: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 * pct / 100.0).ceil() as usize).saturating_sub(1);
    sorted[idx.min(sorted.len() - 1)]
}

fn run_load(url: &str, concurrency: usize, total_requests: usize) -> (f64, u64, u64, u64) {
    assert!(concurrency > 0 && total_requests >= concurrency);
    let client_workers = concurrency.clamp(1, 4);
    let rt = giong::Builder::new()
        .workers(client_workers)
        .build()
        .expect("client rt");

    let (tx, rx) = mpsc::channel::<Vec<u64>>();
    let url = url.to_string();
    let wall_start = Instant::now();

    rt.run(move |w| {
        let tx = tx.clone();
        let u = url.clone();
        async move {
            let conns_here = concurrency / client_workers + usize::from(w < concurrency % client_workers);
            if conns_here == 0 {
                let _ = tx.send(Vec::new());
                return;
            }
            let base = total_requests / concurrency;
            let remainder = total_requests % concurrency;
            let first_connection = w * (concurrency / client_workers) + w.min(concurrency % client_workers);
            let client = Client::builder().max_connections_per_host(conns_here).build();
            let results = Rc::new(RefCell::new(Vec::with_capacity(conns_here * (base + 1))));
            let mut joins = Vec::with_capacity(conns_here);

            for local_conn in 0..conns_here {
                let requests = base + usize::from(first_connection + local_conn < remainder);
                let c = client.clone();
                let u = u.clone();
                let res_ref = results.clone();
                joins.push(giong::spawn(async move {
                    for _ in 0..requests {
                        let t0 = Instant::now();
                        let resp = c.get(&u).send().await.expect("bench req");
                        assert_eq!(resp.status(), 200);
                        assert!(!resp.body().is_empty(), "empty benchmark response");
                        res_ref.borrow_mut().push(t0.elapsed().as_micros() as u64);
                    }
                }));
            }
            for j in joins {
                j.await.expect("client task");
            }
            let collected = std::mem::take(&mut *results.borrow_mut());
            let _ = tx.send(collected);
        }
    })
    .expect("client run");

    let elapsed = wall_start.elapsed().as_secs_f64();
    let mut all_lats = Vec::with_capacity(total_requests);
    for _ in 0..client_workers {
        all_lats.extend(rx.recv().unwrap());
    }
    assert_eq!(all_lats.len(), total_requests);
    all_lats.sort_unstable();
    let rps = all_lats.len() as f64 / elapsed;
    (
        rps,
        percentile(&all_lats, 50.0),
        percentile(&all_lats, 95.0),
        percentile(&all_lats, 99.0),
    )
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "tre".to_string());
    if mode == "client" {
        let url = std::env::args().nth(2).expect("url");
        let conc: usize = std::env::args().nth(3).unwrap_or("50".into()).parse().unwrap();
        let total: usize = std::env::args().nth(4).unwrap_or("10000".into()).parse().unwrap();
        let _ = run_load(&url, conc, conc.max(200));
        let (rps, p50, p95, p99) = run_load(&url, conc, total);
        println!("url={url} conc={conc} total={total} rps={rps:.1} p50_us={p50} p95_us={p95} p99_us={p99}");
        return;
    }

    let compiled = compile_module(
        "src/routes/index.tsx",
        r#"
export const BenchPage = component$(() => {
  const count = useSignal(42);
  return (
    <main class="container">
      <h1>Tre Benchmark</h1>
      <button onClick$={() => { count.value++; }}>Clicks: {count.value}</button>
    </main>
  );
});
"#,
    )
    .expect("compile");
    let aot_comp = compiled.aot_components[0].clone();
    let bundle = bundle_routes(
        &[CompiledRouteModule {
            route_pattern: "/".into(),
            output: compiled,
        }],
        BundleOptions::default(),
    );
    let kernel_raw = bundle
        .assets
        .get("/_tre/kernel.js")
        .map(|b| b.len())
        .unwrap_or(0);

    let workers: usize = std::env::var("TRE_WORKERS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);

    let addr = std::env::var("TRE_BENCH_ADDR").unwrap_or_else(|_| "127.0.0.1:8087".into());
    let rt = giong::Builder::new()
        .workers(workers)
        .spin_before_park(Duration::from_micros(200))
        .build()
        .expect("rt");
    let handle = rt.handle();
    let (tx, rx) = mpsc::channel::<(u16, String)>();

    let srv_thread = thread::spawn(move || {
        let _ = rt.run(move |_worker| {
            let bundle = bundle.clone();
            let aot = aot_comp.clone();
            let tx = tx.clone();
            let addr = addr.clone();
            async move {
                let ctx = TreContext::new(
                    bundle.manifest.clone(),
                    bundle.assets.clone(),
                    TreTelemetryHub::new(),
                    aot,
                );
                let app = mount_tre_assets(Router::new())
                    .get("/", |req: Req<TreContext<tre_core::AotComponent>>| async move {
                        let hints = req.state().preload_hints_for(&req, "/", 4);
                        let hint_refs: Vec<&str> = hints.iter().map(String::as_str).collect();
                        let mut w = HtmlWriter::with_capacity(1024);
                        w.doctype_head("Tre Bench", &hint_refs, "");
                        let mut rctx = AotRenderContext::default();
                        rctx.signals.insert(0, SnapshotValue::I64(42));
                        if let Err(error) = render_aot_component(
                            &req.state().user,
                            &ContainerId::new("root"),
                            &rctx,
                            &mut w,
                        ) { return Ok(tre_router::tre_error_response(&error)); }
                        w.end_document(Some("/_tre/kernel.js"));
                        Ok(Response::new(200)
                            .header("content-type", "text/html; charset=utf-8")
                            .body(w.into_bytes()))
                    })
                    .build(ctx);
                let listener = TcpListener::bind(&addr).unwrap();
                let _ = tx.send((listener.local_addr().unwrap().port(), giong::driver_choice().to_string()));
                Server::new().serve(listener, app).await;
            }
        });
    });

    let (port, driver) = rx.recv_timeout(Duration::from_secs(10)).expect("first worker did not bind");
    for _ in 1..workers {
        let (worker_port, worker_driver) = rx.recv_timeout(Duration::from_secs(10)).expect("worker did not bind");
        assert_eq!((worker_port, worker_driver.as_str()), (port, driver.as_str()));
    }
    let url = format!("http://127.0.0.1:{port}/");
    println!("Tre AOT SSR server (workers={workers}, driver={driver}, kernel_raw_bytes={kernel_raw}) at {url}");

    // Warmup
    let _ = run_load(&url, 10, 500);

    for &(conc, total) in &[(1, 2000), (50, 10000), (200, 20000)] {
        let (rps, p50, p95, p99) = run_load(&url, conc, total);
        println!(
            "conc={conc:<3} total={total:<5} | req/s={rps:>9.1} | p50={p50:>5}us p95={p95:>5}us p99={p99:>5}us"
        );
    }

    handle.shutdown();
    let _ = srv_thread.join();
}
