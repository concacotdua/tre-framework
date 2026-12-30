use std::fs;
use std::path::PathBuf;
use tre_cli::{build_project, explain_code, generate_error_docs, route_pattern_from_path, snapshot_mtimes};

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("tre_cli_test_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn public_help_keeps_documented_commands() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for signature in [
        "tre init [--template <postgres|saas>] <new-app-dir>",
        "tre dev [--inspect] [--mcp <addr>] [routes_dir] [addr]",
        "tre build [routes_dir] [out_dir] [--css=inline-small|--css=external] [--docker]",
        "tre serve <out_dir> [addr]",
        "tre check <routes_dir>",
        "tre migrate --file <migration.sql>",
        "tre auth create <email> [--password-stdin]",
        "tre doctor --no-js [routes_dir]",
        "tre typegen [routes_dir] [out_file]",
        "tre bench <http(s)-url> [--rps <rate>] [--seconds <duration>] [--json]",
    ] {
        assert!(
            help.lines().any(|line| line.trim_start().starts_with(signature)),
            "missing public CLI signature: {signature}",
        );
    }
}

#[test]
fn bench_reports_http_errors_and_scheduled_arrivals() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::process::Command;
    use std::time::Duration;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/probe", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for status in ["200 OK", "503 Service Unavailable"] {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut request = BufReader::new(&mut stream);
            assert!(request.read_line(&mut String::new()).unwrap() > 0);
            loop {
                let mut header = String::new();
                assert!(request.read_line(&mut header).unwrap() > 0);
                if header == "\r\n" {
                    break;
                }
            }
            write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
        }
    });
    let output = Command::new(env!("CARGO_BIN_EXE_tre-cli"))
        .args(["bench", &url, "--rps", "2", "--seconds", "1", "--json"])
        .output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!("unexpected bench output: {output:?}");
    });
    assert_eq!(report["offered"], 2);
    assert_eq!(report["successful"], 1);
    assert_eq!(report["statuses"]["503"], 1);
    assert_eq!(report["scheduler_drops"], 0);
    assert!(report["p99_ms"].as_f64().is_some());
    server.join().unwrap();
}

#[test]
fn scaffolded_apps_check_and_build_identically_from_different_paths() {
    let base = temp_dir("init");
    let binary = env!("CARGO_BIN_EXE_tre-cli");
    let apps = [base.join("first"), base.join("elsewhere")];
    for app in &apps {
        assert!(std::process::Command::new(binary).arg("init").arg(app).status().unwrap().success());
        let routes = app.join("src/routes");
        assert_eq!(tre_cli::check_project(&routes).unwrap().len(), 5);
        let artifact = build_project(&routes, &app.join("dist")).unwrap();
        use tre_core::manifest::SessionPolicy;
        assert_eq!(artifact.manifest.routes["/login"].session, Some(SessionPolicy::Login));
        assert_eq!(artifact.manifest.routes["/logout"].session, Some(SessionPolicy::Logout));
        assert_eq!(artifact.manifest.routes["/notes/{id}"].session, Some(SessionPolicy::Required));
        let notes = &artifact.manifest.routes["/notes"];
        assert!(notes.stylesheets.iter().any(|sheet| {
            String::from_utf8_lossy(&artifact.assets[sheet]).contains("@view-transition")
        }));
        assert!(notes.qrl_ids.iter().all(|id| {
            let chunk = &artifact.manifest.chunks[id];
            !String::from_utf8_lossy(&artifact.assets[&chunk.path]).contains("__tre_h(Icon")
        }));
        assert!(app.join("migrations/002_sessions.sql").is_file());
        let release: serde_json::Value = serde_json::from_slice(&fs::read(app.join("dist/tre-release.json")).unwrap()).unwrap();
        assert_eq!(release["version"], 6);
    }
    assert_eq!(fs::read(apps[0].join("dist/tre-release.json")).unwrap(), fs::read(apps[1].join("dist/tre-release.json")).unwrap());
    let marker = apps[0].join("README.md");
    fs::write(&marker, "existing file").unwrap();
    assert!(!std::process::Command::new(binary).arg("init").arg(&apps[0]).status().unwrap().success());
    assert_eq!(fs::read_to_string(marker).unwrap(), "existing file");
}

#[test]
fn saas_template_generates_a_buildable_app_without_overwriting() {
    let base = temp_dir("init-saas");
    let init = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"))
            .current_dir(&base)
            .arg("init")
            .args(args)
            .output()
            .unwrap()
    };
    let created = init(&["--template", "saas", "app"]);
    assert!(created.status.success(), "{:?}", created);
    let app = base.join("app");
    assert!(app.join("migrations/001_saas.sql").is_file());
    let routes = app.join("src/routes");
    let artifact = build_project(&routes, &app.join("dist")).unwrap();
    assert!(artifact.manifest.routes.contains_key("/"));
    assert!(artifact.assets.values().any(|asset| {
        String::from_utf8_lossy(asset).contains(".saas-frame")
    }));

    let marker = app.join("README.md");
    fs::write(&marker, "existing file").unwrap();
    assert!(!init(&["app", "--template", "saas"]).status.success());
    assert_eq!(fs::read_to_string(marker).unwrap(), "existing file");
    assert!(!init(&["--template", "unknown", "other"]).status.success());
    assert!(!base.join("other").exists());
    assert!(!init(&["--template", "saas"]).status.success());
    assert!(init(&["--help"]).status.success());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn bundled_ui_build_omits_absent_and_false_boolean_attributes() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/ui/test/routes");
    let checked = tre_cli::check_project(&source).unwrap();
    let component = &checked[0].output.aot_components[0];
    let controls: Vec<_> = component.ops.iter().filter_map(|op| match op {
        tre_core::TemplateOp::OpenTag { tag, attrs, .. } if tag == "button" => Some(attrs),
        _ => None,
    }).collect();
    let disabled = |index: usize| controls[index].iter().any(|(name, _)| name == "disabled");
    assert!(!disabled(0));
    assert!(!disabled(1));
    assert!(disabled(2));
    let bundle = build_project(&source, &temp_dir("bundled-ui")).unwrap();
    assert!(bundle.assets.values().any(|bytes| {
        String::from_utf8_lossy(bytes).contains(".tre-ui-dialog::backdrop")
    }));
}

#[test]
fn view_prop_contract_rejects_missing_unknown_and_wrong_literal_types() {
    let routes = temp_dir("view-props");
    fs::write(routes.join("caption.view.tsx"),
        "export function Caption(props: { title: string; hint?: string }) { return <p>{props.title}</p>; }").unwrap();
    for (props, expected) in [
        ("", "missing required prop `title`"),
        ("title={12}", "incorrect type for prop `title`"),
        ("title=\"A\" typo=\"B\"", "unknown prop `typo`"),
    ] {
        fs::write(routes.join("index.tsx"), format!(
            "import {{ Caption }} from './caption.view.tsx'; export default function Page() {{ return <Caption {props} />; }}"
        )).unwrap();
        let errors = tre_cli::check_project(&routes).err().expect("invalid view properties");
        assert!(errors.iter().any(|e| e.what.contains(expected)), "{expected}: {errors:?}");
    }
}

#[test]
fn release_streams_named_tsx_panels_and_serves_a_full_document() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let base = temp_dir("streaming");
    let routes = base.join("routes");
    let dest = base.join("dist");
    fs::create_dir_all(routes.join("ui")).unwrap();
    fs::write(routes.join("ui/heading.view.tsx"), r#"
export function Heading(props: { title: string }) {
    return <h2>{props.title}</h2>;
}
"#).unwrap();
    fs::write(routes.join("ui/card.view.tsx"), r#"
import { Heading } from "./heading.view.tsx";
import "./card.css";
export function Card(props: { title: string }) {
    return <section class="card"><Heading title={props.title} /><Slot /></section>;
}
"#).unwrap();
    fs::write(routes.join("ui/card.css"), ".card { padding: 1rem; }").unwrap();
    fs::write(routes.join("index.tsx"), r#"
import { Card as Panel } from "./ui/card.view.tsx";
export const get = (ctx) => ({ shell: ctx.query.q || "Default shell" });
export const stream = {
    summary: async () => ({ title: "<ready> & safe" }),
    other: () => {
        const reason = "PRIVATE-UPSTREAM-ERROR";
        throw new Error(reason);
    },
};
export default function StreamPage(props) {
    return <main>
        <h1>{props.shell}</h1>
        <Panel title={props.shell}>
            <defer name="summary" fallback={<p>Waiting for summary</p>}><p id="summary">{props.title}</p></defer>
        </Panel>
        <Panel title="Other">
            <defer name="other" fallback={<p>Waiting for other</p>}><p>{props.title}</p></defer>
        </Panel>
    </main>;
}
"#).unwrap();
    let artifact = build_project(&routes, &dest).expect("compile streaming release");
    assert_eq!(artifact.manifest.routes.len(), 1);
    let stylesheets = &artifact.manifest.routes["/"].stylesheets;
    assert_eq!(stylesheets.len(), 1);
    assert_eq!(artifact.assets[&stylesheets[0]].as_slice(), b".card { padding: 1rem; }");
    assert!(snapshot_mtimes(&routes).unwrap().contains_key(&routes.join("ui/heading.view.tsx")));
    let asset = artifact.assets.keys().find(|path| path.ends_with("/stream.js")).expect("stream asset");

    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    drop(socket);
    let mut child = Server(Command::new(env!("CARGO_BIN_EXE_tre-cli"))
        .arg("serve").arg(&dest).arg(addr.to_string())
        .env("TRE_WORKERS", "1").env_remove("TRE_MCP_ADDR").env_remove("TRE_DATABASE_URL")
        .stdout(Stdio::null()).spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(addr).is_err() {
        assert!(child.0.try_wait().unwrap().is_none(), "tre serve exited before streaming test");
        assert!(Instant::now() < deadline, "tre serve failed to bind");
        std::thread::sleep(Duration::from_millis(20));
    }
    let request = |path: &str, additional_headers: &str| {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: {addr}\r\n{additional_headers}Connection: close\r\n\r\n").unwrap();
        BufReader::new(stream)
    };
    let mut streamed = request("/?q=Board%20%26%20more", "");
    let mut headers = String::new();
    loop {
        let mut line = String::new();
        assert!(streamed.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" { break; }
        headers.push_str(&line);
    }
    assert!(headers.starts_with("HTTP/1.1 200"));
    assert!(headers.to_ascii_lowercase().contains("transfer-encoding: chunked"), "{headers}");
    assert!(headers.to_ascii_lowercase().contains("cache-control: no-store"));
    let mut size = String::new();
    streamed.read_line(&mut size).unwrap();
    let mut first = vec![0; usize::from_str_radix(size.trim(), 16).unwrap()];
    streamed.read_exact(&mut first).unwrap();
    let first = String::from_utf8(first).unwrap();
    assert!(first.contains("<h1>Board &amp; more</h1>") && first.contains("Waiting for summary"));
    assert!(first.contains("<section class=\"card\"><h2>Board &amp; more</h2>"));
    assert!(first.contains("<section class=\"card\"><h2>Other</h2>"));
    assert!(first.contains(stylesheets[0].as_str()));
    assert!(first.contains(&format!(r#"<style data-tre-style="{}">.card {{ padding: 1rem; }}</style>"#, stylesheets[0])));
    assert!(first.contains(asset.as_str()));
    assert!(first.contains("?__tre_render=full&amp;q=Board%20%26%20more"));
    assert!(first.contains("<p data-tre-stream-fallback><a href="));
    assert!(!first.contains("data-tre-panel-ready"));

    let mut tail = String::new();
    streamed.read_to_string(&mut tail).unwrap();
    assert!(tail.contains("&lt;ready&gt; &amp; safe"));
    assert!(tail.contains("data-tre-panel-ready"));
    assert!(tail.contains("This section is temporarily unavailable."));
    assert!(!tail.contains("PRIVATE-UPSTREAM-ERROR"));

    for (url, header) in [
        ("/?__tre_render=full&q=Board%20%26%20more", ""),
        ("/?q=Board%20%26%20more", "X-Tre-Partial: 1\r\n"),
    ] {
        let mut full = String::new();
        request(url, header).read_to_string(&mut full).unwrap();
        assert!(full.contains("<h1>Board &amp; more</h1>"));
        assert!(full.contains("<p id=\"summary\">&lt;ready&gt; &amp; safe</p>"));
        assert!(!full.contains("Waiting for summary") && !full.contains("data-tre-panel"));
        assert!(!full.contains("data-tre-stream-fallback"));
        assert!(full.contains("This section is temporarily unavailable."));
    }
    drop(child);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn view_imports_report_project_resolution_and_authoring_errors() {
    let base = temp_dir("view-errors");
    let routes = base.join("routes");
    fs::create_dir(&routes).unwrap();
    fs::write(base.join("outside.view.tsx"), "export function Card() { return <p>Outside</p>; }").unwrap();
    let page = routes.join("index.tsx");
    let view = routes.join("card.view.tsx");
    for (specifier, contents, expected, location) in [
        ("./missing.view.tsx", "", "cannot resolve view", "index.tsx:"),
        ("../outside.view.tsx", "", "outside the route source root", "index.tsx:"),
        ("./card.view.tsx", "export function Other() { return <p>Other</p>; }",
            "does not export component `Card`", "index.tsx:"),
        ("./card.view.tsx", "import { Card as Again } from './card.view.tsx'; export function Card() { return <Again />; }",
            "circular view import", "card.view.tsx:"),
        ("./card.view.tsx", "export function Card() { return <button on:click={() => 1}>Click</button>; }",
            "event handler inside a view", "card.view.tsx:"),
        ("./card.view.tsx", "export function Card() { const title = 'State'; return <p>{title}</p>; }",
            "one return expression", "card.view.tsx:"),
        ("./card.view.tsx", "track(); export function Card() { return <p>Card</p>; }",
            "a view module may contain imports, types and exported view functions", "card.view.tsx:"),
    ] {
        fs::write(&view, contents).unwrap();
        fs::write(&page, format!(
            "import {{ Card }} from '{specifier}'; export default function Page() {{ return <Card />; }}"
        )).unwrap();
        let errors = tre_cli::check_project(&routes).unwrap_err();
        let diagnostic = errors.iter().map(|error| error.explain()).collect::<Vec<_>>().join("\n");
        assert!(diagnostic.contains("TRE-Q0104") && diagnostic.contains(expected) && diagnostic.contains(location), "{diagnostic}");
    }
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn maps_file_paths_to_giong_web_route_patterns() {
    let root = PathBuf::from("/app/routes");
    assert_eq!(route_pattern_from_path(&root, &root.join("index.tsx")), "/");
    assert_eq!(
        route_pattern_from_path(&root, &root.join("users/[id].tsx")),
        "/users/{id}"
    );
    assert_eq!(
        route_pattern_from_path(&root, &root.join("files/[...path].tsx")),
        "/files/{*path}"
    );
}

#[test]
fn builds_route_directory_into_manifest_and_qrl_assets() {
    let base = temp_dir("build");
    let src = base.join("routes");
    let out = base.join("dist");
    fs::create_dir_all(src.join("users")).unwrap();
    fs::write(
        src.join("index.tsx"),
        "export const Home = component$(() => { const n = useSignal(0); return <button onClick$={() => { n.value++; }}>{n.value}</button>; });",
    )
    .unwrap();
    fs::write(
        src.join("users/[id].tsx"),
        "export const User = component$(() => <div>user</div>);",
    )
    .unwrap();

    let artifact = build_project(&src, &out).expect("build");
    assert!(artifact.manifest.routes.contains_key("/"));
    assert!(artifact.manifest.routes.contains_key("/users/{id}"));
    assert!(out.join("tre-manifest.json").exists());
    assert!(out.join("tre-release.json").exists());
    for asset_path in artifact.assets.keys() {
        assert!(out.join(asset_path.trim_start_matches('/')).exists());
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn explains_tre_codes() {
    let doc = explain_code("TRE-Q0101").expect("Q0101");
    assert!(doc.contains("TRE-Q0101"));
    assert!(doc.contains("fix:"));
    assert!(explain_code("NOPE").is_none());
}

#[test]
fn generates_error_docs_and_tracks_mtimes() {
    let base = temp_dir("docs");
    let count = generate_error_docs(&base).expect("gen docs");
    assert_eq!(count, tre_core::TreCode::ALL.len());
    assert!(base.join("README.md").exists());
    assert!(base.join("TRE-Q0101.md").exists());

    let mtimes = snapshot_mtimes(&base).expect("mtimes");
    assert!(mtimes.is_empty()); // only .md files, no .ts/.tsx
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn build_rejects_duplicate_route_files_and_identical_parameter_shapes() {
    let base = temp_dir("duplicates");
    let routes = base.join("routes");
    let dist = base.join("dist");
    fs::create_dir_all(routes.join("users")).unwrap();
    let body = "export const Page = component$(() => <main>Route</main>);";

    for (first, second) in [
        ("users.tsx", "users/index.tsx"),
        ("users/[name].tsx", "users/[id].tsx"),
    ] {
        fs::write(routes.join(first), body).unwrap();
        fs::write(routes.join(second), body).unwrap();
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"))
            .arg("build").arg(&routes).arg(&dist).output().unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("TRE-Q0104") && error.contains("conflicting routes"));
        assert!(error.contains(first) && error.contains(second));
        assert!(!dist.join("tre-release.json").exists());
        fs::remove_file(routes.join(first)).unwrap();
        fs::remove_file(routes.join(second)).unwrap();
    }

    fs::remove_dir_all(base).unwrap();
}

#[test]
fn serve_rejects_corrupt_and_unsupported_releases_before_binding() {
    let base = temp_dir("invalid-release");
    let routes = base.join("routes");
    let dist = base.join("dist");
    fs::create_dir_all(&routes).unwrap();
    fs::write(routes.join("index.tsx"), "export const Page = component$(() => <main>Home</main>);").unwrap();
    build_project(&routes, &dist).unwrap();
    let path = dist.join("tre-release.json");
    let mut release: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    release["kernel_path"] = serde_json::json!("/_tre/kernel.js");
    let invalid_kernel = serde_json::to_vec(&release).unwrap();
    release["version"] = serde_json::json!(999);

    for (bytes, reason) in [
        (b"{".to_vec(), "malformed Tre release"),
        (invalid_kernel, "invalid versioned kernel path"),
        (serde_json::to_vec(&release).unwrap(), "unsupported Tre release version 999"),
    ] {
        fs::write(&path, bytes).unwrap();
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"))
            .arg("serve").arg(&dist).arg("invalid-address").output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(reason));
    }

    fs::remove_dir_all(base).unwrap();
}

#[test]
fn release_assets_are_deterministic_and_retained_across_rebuilds() {
    let base = temp_dir("versioned-assets");
    let routes = base.join("routes");
    let dist = base.join("dist");
    fs::create_dir_all(&routes).unwrap();
    let source = |step| format!(
        "export const C = component$(() => {{ const n = useSignal(0); return <button onClick$={{() => {{ n.value += {step}; }}}}>{{n.value}}</button>; }});"
    );
    let page = routes.join("index.tsx");
    fs::write(&page, source(1)).unwrap();
    let first = build_project(&routes, &dist).unwrap();
    let next = build_project(&routes, &dist).unwrap();
    assert_eq!(first.assets, next.assets);
    fs::write(&page, source(2)).unwrap();
    let changed = build_project(&routes, &dist).unwrap();
    assert!(first.assets.keys().all(|path| !changed.assets.contains_key(path)));
    assert!(changed.assets.keys().all(|path| path.starts_with("/_tre/releases/")));
    let kernel = changed.assets.iter().find(|(path, _)| path.ends_with("/kernel.js")).unwrap();
    let kernel_code = std::str::from_utf8(kernel.1).unwrap();
    assert!(kernel_code.contains(tre_bundler::PAGE_QRL_REGISTRY_ID));
    assert!(kernel_code.contains("decodeSnapshot"));
    assert!(!kernel_code.contains("encodeSnapshot"));
    assert!(!kernel_code.contains("TextEncoder"));
    for chunk in changed.manifest.chunks.values().filter(|chunk| chunk.is_interactive) {
        assert!(!kernel_code.contains(&chunk.path));
        let handler = std::str::from_utf8(&changed.assets[&chunk.path]).unwrap();
        assert!(handler.contains("./kernel.js"));
    }
    for (path, bytes) in first.assets {
        assert_eq!(fs::read(dist.join(path.trim_start_matches('/'))).unwrap(), bytes);
    }
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn custom_release_requires_a_native_handler_before_listening() {
    let base = temp_dir("unbound-loader");
    let routes = base.join("routes");
    let dist = base.join("dist");
    fs::create_dir_all(&routes).unwrap();
    fs::write(routes.join("index.tsx"), r#"
        export const loader = routeLoader$(() => {});
        export const Page = component$((props) => <main>{props.title}</main>);
    "#).unwrap();
    build_project(&routes, &dist).unwrap();
    let error = tre_cli::run_release_server(&dist, "invalid-address").unwrap_err();
    assert!(error.to_string().contains("unbound loader or action"));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn serves_layouts_dynamic_loaders_and_actions_in_dev_and_release() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn http_send(addr: &str, raw: &str) -> Vec<u8> {
        let mut stream = TcpStream::connect(addr).expect("connect tre serve");
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).unwrap();
        buf
    }

    fn start(mode: &str, root: &std::path::Path) -> (ChildGuard, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        drop(listener);
        let mut guard = ChildGuard(
            std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"))
                .arg(mode).arg(root).arg(&addr)
                .env("TRE_WORKERS", "1")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn().expect("spawn tre"),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if TcpStream::connect(&addr).is_ok() {
                return (guard, addr);
            }
            if let Some(status) = guard.0.try_wait().unwrap() {
                let mut error = String::new();
                if let Some(mut stderr) = guard.0.stderr.take() {
                    let _ = stderr.read_to_string(&mut error);
                }
                panic!("tre {mode} exited early ({status}): {error}");
            }
            assert!(Instant::now() < deadline, "tre {mode} failed to bind");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    let base = temp_dir("layouts-js-runtime");
    let routes = base.join("routes");
    let dist = base.join("dist");
    fs::create_dir_all(routes.join("admin/users")).unwrap();
    fs::write(routes.join("layout.css"), ".shell::before { content: 'Đơn hàng'; }").unwrap();
    fs::write(routes.join("admin/users.css"), ".admin { color: navy; }").unwrap();

    fs::write(
        routes.join("layout.tsx"),
        "import './layout.css'; export const RootLayout = component$(() => <div class=\"shell\"><header>TreApp</header><Slot /></div>);",
    ).unwrap();
    fs::write(
        routes.join("admin/_layout.tsx"),
        "export const AdminLayout = component$(() => <section class=\"admin\"><aside>Nav</aside><Slot /></section>);",
    ).unwrap();
    fs::write(
        routes.join("admin/users.tsx"),
        r#"
        import './users.css';
        export const load = routeLoader$(({ query }: { query: { role?: string } }) => ({
            role: query.role || "member",
            items: [{ name: "Linh" }],
        }));
        export const act = routeAction$(({ fields }: { fields: { name?: string } }) => {
            if (!fields.name) return { status: 422, role: "guest", error: "Missing name", items: [] };
            return { redirect: "/admin/users?role=saved" };
        });
        export const Users = component$((props: { role: string; error?: string; items: Array<{ name: string }> }) => (
            <main>
                <h1>Role: {props.role}</h1>
                {props.error && <p role="alert">{props.error}</p>}
                <ul>{props.items.map((u) => <li>{u.name}</li>)}</ul>
            </main>
        ));
        "#,
    ).unwrap();
    fs::write(
        routes.join("index.tsx"),
        &format!(
            "export const Home = component$(() => {{ const n = useSignal(0); return <main data-pad=\"{}\"><button onClick$={{() => {{ n.value++; }}}}>{{n.value}}</button></main>; }});",
            "tre-".repeat(400)
        ),
    ).unwrap();
    fs::write(routes.join("admin/users/[name].tsx"), r#"
        export const load = routeLoader$(({ params }) => ({ name: params.name }));
        export const act = routeAction$(({ params }) => ({ status: 422, name: params.name }));
        export const Detail = component$((props) => <main><h1>{props.name}</h1></main>);
    "#).unwrap();

    let artifact = build_project(&routes, &dist).expect("build project with layouts and js handlers");
    assert!(artifact.manifest.routes.contains_key("/"));
    assert!(artifact.manifest.routes.contains_key("/admin/users"));
    assert!(!artifact.manifest.routes.contains_key("/layout"));
    assert!(!artifact.manifest.routes.contains_key("/admin/_layout"));
    let home_styles = &artifact.manifest.routes["/"].stylesheets;
    let admin_styles = &artifact.manifest.routes["/admin/users"].stylesheets;
    assert_eq!(home_styles.len(), 1);
    assert_eq!(admin_styles.len(), 2);
    assert_eq!(home_styles[0], admin_styles[0]);

    let (release, addr) = start("serve", &dist);

    // 1. Nested layouts + security headers + ETag on static `/`
    let home_raw = http_send(&addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"));
    let home_str = String::from_utf8_lossy(&home_raw);
    assert!(home_str.starts_with("HTTP/1.1 200"));
    assert!(home_str.contains("x-content-type-options: nosniff"));
    assert!(home_str.contains("<div class=\"shell\"><header>TreApp</header><main data-pad="));
    assert!(home_str.contains(&format!(r#"<link rel="stylesheet" href="{}" data-tre-style>"#, home_styles[0])));
    let stylesheet = http_send(&addr, &format!("GET {} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n", home_styles[0]));
    let stylesheet = String::from_utf8_lossy(&stylesheet);
    assert!(stylesheet.contains("content-type: text/css; charset=utf-8"));
    assert!(stylesheet.ends_with(".shell::before { content: 'Đơn hàng'; }"));
    let etag = home_str
        .lines()
        .find_map(|l| l.strip_prefix("etag: "))
        .expect("static etag header")
        .trim()
        .to_string();

    let not_mod = http_send(
        &addr,
        &format!("GET / HTTP/1.1\r\nHost: {addr}\r\nIf-None-Match: {etag}\r\nConnection: close\r\n\r\n"),
    );
    assert!(String::from_utf8_lossy(&not_mod).starts_with("HTTP/1.1 304"));

    // 2. Gzip pre-compressed asset + gzip HTML for Accept-Encoding: gzip
    let gz_home = http_send(
        &addr,
        &format!("GET / HTTP/1.1\r\nHost: {addr}\r\nAccept-Encoding: gzip, deflate\r\nConnection: close\r\n\r\n"),
    );
    let split = gz_home.windows(4).position(|w| w == b"\r\n\r\n").expect("http header split");
    let gz_headers = String::from_utf8_lossy(&gz_home[..split]);
    assert!(gz_headers.contains("content-encoding: gzip"));
    assert_eq!(&gz_home[split + 4..split + 7], &[0x1f, 0x8b, 0x08]);
    let gzip_etag = gz_headers.lines().find_map(|line| line.strip_prefix("etag: ")).unwrap().trim();
    assert_ne!(gzip_etag, etag);
    let identity = http_send(&addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\nAccept-Encoding: *;q=0.9, gzip;q=0\r\nIf-None-Match: {gzip_etag}\r\nConnection: close\r\n\r\n"));
    let identity = String::from_utf8(identity).unwrap();
    assert!(identity.starts_with("HTTP/1.1 200"));
    assert!(!identity.contains("content-encoding: gzip"));
    let gzip_cached = http_send(&addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\nAccept-Encoding: gzip\r\nIf-None-Match: {gzip_etag}\r\nConnection: close\r\n\r\n"));
    assert!(String::from_utf8(gzip_cached).unwrap().starts_with("HTTP/1.1 304"));
    let ready = http_send(&addr, &format!("GET /_tre/ready HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"));
    assert!(String::from_utf8(ready).unwrap().starts_with("HTTP/1.1 200"));

    // 3. Pure TSX QuickJS routeLoader$ + double nested layouts
    let admin_raw = http_send(
        &addr,
        &format!("GET /admin/users?role=owner HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
    );
    let admin_html = String::from_utf8_lossy(&admin_raw);
    assert!(admin_html.starts_with("HTTP/1.1 200"));
    assert!(admin_html.contains("<div class=\"shell\"><header>TreApp</header><section class=\"admin\"><aside>Nav</aside><main><h1>Role: owner</h1><ul><li>Linh</li></ul></main></section></div>"), "admin_html={admin_html}");

    // 4. Pure TSX QuickJS routeAction$ validation 422 & 303 redirect
    let bad_post = format!(
        "POST /admin/users HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let bad_res = String::from_utf8_lossy(&http_send(&addr, &bad_post)).into_owned();
    assert!(bad_res.starts_with("HTTP/1.1 422"));
    assert!(bad_res.contains("<p role=\"alert\">Missing name</p>"));

    let body = "name=Quang";
    let ok_post = format!(
        "POST /admin/users HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let ok_res = String::from_utf8_lossy(&http_send(&addr, &ok_post)).into_owned();
    assert!(ok_res.starts_with("HTTP/1.1 303"));
    assert!(ok_res.contains("location: /admin/users?role=saved"));

    let (dev, dev_addr) = start("dev", &routes);
    for addr in [&addr, &dev_addr] {
        let page = http_send(addr, &format!("GET /admin/users/Linh HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"));
        let page = String::from_utf8_lossy(&page);
        assert!(page.starts_with("HTTP/1.1 200"));
        assert!(page.contains("<aside>Nav</aside><main><h1>Linh</h1>"));
        let post = http_send(addr, &format!(
            "POST /admin/users/Linh HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ));
        let post = String::from_utf8_lossy(&post);
        assert!(post.starts_with("HTTP/1.1 422"));
        assert!(post.contains("<h1>Linh</h1>"));
    }
    drop(dev);
    drop(release);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn serves_giong_first_tsx_routes_async_handlers_live_and_optional_postgres() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn http_send(addr: &str, raw: &str) -> Vec<u8> {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).unwrap();
        buf
    }

    let base = temp_dir("giong-first-e2e");
    let routes = base.join("routes");
    let dist = base.join("dist");
    fs::create_dir_all(&routes).unwrap();

    fs::write(
        routes.join("index.tsx"),
        r#"
export async function get(ctx: GiongCtx) {
    return {
        heading: "Giong First",
        note: ctx.query.note || "",
        error: "",
        tasks: [{ id: "1", title: "Zero-JS AOT" }],
    };
}

export async function post(ctx: GiongCtx) {
    const title = ctx.form.text("title", { min: 1, max: 80 });
    await ctx.live.publish("board:online", "99");
    return ctx.redirect("/?note=" + encodeURIComponent(title));
}

export const mcp = tool("board_ping", {
    description: "Ping board",
    schema: { note: "string" },
    run: async (ctx, input) => {
        if (!input.note) throw new Error("note required");
        await ctx.live.publish("board:online", input.note);
        return { route: ctx.route, note: input.note };
    },
});

export default function Board(props: { heading: string; note?: string; error?: string; tasks: Array<{ id: string; title: string }> }) {
    const count = signal(7);
    const locked = signal(false);
    const online = live("board:online", "1");
    return (
        <main>
            <h1>{props.heading} ({online})</h1>
            {props.note && <p id="note">{props.note}</p>}
            {props.error && <p role="alert">{props.error}</p>}
            <form method="post" tre:enhance>
                <input name="title" />
                <button bind:disabled={locked} on:click={() => { count.value++; }}>{count}</button>
            </form>
            <ul>
                {props.tasks.map((t) => (
                    <li key={t.id}><a href={`/tasks/${t.id}`} tre:nav>{t.title}</a></li>
                ))}
            </ul>
        </main>
    );
}
"#,
    ).unwrap();

    // Also include a PostgreSQL route exercised when TRE_TEST_DATABASE_URL is configured.
    fs::write(
        routes.join("db.tsx"),
        r#"
export async function get(ctx: GiongCtx) {
    const rows = await ctx.pg.query(
        "SELECT 1::int4 AS n, $1::text AS status FROM pg_sleep(0.02)", [ctx.query.note || "ok"]);
    return { rows };
}

export const mcp = tool("board_pg_echo", {
    run: async (ctx, input) => {
        return await ctx.pg.queryOne("SELECT $1::text AS note FROM pg_sleep(0.02)", [input.note]);
    },
});

export default function DbCheck(props: { rows: Array<{ n: string; status: string }> }) {
    return <ul>{props.rows.map((r) => <li>{r.n}:{r.status}</li>)}</ul>;
}
"#,
    ).unwrap();

    let artifact = build_project(&routes, &dist).expect("build giong-first");
    assert!(artifact.manifest.routes["/"].has_loader);
    assert!(artifact.manifest.routes["/"].has_action);
    assert_eq!(artifact.manifest.routes["/"].live_topics, vec!["board:online"]);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mcp_addr = mcp_listener.local_addr().unwrap().to_string();
    drop(listener);
    drop(mcp_listener);

    let token = "tre-cli-test-token-12345";
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"));
    cmd.arg("serve").arg(&dist).arg(&addr).env("TRE_WORKERS", "1")
        .env("TRE_MCP_ADDR", &mcp_addr).env("TRE_MCP_TOKEN", token);
    let has_pg = std::env::var("TRE_TEST_DATABASE_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .map(|url| {
            cmd.env("TRE_DATABASE_URL", url);
        })
        .is_some();
    let mut guard = ChildGuard(
        cmd.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tre serve"),
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(&addr).is_err() {
        if let Some(status) = guard.0.try_wait().unwrap() {
            let mut err = String::new();
            if let Some(mut stderr) = guard.0.stderr.take() {
                let _ = stderr.read_to_string(&mut err);
            }
            panic!("tre serve exited early ({status}): {err}");
        }
        assert!(Instant::now() < deadline, "tre serve failed to bind");
        std::thread::sleep(Duration::from_millis(25));
    }

    let get_res = String::from_utf8_lossy(&http_send(
        &addr,
        &format!("GET / HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
    )).into_owned();
    assert!(get_res.starts_with("HTTP/1.1 200"));
    assert!(get_res.contains("<span tre:live=\"board:online\">1</span>"));
    assert!(get_res.contains("<span tre:t=\"0\">7</span>"));
    assert!(get_res.contains("tre:a=\"1:disabled\""));
    assert!(get_res.contains("tre:on=\"click:"));
    assert!(get_res.contains("<a href=\"/tasks/1\" tre:nav>Zero-JS AOT</a>"));
    assert!(get_res.contains("<meta name=\"tre-release\" content=\"/_tre/releases/"));
    assert!(get_res.contains("/enhance.js\";(tre.bootEnhancement||tre.bootLive)(document)"));

    let bad_post = String::from_utf8_lossy(&http_send(
        &addr,
        &format!("POST / HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 9\r\nConnection: close\r\n\r\ntitle=+++"),
    )).into_owned();
    assert!(bad_post.starts_with("HTTP/1.1 422"));
    assert!(bad_post.contains("<p role=\"alert\">Invalid field"), "{bad_post}");

    let bad_post_json = String::from_utf8_lossy(&http_send(
        &addr,
        &format!("POST / HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nAccept: application/json\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 9\r\nConnection: close\r\n\r\ntitle=+++"),
    )).into_owned();
    assert!(bad_post_json.starts_with("HTTP/1.1 422"));
    assert!(bad_post_json.contains("application/problem+json"), "{bad_post_json}");

    let ok_body = "title=Ship+Giong";
    let ok_post = String::from_utf8_lossy(&http_send(
        &addr,
        &format!(
            "POST / HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok_body}",
            ok_body.len()
        ),
    )).into_owned();
    assert!(ok_post.starts_with("HTTP/1.1 303"));
    assert!(ok_post.contains("location: /?note=Ship%20Giong"));

    let note_res = String::from_utf8_lossy(&http_send(
        &addr,
        &format!("GET /?note=Ship%20Giong HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
    )).into_owned();
    assert!(note_res.starts_with("HTTP/1.1 200"));
    assert!(note_res.contains("<p id=\"note\">Ship Giong</p>"), "{note_res}");

    let call_mcp = |method, params: serde_json::Value, authenticated| {
        let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
        let auth = if authenticated { format!("Authorization: Bearer {token}\r\n") } else { String::new() };
        String::from_utf8(http_send(&mcp_addr, &format!(
            "POST /mcp HTTP/1.1\r\nHost: {mcp_addr}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len(),
        ))).unwrap()
    };
    let mcp_json = |method, params| -> serde_json::Value {
        let response = call_mcp(method, params, true);
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    use serde_json::json;
    assert!(call_mcp("tools/list", json!({}), false).starts_with("HTTP/1.1 401"));
    let listed = mcp_json("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "overview"));
    assert!(tools.iter().any(|tool| {
        tool["name"] == "board_ping"
            && tool["description"] == "Ping board"
            && tool["inputSchema"]["properties"]["note"]["type"] == "string"
    }));
    let ping = mcp_json("tools/call", json!({ "name": "board_ping", "arguments": { "note": "from MCP" } }));
    assert_eq!(ping["result"]["structuredContent"], json!({ "route": "/", "note": "from MCP" }));
    let failure = mcp_json("tools/call", json!({ "name": "board_ping" }));
    assert_eq!(failure["result"]["isError"], true);
    assert!(failure["result"]["content"][0]["text"].as_str().unwrap().contains("note required"));
    let invalid = mcp_json("tools/call", json!({ "name": "board_ping", "arguments": [] }));
    assert_eq!(invalid["error"]["code"], -32602);

    if has_pg {
        let pg_res = String::from_utf8_lossy(&http_send(
            &addr,
            &format!("GET /db HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
        )).into_owned();
        assert!(pg_res.starts_with("HTTP/1.1 200"), "pg_res={pg_res}");
        assert!(pg_res.contains("<li>1:ok</li>"), "pg_res={pg_res}");
        std::thread::scope(|scope| {
            let reqs: Vec<_> = (0..8).map(|index| {
                let addr = &addr;
                scope.spawn(move || {
                    let response = http_send(addr, &format!(
                        "GET /db?note=req-{index} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n",
                    ));
                    let response = String::from_utf8_lossy(&response);
                    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
                    assert!(response.contains(&format!("<li>1:req-{index}</li>")), "{response}");
                })
            }).collect();
            let pg_tool = mcp_json("tools/call", json!({ "name": "board_pg_echo", "arguments": { "note": "via pg" } }));
            assert_eq!(pg_tool["result"]["structuredContent"], json!({ "note": "via pg" }));
            for req in reqs {
                req.join().unwrap();
            }
        });
    }

    drop(guard);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn check_rejects_duplicate_mcp_tools_and_builds_giong_first_example() {
    let dup = temp_dir("dup-mcp");
    fs::create_dir_all(&dup).unwrap();
    fs::write(
        dup.join("a.tsx"),
        r#"export const mcp = tool("dup_tool", { run: async () => ({ ok: true }) }); export default function A() { return <p>A</p>; }"#,
    ).unwrap();
    fs::write(
        dup.join("b.tsx"),
        r#"export const mcp = tool("dup_tool", { run: async () => ({ ok: true }) }); export default function B() { return <p>B</p>; }"#,
    ).unwrap();
    let errs = tre_cli::check_project(&dup).unwrap_err();
    assert!(errs.iter().any(|e| e.code == tre_core::TreCode::Q0501));
    let _ = fs::remove_dir_all(&dup);

    let example_routes = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/tre-demo/giong-first/routes");
    let dist = temp_dir("giong-first-example-dist");
    let artifact = build_project(&example_routes, &dist).expect("build giong-first example");
    assert!(artifact.manifest.routes.contains_key("/"));
    assert!(artifact.manifest.routes.contains_key("/tasks/{id}"));
    let _ = fs::remove_dir_all(&dist);
}

#[test]
fn inline_style_delivery_is_compiled_versioned_bounded_and_validated() {
    use tre_cli::{build_project_with_style_delivery, StyleDelivery};
    let base = temp_dir("inline-css-plan");
    let routes = base.join("routes");
    fs::create_dir_all(&routes).unwrap();
    let safe = ".card { color: red; } @media (width < 0px) { .card { color: blue; } }";
    // The safe fixture intentionally contains no raw "<": range syntax is
    // conservatively kept external because of HTML raw-text parsing.
    fs::write(routes.join("small.css"), ".card { color: red; }").unwrap();
    fs::write(routes.join("complex.css"), safe).unwrap();
    fs::write(routes.join("index.tsx"), r#"
        import "./small.css";
        import "./complex.css";
        export default function Page() { return <main class="card">Hello</main>; }
    "#).unwrap();
    let inline = build_project(&routes, &base.join("inline")).unwrap();
    let external = build_project_with_style_delivery(&routes, &base.join("external"), StyleDelivery::External).unwrap();
    let route = &inline.manifest.routes["/"];
    assert_eq!(route.stylesheets.len(), 2);
    assert_eq!(route.inline_styles.len(), 1);
    let style = &route.inline_styles[0];
    assert_eq!(inline.assets[&style.path].as_slice(), b".card { color: red; }");
    assert_eq!(style.csp_sha256, tre_bundler::style_delivery::css_csp_hash(&inline.assets[&style.path]));
    assert!(external.manifest.routes["/"].inline_styles.is_empty());
    assert!(inline.assets.keys().all(|path| !external.assets.contains_key(path)));
    let repeat = build_project(&routes, &base.join("repeat")).unwrap();
    assert_eq!(inline.manifest, repeat.manifest);
    assert_eq!(inline.assets, repeat.assets);
    let path = base.join("inline/tre-release.json");
    let mut release: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(release["version"], 5);
    release["bundle"]["manifest"]["routes"]["/"]["inline_styles"][0]["csp_sha256"] = serde_json::json!("sha256-invalid");
    fs::write(&path, serde_json::to_vec(&release).unwrap()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"))
        .arg("serve").arg(base.join("inline")).arg("invalid-address").output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid inline stylesheet plan"));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn bundled_form_sugar_wires_accessibility_and_keeps_repeated_drafts_with_their_row() {
    use std::collections::BTreeMap;
    use tre_core::{ContainerId, QrlId};
    use tre_ssr::{render_aot_component, AotRenderContext, HtmlWriter};

    let routes = temp_dir("form-sugar");
    let path = routes.join("index.tsx");
    let source = r#"
import { Card as Panel, Form, Field, Button } from "@tre/ui";
export async function get() { return { rows: [{ id: "b" }, { id: "a" }] }; }
export async function post() { return { status: 422 }; }
export default function Page(props) {
  return <Panel title="Write a note">
    <Button>Outside</Button>
    {props.rows.map(row => <Form formKey={row.id}>
      <Field name="title" label="Title" required />
      <Field name="body" label="Body" as="textarea" />
      <Button>Save</Button>
    </Form>)}
  </Panel>;
}
"#;
    fs::write(&path, source).unwrap();
    let compiled = tre_cli::check_project(&routes).unwrap();
    let page = &compiled[0].output.aot_components[0];
    let mut ctx = AotRenderContext::default();
    ctx.lists.insert("props.rows".into(), ["b", "a"].into_iter().map(|id| {
        BTreeMap::from([("id".into(), id.into())])
    }).collect());
    let row = QrlId::from_symbol("form-key", "a");
    let form = format!("tre-{}-2-r{}", page.qrl_id, &row.as_str()[2..]);
    ctx.dynamics.insert(format!("form.{form}.draft.title"), "<draft & safe>".into());
    ctx.dynamics.insert(format!("form.{form}.draft.body"), "0".into());
    ctx.dynamics.insert(format!("form.{form}.errors.title"), "Enter a title".into());
    let mut writer = HtmlWriter::new();
    render_aot_component(page, &ContainerId::new("notes"), &ctx, &mut writer).unwrap();
    let html = String::from_utf8(writer.into_bytes()).unwrap();
    let (before, own) = html.split_once(&format!("<form class=\"tre-ui-form\" id=\"{form}\"")).unwrap();
    assert!(!before.contains("draft &amp; safe"));
    assert!(before.contains("type=\"button\">Outside"));
    assert!(before.contains("type=\"submit\">Save"));
    assert!(own.contains("value=\"&lt;draft &amp; safe&gt;\""));
    assert!(own.contains("aria-invalid=\"true\""));
    assert!(own.contains(">0</textarea>"));
    assert!(own.contains(">Enter a title</p>"));
    let heading = format!("tre-{}-1", page.qrl_id);
    assert!(before.contains(&format!("<h2 id=\"{heading}\">Write a note")));
    assert!(own.contains(&format!("aria-labelledby=\"{heading}\"")));

    fs::write(&path, source.replace(" formKey={row.id}", "")).unwrap();
    let errors = tre_cli::check_project(&routes).unwrap_err();
    assert!(errors.iter().any(|error| error.what.contains("provide a stable formKey")));
}

#[test]
fn doctor_no_js_requires_a_native_post_destination() {
    let routes = temp_dir("doctor");
    fs::write(routes.join("index.tsx"), r#"
import { Form, Button } from "@tre/ui";
export default function Page() { return <Form><Button>Save</Button></Form>; }
"#).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tre-cli"))
        .args(["doctor", "--no-js"]).arg(routes).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("same-route POST requires an exported post handler"));
}

#[test]
fn headless_routes_ship_a_small_optional_enhancer_and_no_theme() {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/headless/test/routes");
    let bundle = build_project(&source, &temp_dir("headless-assets")).unwrap();
    let (_, enhancement) = bundle.assets.iter().find(|(path, _)| path.ends_with("/headless.js")).unwrap();
    assert!(!enhancement.is_empty());
    assert!(tre_bundler::gzip_bytes(enhancement).len() < 1500);
    assert!(!bundle.assets.keys().any(|path| path.ends_with(".css")));
}

#[test]
fn live_region_manifest_and_browser_asset_are_validated() {
    let routes = temp_dir("live-regions");
    let path = routes.join("index.tsx");
    fs::write(&path, r#"
import { LiveRegion } from "@tre/live";
export default function Page() {
    return <main><LiveRegion id="tasks" topic="board:main" fallbackRefresh={30}><p>Ready</p></LiveRegion></main>;
}
"#).unwrap();
    let release = build_project(&routes, &temp_dir("live-region-output")).unwrap();
    let region = &release.manifest.live_regions[0];
    assert_eq!((&*region.id, &*region.topic, &*region.route, region.fallback_refresh),
        ("tasks", "board:main", "/", Some(30)));
    let (_, asset) = release.assets.iter().find(|(path, _)| path.ends_with("/regions.js")).unwrap();
    assert!(!asset.is_empty() && tre_bundler::gzip_bytes(asset).len() < 1000);

    let content = fs::read_to_string(&path).unwrap().replace("<p>Ready</p>", "<form method='post' />");
    fs::write(&path, content).unwrap();
    assert!(tre_cli::check_project(&routes).unwrap_err().iter().any(|e| e.what.contains("read-only")));
}
