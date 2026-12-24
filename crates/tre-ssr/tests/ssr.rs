use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use giong::net::TcpListener;
use giong_http::{client::Client, Request, Server};
use tre_compiler::compile_module;
use tre_core::{ContainerId, QrlId, QrlRef, Snapshot, SnapshotValue};
use tre_ssr::{
    render_aot_component, render_streaming_response, AotRenderContext, HtmlWriter, SsrPageSpec,
    SuspenseResult, WorkerJsIsolate,
};

#[test]
fn worker_isolate_passes_typed_arguments_as_values() {
    let isolate = WorkerJsIsolate::new(8 * 1024 * 1024, 512 * 1024).expect("QuickJS isolate");
    isolate.render_js("function echoPayload(id, text, enabled) { return enabled ? id + ':' + text : ''; } 'ok';")
        .expect("install global function");
    let payload = "Gióng \" catalog\nfollow-up";
    let output = isolate.call::<_, String>("echoPayload", (41_u64, payload, true)).expect("call function");
    assert_eq!(output, format!("41:{payload}"));
}

#[test]
fn html_writer_preserves_unicode_and_escapes_each_special_byte() {
    let mut writer = HtmlWriter::new();
    writer.push_raw("prefix:");
    writer.push_text("Cây tre & 🌿<Gióng> \"' é");
    writer.push_text("");
    writer.push_text(" cuối");
    assert_eq!(writer.as_str(), "prefix:Cây tre &amp; 🌿&lt;Gióng&gt; &quot;&#39; é cuối");
}

#[test]
fn html_writer_escapes_xss_and_embeds_tres_snapshot() {
    let mut w = HtmlWriter::new();
    w.doctype_head("<script>alert(1)</script>", &["/_tre/c1.js"], "");
    let cid = ContainerId::new("root");
    w.begin_container(&cid);
    let qrl = QrlRef::new(
        QrlId::from_symbol("app.tsx", "inc"),
        "/_tre/c1.js",
        "inc",
        vec![0],
    );
    w.push_raw("<button");
    w.event_attr("click", &qrl);
    w.push_raw(">");
    w.signal_text(0, "<b>0</b>");
    w.push_raw("</button>");
    w.end_container();

    let mut snap = Snapshot::new();
    snap.insert(0, SnapshotValue::I64(0));
    w.snapshot_script(&cid, &snap).expect("snapshot");
    w.end_document(Some("/_tre/kernel.js"));

    let html = w.as_str();
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(html.contains("&lt;b&gt;0&lt;/b&gt;"));
    assert!(html.contains("rel=\"modulepreload\" href=\"/_tre/c1.js\""));
    assert!(html.contains("tre:on=\"click:"));
    assert!(html.contains("<script type=\"tre/bin\" tre:c=\"root\">"));
}

#[test]
fn streaming_ssr_flushes_out_of_order_over_giong_http() {
    giong::block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();

        let server_task = giong::spawn(async move {
            let handler = |_req: Request| async move {
                let mut prefix = HtmlWriter::new();
                prefix.doctype_head("Tre Stream", &["/_tre/app.js"], "");
                prefix.push_raw("<h1>Shell</h1>");
                prefix.suspense_placeholder(1, "Loading slow...");
                prefix.suspense_placeholder(2, "Loading fast...");

                let slow_task = Box::pin(async {
                    giong::time::sleep(Duration::from_millis(45)).await;
                    SuspenseResult {
                        slot_id: 1,
                        html: "<p>Slow Ready</p>".into(),
                        delta: None,
                    }
                });

                let fast_task = Box::pin(async {
                    giong::time::sleep(Duration::from_millis(5)).await;
                    let mut snap = Snapshot::new();
                    snap.insert(0, SnapshotValue::String("fast-state".into()));
                    SuspenseResult {
                        slot_id: 2,
                        html: "<p>Fast Ready</p>".into(),
                        delta: Some((ContainerId::new("c2"), snap)),
                    }
                });

                let mut suffix = HtmlWriter::new();
                suffix.end_document(None);

                render_streaming_response(SsrPageSpec {
                    shell_prefix: prefix.into_bytes(),
                    shell_suffix: suffix.into_bytes(),
                    preload_links: vec!["/_tre/app.js".into()],
                    suspense_tasks: vec![slow_task, fast_task],
                    heartbeat: None,
                })
            };
            Server::new().serve(listener, handler).await;
        });

        let client = Client::new();
        let resp = client
            .get(&format!("http://127.0.0.1:{port}/"))
            .send()
            .await
            .expect("get");
        assert_eq!(resp.status(), 200);
        let link = resp.header("link").expect("preload link header");
        assert!(link.contains("/_tre/app.js"));
        assert!(link.contains("rel=modulepreload"));

        let body = resp.text().expect("utf8").to_string();
        let idx_shell = body.find("<h1>Shell</h1>").expect("shell");
        let idx_fast = body.find("<p>Fast Ready</p>").expect("fast");
        let idx_slow = body.find("<p>Slow Ready</p>").expect("slow");
        assert!(idx_shell < idx_fast);
        // Fast Suspense (5ms) MUST arrive before Slow Suspense (45ms) — Out-of-Order Streaming!
        assert!(idx_fast < idx_slow, "expected out-of-order streaming: {body}");
        assert!(body.contains("__tre_swap(2)"));
        assert!(body.contains("__tre_swap(1)"));
        assert!(body.contains("<script type=\"tre/bin\" tre:c=\"c2\">"));

        drop(server_task);
    });
}

#[test]
fn streaming_ssr_is_cancellation_safe_when_client_drops_early() {
    giong::block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let dropped_flag = Rc::new(Cell::new(false));
        let dropped_in_server = dropped_flag.clone();

        let _server_task = giong::spawn(async move {
            let handler = move |_req: Request| {
                let flag = dropped_in_server.clone();
                async move {
                    struct DropGuard(Rc<Cell<bool>>);
                    impl Drop for DropGuard {
                        fn drop(&mut self) {
                            self.0.set(true);
                        }
                    }
                    let task = Box::pin(async move {
                        let _guard = DropGuard(flag);
                        giong::time::sleep(Duration::from_secs(5)).await;
                        SuspenseResult {
                            slot_id: 1,
                            html: "never".into(),
                            delta: None,
                        }
                    });
                    render_streaming_response(SsrPageSpec {
                        shell_prefix: b"<html><body>".to_vec(),
                        shell_suffix: b"</body></html>".to_vec(),
                        preload_links: vec![],
                        suspense_tasks: vec![task],
                        heartbeat: Some(Duration::from_millis(30)),
                    })
                }
            };
            Server::new().serve(listener, handler).await;
        });

        // Connect raw TCP socket, send HTTP/1.1 GET, read initial shell, then close socket abruptly.
        let stream = giong::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect");
        let req = b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n".to_vec();
        let (res, _) = stream.write_all(req).await;
        res.expect("write req");
        let buf = stream.recv().await.expect("recv");
        assert!(!buf.is_empty());
        drop(stream);

        // Wait briefly for server to hit write error / EOF and cancel the pending Suspense future.
        for _ in 0..20 {
            if dropped_flag.get() {
                break;
            }
            giong::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            dropped_flag.get(),
            "pending Suspense future must be dropped on client disconnect"
        );
    });
}

#[test]
fn dual_track_ssr_executes_aot_zero_js_and_quickjs_isolate_per_worker() {
    // Track A: Compile .tsx -> AotComponent -> execute natively in Rust with 0 JS VM!
    let compiled = compile_module(
        "src/routes/aot.tsx",
        r#"
export const Counter = component$(() => {
  const count = useSignal(0);
  return (
    <section class="card">
      <button onClick$={() => { count.value++; }}>{count.value}</button>
    </section>
  );
});
"#,
    )
    .expect("compile");

    let mut ctx = AotRenderContext::default();
    ctx.signals.insert(0, SnapshotValue::I64(7));
    let mut w = HtmlWriter::new();
    render_aot_component(
        &compiled.aot_components[0],
        &ContainerId::new("aot-1"),
        &ctx,
        &mut w,
    )
    .expect("aot render");

    let html = w.as_str();
    assert!(html.contains("<section class=\"card\">"));
    assert!(html.contains("tre:on=\"click:"));
    assert!(html.contains("<span tre:t=\"0\">7</span>"));
    assert!(html.contains("<script type=\"tre/bin\" tre:c=\"aot-1\">"));

    // Track B: Per-worker QuickJS isolate inside Gióng runtime renders dynamic JS components!
    giong::block_on(async {
        let iso = WorkerJsIsolate::new(8 * 1024 * 1024, 512 * 1024).expect("quickjs");
        iso.render_js("function renderChart(p){ return `<svg data-val=\"${p.v}\"></svg>`; } 'ok';")
            .expect("define fn");
        let svg = iso
            .call_render_fn("renderChart", r#"{"v":42}"#)
            .expect("renderChart");
        assert_eq!(svg, r#"<svg data-val="42"></svg>"#);
    });
}

#[test]
fn aot_renders_literal_defaults_and_uses_the_named_capture_slot() {
    let compiled = compile_module(
        "counter.tsx",
        r#"export const Counter = component$(() => {
            const unused = useSignal(3);
            const count = useSignal(42);
            return <button onClick$={() => count.value++}>{count.value}</button>;
        });"#,
    )
    .expect("compile");
    let mut writer = HtmlWriter::new();
    render_aot_component(
        &compiled.aot_components[0],
        &ContainerId::new("counter"),
        &AotRenderContext::default(),
        &mut writer,
    )
    .expect("render");
    let html = writer.as_str();
    assert!(html.contains(r#" tre:on="click:"#));
    assert!(html.contains(r#"#1""#));
    assert!(html.contains(r#"<span tre:t="1">42</span>"#));
}

#[test]
fn aot_executes_conditionals_loops_and_escaped_template_attrs() {
    use std::collections::BTreeMap;
    let compiled = compile_module(
        "board.tsx",
        r#"
export const Board = component$((props: { error?: string; ready: boolean; tasks: Array<{ id: string; title: string }> }) => (
    <main>
        {props.error && <p role="alert">{props.error}</p>}
        {props.ready ? <span class="ok">Ready</span> : <span class="wait">Wait</span>}
        <ul id="tasks">
            {props.tasks.map((task) => (
                <li key={task.id}>
                    <a href={`/tasks/${task.id}`}>{task.title}</a>
                </li>
            ))}
        </ul>
    </main>
));
"#,
    )
    .expect("compile board");
    let comp = &compiled.aot_components[0];

    let mut ctx = AotRenderContext::default();
    ctx.dynamics.insert("props.ready".into(), "true".into());
    ctx.lists.insert(
        "props.tasks".into(),
        vec![
            BTreeMap::from([
                ("id".into(), "1".into()),
                ("title".into(), "Write <AOT>".into()),
            ]),
            BTreeMap::from([
                ("id".into(), "2\"onclick=\"bad".into()),
                ("title".into(), "Ship it".into()),
            ]),
        ],
    );
    let mut w = HtmlWriter::new();
    render_aot_component(comp, &ContainerId::new("board-1"), &ctx, &mut w).expect("render");
    let html = w.as_str();
    assert!(!html.contains("role=\"alert\""));
    assert!(html.contains("<span class=\"ok\">Ready</span>"));
    assert!(!html.contains("<span class=\"wait\">"));
    assert!(html.contains("<a href=\"/tasks/1\">Write &lt;AOT&gt;</a>"));
    assert!(html.contains("<a href=\"/tasks/2&quot;onclick=&quot;bad\">Ship it</a>"));

    ctx.dynamics
        .insert("props.error".into(), "Task title <required>".into());
    ctx.dynamics.insert("props.ready".into(), "false".into());
    let mut w2 = HtmlWriter::new();
    render_aot_component(comp, &ContainerId::new("board-2"), &ctx, &mut w2).expect("render err");
    let html2 = w2.as_str();
    assert!(html2.contains("<p role=\"alert\">Task title &lt;required&gt;</p>"));
    assert!(html2.contains("<span class=\"wait\">Wait</span>"));

    let missing_err = render_aot_component(
        comp,
        &ContainerId::new("board-3"),
        &AotRenderContext::default(),
        &mut HtmlWriter::new(),
    )
    .unwrap_err();
    assert_eq!(missing_err.code, tre_core::TreCode::Q0104);
}

#[test]
fn aot_renders_inlined_local_components_slots_negations_and_conditional_attrs() {
    use std::collections::BTreeMap;
    let compiled = compile_module(
        "rich.tsx",
        r#"
function Card(props: { title: string; children?: unknown }) {
    return <article class="card"><h2>{props.title}</h2><Slot /></article>;
}

const Pill = (p: { text: string }) => <span class="pill">{p.text}</span>;

export const View = component$((props: { error?: string; ready: boolean; tasks: Array<{ title: string }> }) => (
    <main>
        <Card title="Summary">
            {props.tasks.length === 0 && <p id="empty">No tasks</p>}
            {!props.error && <Pill text="Clean" />}
            <ul>
                {props.tasks.map((t) => (
                    <li><Pill text={t.title} /></li>
                ))}
            </ul>
            <button disabled={!props.ready} aria-invalid={props.error ? "true" : undefined}>Submit</button>
        </Card>
    </main>
));
"#,
    )
    .expect("compile rich");
    let comp = &compiled.aot_components[0];

    let mut ctx = AotRenderContext::default();
    ctx.dynamics.insert("props.ready".into(), "true".into());
    ctx.lists.insert("props.tasks".into(), Vec::new());
    let mut w1 = HtmlWriter::new();
    render_aot_component(comp, &ContainerId::new("r1"), &ctx, &mut w1).expect("render empty");
    let html1 = w1.as_str();
    assert!(html1.contains("<article class=\"card\"><h2>Summary</h2>"));
    assert!(html1.contains("<p id=\"empty\">No tasks</p>"));
    assert!(html1.contains("<span class=\"pill\">Clean</span>"));
    assert!(html1.contains("<button>Submit</button>"));

    ctx.dynamics.insert("props.error".into(), "Bad input".into());
    ctx.dynamics.insert("props.ready".into(), "false".into());
    ctx.lists.insert(
        "props.tasks".into(),
        vec![BTreeMap::from([("title".into(), "Alpha".into())])],
    );
    let mut w2 = HtmlWriter::new();
    render_aot_component(comp, &ContainerId::new("r2"), &ctx, &mut w2).expect("render non-empty");
    let html2 = w2.as_str();
    assert!(!html2.contains("id=\"empty\""));
    assert!(!html2.contains("Clean"));
    assert!(html2.contains("<li><span class=\"pill\">Alpha</span></li>"));
    assert!(html2.contains("disabled"));
    assert!(html2.contains("aria-invalid=\"true\""));
}
