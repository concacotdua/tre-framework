use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct App {
    child: Child,
    addr: String,
    files: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.files);
    }
}

impl App {
    fn start(name: &str, database_url: &str, route: &str) -> Self {
        Self::start_with_plan(name, database_url, route, None)
    }

    fn start_with_plan(name: &str, database_url: &str, route: &str, mode: Option<&str>) -> Self {
        Self::start_configured(name, database_url, route, mode, "2", "32")
    }

    fn start_configured(name: &str, database_url: &str, route: &str, mode: Option<&str>, workers: &str, capacity: &str) -> Self {
        let files = std::env::temp_dir().join(format!("tre-db-deadline-{}-{name}", std::process::id()));
        let routes = files.join("routes");
        let dist = files.join("dist");
        std::fs::create_dir_all(&routes).unwrap();
        std::fs::write(routes.join("index.tsx"), route).unwrap();
        tre_cli::build_project(&routes, &dist).unwrap();

        let startup_log = files.join("serve.log");
        let mut command = Command::new(env!("CARGO_BIN_EXE_tre-cli"));
        command.arg("serve").arg(&dist).arg("127.0.0.1:0")
            .env("TRE_DATABASE_URL", database_url)
            .env("TRE_REQUIRE_DATABASE", "1")
            .env("TRE_WORKERS", workers)
            .env("TRE_MAX_PENDING_LOADERS_PER_WORKER", capacity)
            .env("TRE_DB_POOL_PER_WORKER", "1")
            .env_remove("TRE_MCP_ADDR")
            .stdin(Stdio::null())
            .stderr(std::fs::File::create(&startup_log).unwrap());
        if let Some(mode) = mode {
            command.env("TRE_LOADER_PLAN", mode);
        }
        let child = command.spawn().unwrap();
        let mut app = Self { child, addr: String::new(), files };
        let worker_count = workers.parse::<usize>().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let log = std::fs::read_to_string(&startup_log).unwrap();
            assert!(app.child.try_wait().unwrap().is_none(), "tre serve exited early:\n{log}");
            let addresses: Vec<SocketAddr> = log.lines()
                .filter(|line| line.starts_with("[tre serve] worker="))
                .filter_map(|line| line.split_once(" listening on http://"))
                .filter_map(|(_, address)| address.split_once(" spin_us="))
                .map(|(address, _)| address.parse().unwrap())
                .collect();
            if addresses.len() == worker_count {
                let address = addresses[0];
                assert!(address.port() != 0 && addresses.iter().all(|bound| *bound == address));
                app.addr = address.to_string();
                return app;
            }
            assert!(Instant::now() < deadline, "tre serve failed to listen:\n{log}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn request(&self, path: &str, post: bool) -> (Duration, String) {
        let start = Instant::now();
        let mut connection = TcpStream::connect(&self.addr).unwrap();
        connection.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let body = "title=deadline-test";
        let header = if post {
            format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}", addr=self.addr, len=body.len())
        } else {
            format!("GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", self.addr)
        };
        connection.write_all(header.as_bytes()).unwrap();
        let mut response = String::new();
        connection.read_to_string(&mut response).unwrap();
        (start.elapsed(), response)
    }
}

fn assert_deadline(result: (Duration, String)) {
    let (elapsed, response) = result;
    assert!(elapsed < Duration::from_secs(2), "request took {elapsed:?}: {response}");
    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    assert!(response.contains("TRE-Q0304"), "{response}");
    assert!(response.contains("cache-control: no-store"), "{response}");
}

#[test]
fn a_silent_postgres_socket_returns_503_under_mixed_read_write_load() {
    // Accepts TCP connections in the kernel, but never completes the PG
    // handshake. This exercises dial/handshake and queued pool waiters.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("postgresql://probe@{}/probe?sslmode=disable", silent.local_addr().unwrap());
    let app = App::start("silent", &url, r#"
        export async function get(ctx) { return await ctx.pg.queryOne("SELECT 1 AS value"); }
        export async function post(ctx) {
            await ctx.pg.execute("INSERT INTO notes (title) VALUES ($1)", [ctx.form.text("title")]);
            return ctx.redirect("/");
        }
        export default function Page(props) { return <main>{props.value}</main>; }
    "#);
    std::thread::scope(|scope| {
        let app = &app;
        let mut requests = Vec::new();
        for i in 0..50 {
            requests.push(scope.spawn(move || app.request("/", i % 5 == 0)));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.request("/_tre/health", false).1.starts_with("HTTP/1.1 200"));
        let (elapsed, readiness) = app.request("/_tre/ready", false);
        assert!(elapsed < Duration::from_secs(2) && readiness.starts_with("HTTP/1.1 503"),
            "readiness took {elapsed:?}: {readiness}");
        for request in requests {
            assert_deadline(request.join().unwrap());
        }
    });
    silent.set_nonblocking(true).unwrap();
    assert!(silent.accept().is_ok(), "Tre never reached the stalled PostgreSQL socket");
}

#[test]
fn committed_write_is_not_replayed_when_the_action_times_out() {
    let Ok(url) = std::env::var("TRE_TEST_DATABASE_URL") else { return };
    let config = tre_router::postgres::Config::from_url(&url).unwrap();
    let table = format!("tre_deadline_regression_{}", std::process::id());
    let database = |sql: String| {
        giong::block_on(async {
            let client = tre_router::postgres::Client::connect(&config).await.unwrap();
            client.query(&sql, &[]).await.unwrap()
        })
    };
    database(format!("CREATE TABLE {table} (title text NOT NULL)"));
    let app = App::start("commit", &url, &format!(r#"
        export async function get(ctx) {{
            await ctx.pg.query("SELECT 1 AS done FROM pg_sleep(0.65)");
            return await ctx.pg.queryOne("SELECT 1 AS value FROM pg_sleep(0.65)");
        }}
        export async function post(ctx) {{
            await ctx.pg.execute("INSERT INTO {table} (title) VALUES ($1)", [ctx.form.text("title")]);
            await ctx.pg.query("SELECT 1 AS done FROM pg_sleep(3)");
            return ctx.redirect("/");
        }}
        export default function Page(props) {{ return <main>{{props.value}}</main>; }}
    "#));
    assert_deadline(app.request("/", false));
    assert_deadline(app.request("/", true));

    let read_count = || database(format!("SELECT count(*) FROM {table}"))[0].get::<i64>(0).unwrap();
    assert_eq!(read_count(), 1, "write must have committed before the failure response");
    std::thread::sleep(Duration::from_millis(2200));
    assert_eq!(read_count(), 1, "Tre must not replay a possibly committed POST");
    drop(app);
    database(format!("DROP TABLE {table}"));
}

#[test]
fn postgres_rows_keep_their_js_types_and_column_order() {
    let Ok(url) = std::env::var("TRE_TEST_DATABASE_URL") else { return };
    let app = App::start("pg-bridge", &url, r#"
        export async function get(ctx) {
            const text = "Gióng \"\\\n";
            const rows = await ctx.pg.query(`
                SELECT 'old'::text AS z, $1::text AS text, NULL::text AS a,
                       true AS flag, 'Infinity'::float8 AS inf, 3.25::float8 AS num,
                       '{"nested":[1,null]}'::jsonb AS doc, decode('01fe','hex') AS bytes,
                       'new'::text AS z, 'own'::text AS "__proto__"`, [text]);
            const row = rows[0];
            const first = await ctx.pg.queryOne("SELECT n FROM (VALUES (11), (22)) AS values(n) ORDER BY n");
            const missing = await ctx.pg.queryOne("SELECT 1 AS n WHERE false");
            const ok = Object.keys(row).join(",") === "__proto__,a,bytes,doc,flag,inf,num,text,z"
                && Object.getPrototypeOf(row) === Object.prototype && row.__proto__ === "own"
                && row.a === null && row.inf === null && row.flag === true && row.num === 3.25
                && row.text === text && row.z === "new" && row.bytes === "\\x01fe"
                && row.doc.nested[0] === 1 && row.doc.nested[1] === null
                && first.n === 11 && missing === null;
            return { result: ok ? "pg-bridge-ok" : "pg-bridge-bad" };
        }
        export default function Page(props) { return <main>{props.result}</main>; }
    "#);
    let (_, response) = app.request("/", false);
    assert!(response.starts_with("HTTP/1.1 200") && response.contains("pg-bridge-ok"), "{response}");
}

#[test]
fn compiled_read_loader_matches_the_promise_runner() {
    let Ok(url) = std::env::var("TRE_TEST_DATABASE_URL") else { return };
    let source = r#"
        export async function get(ctx) {
            const q = (ctx.query.q ?? "").trim().slice(0, 64);
            if (!/^[a-zà-ỹ]*$/.test(q)) throw Object.assign(new Error("Invalid query"), { status: 404 });
            const rows = await ctx.pg.query("SELECT $1::text AS value, 'old'::text AS dup, 'new'::text AS dup", [q]);
            const detail = await ctx.pg.queryOne("SELECT 42 AS n");
            if (!detail) throw Object.assign(new Error("Missing"), { status: 404 });
            return { q, rows, n: detail.n, message: rows.length ? "ready" : "empty" };
        }
        export default function Page(props) {
            return <main><p>{props.q}</p><p>{props.n}</p><p>{props.message}</p>
                <ul>{props.rows.map(row => <li>{row.value} {row.dup}</li>)}</ul>
            </main>;
        }
    "#;
    let planned = App::start_with_plan("plan", &url, source, Some("1"));
    let compatible = App::start_with_plan("promise", &url, source, Some("0"));
    let release: serde_json::Value = serde_json::from_slice(
        &std::fs::read(planned.files.join("dist/tre-release.json")).unwrap()
    ).unwrap();
    assert!(tre_compiler::loader_plan::compile_read_loader(release["js_loaders"]["/"].as_str().unwrap()).is_some());
    for path in ["/?q=%20tre%20", "/?q=c%C3%A0y", "/?q=INVALID", "/"] {
        let (_, actual) = planned.request(path, false);
        let (_, expected) = compatible.request(path, false);
        assert_eq!(actual.lines().next(), expected.lines().next(), "{path}");
        assert_eq!(actual.split_once("\r\n\r\n").unwrap().1, expected.split_once("\r\n\r\n").unwrap().1, "{path}");
    }
    let (_, response) = planned.request("/?q=tre", false);
    assert!(response.starts_with("HTTP/1.1 200") && response.contains("ready") &&
            response.contains("new") && response.contains("42"), "{response}");
}

#[test]
fn compiled_read_loader_keeps_the_shared_database_deadline() {
    let Ok(url) = std::env::var("TRE_TEST_DATABASE_URL") else { return };
    let source = r#"
        export async function get(ctx) {
            const first = await ctx.pg.queryOne("SELECT 1 AS n FROM pg_sleep(0.65)");
            const second = await ctx.pg.queryOne("SELECT 2 AS n FROM pg_sleep(0.65)");
            return { n: second.n };
        }
        export default function Page(props) { return <main>{props.n}</main>; }
    "#;
    let app = App::start_with_plan("plan-deadline", &url, source, Some("1"));
    let release: serde_json::Value = serde_json::from_slice(
        &std::fs::read(app.files.join("dist/tre-release.json")).unwrap()
    ).unwrap();
    assert!(tre_compiler::loader_plan::compile_read_loader(release["js_loaders"]["/"].as_str().unwrap()).is_some());
    assert_deadline(app.request("/", false));
}

#[test]
fn native_text_projection_matches_the_json_path_for_lists_and_first_rows() {
    let Ok(url) = std::env::var("TRE_TEST_DATABASE_URL") else { return };
    let fixtures = [
        ("list", r#"
            export async function get(ctx) {
                const q = (ctx.query.q ?? "").trim().slice(0, 64);
                const rows = await ctx.pg.query("SELECT $1::text AS value, 'old'::text AS dup, 'new'::text AS dup, NULL::text AS nullable WHERE $1::text <> 'empty'", [q]);
                return { q, rows, message: rows.length ? "ready" : "empty" };
            }
            export default function Page(props) {
                return <main><p>{props.q}</p><p>{props.message}</p>
                    <ul>{props.rows.map(row => <li>{row.value} {row.dup} {row.nullable}</li>)}</ul>
                </main>;
            }
        "#),
        ("one", r#"
            export async function get(ctx) {
                const q = ctx.query.q ?? "";
                const row = await ctx.pg.queryOne("SELECT $1::text AS value, NULL::text AS nullable WHERE $1::text <> 'missing'", [q]);
                if (!row) throw Object.assign(new Error("Missing"), { status: 404 });
                return row;
            }
            export default function Page(props) { return <main>{props.value} {props.nullable}</main>; }
        "#),
        ("numeric-fallback", r#"
            export async function get(ctx) {
                const rows = await ctx.pg.query("SELECT 42 AS n, true AS b");
                return { rows };
            }
            export default function Page(props) {
                return <main>{props.rows.map(row => <p>{row.n} {row.b}</p>)}</main>;
            }
        "#),
    ];
    for (name, source) in fixtures {
        let planned = App::start_with_plan(&format!("{name}-projection"), &url, source, Some("1"));
        let compatible = App::start_with_plan(&format!("{name}-json"), &url, source, Some("0"));
        let release: serde_json::Value = serde_json::from_slice(
            &std::fs::read(planned.files.join("dist/tre-release.json")).unwrap()
        ).unwrap();
        let plan = tre_compiler::loader_plan::compile_read_loader(release["js_loaders"]["/"].as_str().unwrap()).unwrap();
        assert!(plan.projection.is_some(), "{name}");
        for path in ["/?q=%20C%C3%A2y%20tre%20", "/?q=empty", "/?q=missing", "/?q=first&q=%20last%20", "/"] {
            let (_, actual) = planned.request(path, false);
            let (_, expected) = compatible.request(path, false);
            assert_eq!(actual.lines().next(), expected.lines().next(), "{name}: {path}");
            assert_eq!(actual.split_once("\r\n\r\n").unwrap().1, expected.split_once("\r\n\r\n").unwrap().1, "{name}: {path}");
        }
    }
}

#[test]
fn unsupported_projection_type_does_not_repeat_the_database_operation() {
    let Ok(url) = std::env::var("TRE_TEST_DATABASE_URL") else { return };
    let config = tre_router::postgres::Config::from_url(&url).unwrap();
    let sequence = format!("tre_projection_regression_{}", std::process::id());
    let database = |sql: String| {
        giong::block_on(async {
            let client = tre_router::postgres::Client::connect(&config).await.unwrap();
            client.query(&sql, &[]).await.unwrap()
        })
    };
    database(format!("CREATE SEQUENCE {sequence}"));
    let app = App::start_with_plan("projection-fallback-once", &url, &format!(r#"
        export async function get(ctx) {{
            const input = (ctx.query.q ?? "").trim().slice(0, 64);
            const rows = await ctx.pg.query("SELECT nextval('{sequence}') AS n, $1::text AS text", [input]);
            return {{ rows }};
        }}
        export default function Page(props) {{
            return <main>{{props.rows.map(row => <p>{{row.n}}</p>)}}</main>;
        }}
    "#), Some("1"));
    let release: serde_json::Value = serde_json::from_slice(
        &std::fs::read(app.files.join("dist/tre-release.json")).unwrap()
    ).unwrap();
    let plan = tre_compiler::loader_plan::compile_read_loader(release["js_loaders"]["/"].as_str().unwrap()).unwrap();
    assert!(plan.native.is_some(), "the fallback test must exercise the native read");
    let (_, response) = app.request("/", false);
    assert!(response.starts_with("HTTP/1.1 200") && response.contains("<p>1</p>"), "{response}");
    assert_eq!(database(format!("SELECT last_value FROM {sequence}"))[0].get::<i64>(0).unwrap(), 1);
    drop(app);
    database(format!("DROP SEQUENCE {sequence}"));
}

#[test]
fn database_loader_admission_sheds_before_sql_and_releases_after_timeout() {
    for mode in ["0", "1"] {
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        silent.set_nonblocking(true).unwrap();
        let url = format!("postgresql://probe@{}/probe?sslmode=disable", silent.local_addr().unwrap());
        let app = App::start_configured(&format!("admission-{mode}"), &url, r#"
            export async function get(ctx) {
                const row = await ctx.pg.queryOne("SELECT 1 AS value");
                return row;
            }
            export default function Page(props) { return <main>{props.value}</main>; }
        "#, Some(mode), "1", "1");
        std::thread::scope(|scope| {
            let first = scope.spawn(|| app.request("/", false));
            let until = Instant::now() + Duration::from_millis(700);
            // A real TCP connect observes entry into the first loader's DB
            // operation; do not time the second request via an arbitrary sleep.
            let held = loop {
                match silent.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < until, "first loader did not connect");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            let overflow = app.request("/", false);
            assert!(overflow.0 < Duration::from_millis(500), "{overflow:?}");
            assert!(overflow.1.contains("Concurrent loader capacity exhausted"), "{overflow:?}");
            assert_deadline(overflow);
            let log = std::fs::read_to_string(app.files.join("serve.log")).unwrap();
            let overload = log.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .find(|event| event["type"] == "loader-overload").expect("overload diagnostic");
            assert_eq!(overload["status"], 503);
            assert_eq!(overload["in_flight"], 1);
            assert_eq!(overload["loader_limit"], 1);
            assert!(overload["wait_ms"].as_f64().unwrap() >= 0.0);
            assert!(overload["pool_waiting"].is_u64());
            assert!(app.request("/_tre/health", false).1.starts_with("HTTP/1.1 200"));
            assert_deadline(first.join().unwrap());
            drop(held);
            let again = app.request("/", false);
            assert!(!again.1.contains("Concurrent loader capacity exhausted"), "{again:?}");
            assert_deadline(again);
        });
    }
}
