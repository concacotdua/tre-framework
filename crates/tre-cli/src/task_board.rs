use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use giong_web::{Req, Response};
use tre_cli::{postgres_before, postgres_deadline, run_release_server_with, ReleaseApp, ReleaseState};
use tre_core::{TreCode, TreError};
use tre_router::postgres::{Config, Error, Pool};
use tre_router::FormFields;
use tre_ssr::AotRenderContext;

const SCHEMA: &str = include_str!("../embedded/examples/tre-demo/dogfood/schema.sql");
const DETAIL: &str = "/tasks/{id}";
const TITLE_ERROR: &str = "Enter a task title between 1 and 80 characters.";
const MAX_TITLE_CHARS: usize = 80;

struct TaskBoard {
    db: Pool,
}

pub fn serve(out: &Path, address: &str) -> io::Result<()> {
    let config = database_config()?;
    let max_connections = std::env::var("TRE_DB_POOL_PER_WORKER")
        .unwrap_or_else(|_| "2".to_owned())
        .parse::<std::num::NonZeroUsize>()
        .map_err(io::Error::other)?
        .get();
    run_release_server_with(out, address, move || TaskBoard {
        db: Pool::new(config.clone(), max_connections),
    })
}

pub fn migrate() -> io::Result<()> {
    let config = database_config()?;
    giong::block_on(async move {
        let db = Pool::new(config, 1);
        db.batch_execute(SCHEMA).await
    }).map_err(io::Error::other)
}

fn database_config() -> io::Result<Config> {
    let url = std::env::var("TRE_DATABASE_URL")
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "set TRE_DATABASE_URL for Task Board"))?;
    Config::from_url(&url).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Invalid TRE_DATABASE_URL"))
}

impl TaskBoard {
    async fn list(&self, error: &str) -> Result<AotRenderContext, TreError> {
        let rows = postgres_before(postgres_deadline(),
            self.db.query("SELECT id, title FROM tre_tasks ORDER BY id DESC LIMIT 100", &[])).await?;
        let mut tasks = Vec::with_capacity(rows.len());
        for row in rows.into_iter().rev() {
            let id: i64 = row.get(0).map_err(database_failure)?;
            let title: String = row.get(1).map_err(database_failure)?;
            tasks.push(BTreeMap::from([("id".to_owned(), id.to_string()), ("title".to_owned(), title)]));
        }
        Ok(AotRenderContext {
            dynamics: BTreeMap::from([("props.error".to_owned(), error.to_owned())]),
            lists: BTreeMap::from([("props.tasks".to_owned(), tasks)]),
            ..Default::default()
        })
    }
}

impl ReleaseApp for TaskBoard {
    async fn ready(&self) -> bool {
        tre_cli::postgres_ready(&self.db).await
    }

    fn has_loader(route: &str) -> bool {
        matches!(route, "/" | DETAIL)
    }

    fn has_action(route: &str) -> bool {
        route == "/"
    }

    async fn load(&self, req: &Req<ReleaseState<Self>>, route: &str) -> Result<AotRenderContext, TreError> {
        if route == "/" {
            return self.list("").await;
        }
        let missing = || TreError::from_code(TreCode::Q0301, "Task not found");
        let raw_id = req.param::<String>("id").map_err(|_| missing())?;
        if raw_id.len() > 19 || !raw_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(missing());
        }
        let id = raw_id.parse::<i64>().map_err(|_| missing())?;
        let row = postgres_before(postgres_deadline(),
            self.db.query_opt("SELECT title FROM tre_tasks WHERE id = $1", &[&id])).await?.ok_or_else(missing)?;
        let title: String = row.get(0).map_err(database_failure)?;
        Ok(AotRenderContext {
            dynamics: BTreeMap::from([
                ("props.id".to_owned(), id.to_string()),
                ("props.title".to_owned(), title),
            ]),
            ..Default::default()
        })
    }

    async fn submit(
        &self, req: &Req<ReleaseState<Self>>, route: &str, fields: FormFields,
    ) -> Result<Response, TreError> {
        let title = fields.get("title").map(|value| value.trim()).unwrap_or_default();
        if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
            let context = self.list(TITLE_ERROR).await?;
            return req.state().render_page(route, &context, 422);
        }
        postgres_before(postgres_deadline(),
            self.db.execute("INSERT INTO tre_tasks (title) VALUES ($1)", &[&title])).await?;
        Ok(Response::new(303).header("location", "/").header("cache-control", "no-store"))
    }
}

fn database_failure(error: Error) -> TreError {
    eprintln!("[tre task-board] database operation failed: {:?}", error.kind());
    let mut public = TreError::from_code(TreCode::Q0104, "Task storage is temporarily unavailable");
    public.status = 503;
    public
}
