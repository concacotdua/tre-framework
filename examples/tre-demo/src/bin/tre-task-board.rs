use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use giong::net::TcpListener;
use giong_web::middleware::{RequestId, Timeout};
use giong_web::{App, Req, Response, Router, Server};
use tre_core::{AotComponent, ContainerId, TreCode, TreError};
use tre_router::{route_form_action, route_page, FormFields};
use tre_ssr::{render_aot_component, AotRenderContext, HtmlWriter};

const TITLE_ERROR: &str = "Enter a task title between 1 and 80 characters.";

#[derive(Clone)]
struct Task {
    id: usize,
    title: String,
}

#[derive(Clone)]
struct Board {
    tasks: Arc<Mutex<Vec<Task>>>,
    board: Arc<AotComponent>,
    detail: Arc<AotComponent>,
}

impl Board {
    fn new() -> Self {
        let board_compiled = tre_compiler::compile_module(
            "index.tsx",
            include_str!("../../dogfood/routes/index.tsx"),
        )
        .expect("compile board index");
        let detail_compiled = tre_compiler::compile_module(
            "tasks/[id].tsx",
            include_str!("../../dogfood/routes/tasks/[id].tsx"),
        )
        .expect("compile board detail");
        Self {
            tasks: Arc::new(Mutex::new(vec![
                Task { id: 1, title: "Publish release notes".into() },
                Task { id: 2, title: "Review benchmark plan".into() },
            ])),
            board: Arc::new(board_compiled.aot_components.into_iter().next().expect("board template")),
            detail: Arc::new(detail_compiled.aot_components.into_iter().next().expect("detail template")),
        }
    }
}

fn board_app(board: Board) -> App<Board> {
    let router = route_page(Router::new(), "/", load_board, |(tasks, template)| {
        render_board(&template, &tasks, "", 200)
    });
    let router = route_page(router, "/tasks/{id}", load_task, render_task);
    route_form_action(router, "/", 4096, create_task)
        .layer(RequestId::new())
        .layer(Timeout::new(Duration::from_secs(5)))
        .build(board)
}

async fn load_board(req: Req<Board>) -> Result<(Vec<Task>, Arc<AotComponent>), TreError> {
    let tasks = req.state().tasks.lock().expect("board lock").clone();
    Ok((tasks, req.state().board.clone()))
}

async fn load_task(req: Req<Board>) -> Result<(Task, Arc<AotComponent>), TreError> {
    let missing = || TreError::from_code(TreCode::Q0301, "Task not found");
    let id = req.param::<usize>("id").map_err(|_| missing())?;
    let tasks = req.state().tasks.lock().expect("board lock");
    let task = tasks.iter().find(|task| task.id == id).cloned().ok_or_else(missing)?;
    Ok((task, req.state().detail.clone()))
}

async fn create_task(req: Req<Board>, fields: FormFields) -> Result<Response, TreError> {
    let title = fields.get("title").map(|value| value.trim()).unwrap_or_default();
    if title.is_empty() || title.chars().count() > 80 {
        let (tasks, template) = load_board(req).await?;
        return render_board(&template, &tasks, TITLE_ERROR, 422);
    }
    let mut tasks = req.state().tasks.lock().expect("board lock");
    let id = tasks.len() + 1;
    tasks.push(Task { id, title: title.to_owned() });
    Ok(Response::new(303).header("location", "/").header("cache-control", "no-store"))
}

fn render_board(
    board: &AotComponent,
    tasks: &[Task],
    error: &str,
    status: u16,
) -> Result<Response, TreError> {
    let mut out = HtmlWriter::new();
    out.doctype_head("Task Board", &[], "");
    let task_rows = tasks
        .iter()
        .map(|task| {
            BTreeMap::from([
                ("id".into(), task.id.to_string()),
                ("title".into(), task.title.clone()),
            ])
        })
        .collect();
    let context = AotRenderContext {
        dynamics: BTreeMap::from([("props.error".into(), error.to_string())]),
        lists: BTreeMap::from([("props.tasks".into(), task_rows)]),
        ..Default::default()
    };
    render_aot_component(board, &ContainerId::new("board"), &context, &mut out)?;
    Ok(html_response(out, status))
}

fn render_task((task, detail): (Task, Arc<AotComponent>)) -> Result<Response, TreError> {
    let mut out = HtmlWriter::new();
    out.doctype_head("Task Board", &[], "");
    let context = AotRenderContext {
        dynamics: BTreeMap::from([
            ("props.title".into(), task.title),
            ("props.id".into(), task.id.to_string()),
        ]),
        ..Default::default()
    };
    render_aot_component(&detail, &ContainerId::new("task"), &context, &mut out)?;
    Ok(html_response(out, 200))
}

fn html_response(mut out: HtmlWriter, status: u16) -> Response {
    out.end_document(None);
    Response::new(status)
        .header("cache-control", "no-store")
        .header("content-type", "text/html; charset=utf-8")
        .body(out.into_bytes())
}

fn main() -> std::io::Result<()> {
    let board = Board::new();
    let address = std::env::var("TRE_BOARD_ADDR").unwrap_or_else(|_| "127.0.0.1:8091".into());
    let workers = std::env::var("TRE_WORKERS")
        .unwrap_or_else(|_| "1".into())
        .parse::<std::num::NonZeroUsize>()
        .map_err(std::io::Error::other)?
        .get();
    let runtime = giong::Builder::new().workers(workers).shutdown_on_signals(true).build()?;
    runtime.run(move |worker| {
        let app = board_app(board.clone());
        let address = address.clone();
        async move {
            let listener = TcpListener::bind(&address).expect("listen for task board");
            eprintln!("[tre task board] worker={worker} driver={} listening on http://{address}", giong::driver_kind());
            Server::new().serve(listener, app).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use giong_web::Request;

    async fn send(app: &App<Board>, raw: &str) -> Response {
        let request = Request::from_bytes(raw.as_bytes()).expect("HTTP request");
        app.handle(request).await
    }

    fn form(body: &str, origin: &str, content_type: &str) -> String {
        format!(
            "POST / HTTP/1.1\r\nHost: localhost\r\nOrigin: {origin}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn task_board_runs_loader_action_and_aot_detail_through_giong_router() {
        giong::block_on(async {
            const TYPE: &str = "application/x-www-form-urlencoded";
            const ORIGIN: &str = "http://localhost";
            let board = Board::new();
            let app = board_app(board.clone());

            let index = send(&app, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
            assert_eq!(index.status(), 200);
            let index_html = std::str::from_utf8(index.body_bytes()).unwrap();
            assert!(index_html.contains(r#"<a href="/tasks/1">Publish release notes</a>"#));
            assert!(!index_html.contains(r#"role="alert""#));

            let bad_empty = send(&app, &form("title=+++", ORIGIN, TYPE)).await;
            assert_eq!(bad_empty.status(), 422);
            assert!(std::str::from_utf8(bad_empty.body_bytes())
                .unwrap()
                .contains(r#"<p role="alert">Enter a task title between 1 and 80 characters.</p>"#));

            for (raw, status) in [
                (form("title=bad&title=duplicate", ORIGIN, TYPE), 422),
                (form("title=bad", "https://other.example", TYPE), 403),
                (form("title=bad", ORIGIN, TYPE).replace("Origin: http://localhost\r\n", ""), 403),
                (form("title=bad", ORIGIN, TYPE).replace("Origin: http://localhost", "Referer: https://other.example/form"), 403),
                (form("title=bad", ORIGIN, "text/plain"), 415),
                (form(&format!("title={}", "a".repeat(4097)), ORIGIN, TYPE), 413),
            ] {
                assert_eq!(send(&app, &raw).await.status(), status);
            }
            assert_eq!(board.tasks.lock().unwrap().len(), 2);

            let submission = form("title=%3Ctask%3E+%26+review", ORIGIN, TYPE)
                .replace("Origin: http://localhost", "Referer: http://localhost/form");
            let created = send(&app, &submission).await;
            assert_eq!(created.status(), 303);
            assert_eq!(created.get_header("location"), Some("/"));

            // Build another worker's app from the shared state.
            let another = board_app(board);
            let list_after = send(&another, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
            assert_eq!(list_after.status(), 200);
            assert!(std::str::from_utf8(list_after.body_bytes())
                .unwrap()
                .contains(r#"<a href="/tasks/3">&lt;task&gt; &amp; review</a>"#));

            let detail = send(&another, "GET /tasks/3 HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
            assert_eq!(detail.status(), 200);
            let html = std::str::from_utf8(detail.body_bytes()).unwrap();
            assert!(html.contains(r#"<h1 id="task-title">&lt;task&gt; &amp; review</h1>"#));

            let missing = send(&another, "GET /tasks/999 HTTP/1.1\r\nHost: localhost\r\n\r\n").await;
            assert_eq!(missing.status(), 404);
        });
    }
}
