use std::fmt::Write;
use std::time::Duration;

use giong::net::TcpListener;
use giong_postgres::{Config, Pool};
use giong_web::middleware::{Compression, RequestId, Timeout};
use giong_web::{Error, Req, Response, Router, Server};

struct TaskTemplate {
    prefix: Box<str>,
    between: Box<str>,
    suffix: Box<str>,
}

impl TaskTemplate {
    fn parse(html: &str) -> std::io::Result<Self> {
        let (prefix, rest) = html.split_once("Publish release notes")
            .ok_or_else(|| std::io::Error::other("Missing title marker in matched HTML"))?;
        let (between, suffix) = rest.split_once("Task #1")
            .ok_or_else(|| std::io::Error::other("Missing id marker in matched HTML"))?;
        Ok(Self { prefix: prefix.into(), between: format!("{between}Task #").into(), suffix: suffix.into() })
    }
}

struct State {
    pool: Pool,
    template: std::sync::Arc<TaskTemplate>,
}

fn task_page(template: &TaskTemplate, id: i32, title: &str) -> Response {
    let mut html = String::with_capacity(template.prefix.len() + template.between.len() + template.suffix.len() + title.len() + 12);
    html.push_str(&template.prefix);
    for ch in title.chars() {
        match ch {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            _ => html.push(ch),
        }
    }
    html.push_str(&template.between);
    write!(html, "{id}").expect("write to String");
    html.push_str(&template.suffix);
    Response::new(200)
        .header("content-type", "text/html; charset=utf-8")
        .body(html.into_bytes())
}

async fn memory(req: Req<State>) -> Result<Response, Error> {
    Ok(task_page(&req.state().template, req.param("id")?, "Publish release notes"))
}

async fn database(req: Req<State>) -> Result<Response, Error> {
    let id: i32 = req.param("id")?;
    let row = giong::time::timeout(
        Duration::from_secs(1),
        req.state().pool.query_opt("SELECT id, title FROM tre_tasks WHERE id = $1", &[&id]),
    )
    .await
    .map_err(|_| Error::new(503, "database_timeout", "PostgreSQL deadline expired"))??;
    match row {
        Some(row) => Ok(task_page(&req.state().template, row.get("id")?, row.get("title")?)),
        None => Ok(task_page(&req.state().template, id, "Task not found")),
    }
}

fn main() -> std::io::Result<()> {
    let addr = std::env::args().nth(1).expect("listen address");
    let template = std::env::args().nth(2).expect("path to reference HTML");
    let template = std::sync::Arc::new(TaskTemplate::parse(&std::fs::read_to_string(template)?)?);
    let url = std::env::var("TRE_DATABASE_URL").expect("TRE_DATABASE_URL");
    let config = Config::from_url(&url).map_err(std::io::Error::other)?;
    giong::Builder::new()
        .workers(1)
        .shutdown_on_signals(true)
        .shutdown_grace(Duration::from_secs(8))
        .build()?
        .run(move |_| {
            let addr = addr.clone();
            let state = State { pool: Pool::new(config.clone(), 2), template: template.clone() };
            async move {
                let app = Router::new()
                    .get("/memory/{id}", memory)
                    .get("/tasks/{id}", database)
                    .layer(Compression::new().min_size(1400))
                    .layer(RequestId::new())
                    .layer(Timeout::new(Duration::from_secs(5)))
                    .build(state);
                let listener = TcpListener::bind(&addr).expect("bind benchmark server");
                eprintln!("[giong-direct] driver={} addr={addr}", giong::driver_kind());
                Server::new().serve(listener, app).await;
            }
        })
}
