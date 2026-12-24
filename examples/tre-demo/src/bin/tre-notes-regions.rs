use std::cell::Cell;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use giong::net::TcpListener;
use giong_postgres::{Config, Pool, Row};
use giong_web::middleware::{RequestId, Timeout};
use giong_web::{Req, Response, Router, Server};
use tre_core::{TreCode, TreError};
use tre_router::{route_form_action, route_page, route_region_action, FormFields, Region};
use tre_ssr::HtmlWriter;

const LIST: &str = "/notes";
const DETAIL: &str = "/notes/{id}";
const TITLE_ERROR: &str = "Enter a title between 1 and 80 characters.";
const ENHANCE: &str = "<script type=\"module\">import { bootEnhancement } from '/_tre/enhance.js'; bootEnhancement(document);</script>";

static ROW: Region<NoteRow> = Region::new("note-row", |row| row.id, |row| row.revision, list_row);
static HEADING: Region<NoteRow> =
    Region::new("note-detail", |row| row.id, |row| row.revision, detail_heading);

struct AppState {
    db: Pool,
    assets: Arc<BTreeMap<String, Vec<u8>>>,
    queries: Arc<NotesQueries>,
    selects: Cell<u64>,
    updates: Cell<u64>,
}

struct NotesQueries {
    list: String,
    detail: String,
    rename: String,
}

impl NotesQueries {
    fn new(table: &str) -> Self {
        Self {
            list: format!("SELECT id, title, revision FROM {table} ORDER BY id DESC LIMIT 30"),
            detail: format!("SELECT id, title, revision FROM {table} WHERE id = $1"),
            rename: format!(
                "UPDATE {table} SET title = $1, revision = revision + 1 \
                 WHERE id = $2 AND revision = $3 RETURNING id, title, revision"
            ),
        }
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Demo,
    BenchmarkTre,
    BenchmarkDirect,
}

struct NoteRow {
    id: i64,
    title: String,
    revision: i64,
}

impl NoteRow {
    fn from_db(row: Row) -> Result<Self, TreError> {
        let invalid_row = |_| TreError::from_code(TreCode::Q0202, "Invalid note data from PostgreSQL");
        Ok(Self {
            id: row.get("id").map_err(invalid_row)?,
            title: row.get("title").map_err(invalid_row)?,
            revision: row.get("revision").map_err(invalid_row)?,
        })
    }
}

async fn db_call<T>(
    statements: &Cell<u64>,
    operation: impl Future<Output = Result<T, giong_postgres::Error>>,
) -> Result<T, TreError> {
    statements.set(statements.get() + 1);
    match giong::time::timeout(Duration::from_secs(1), operation).await {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(error)) if !error.is_transient() => {
            eprintln!("[tre notes] PostgreSQL: {error}");
            Err(TreError::from_code(TreCode::Q0202, "Note operation failed"))
        }
        _ => Err(TreError::from_code(TreCode::Q0304, "PostgreSQL is temporarily unavailable")),
    }
}

async fn load_notes(req: Req<AppState>) -> Result<Vec<NoteRow>, TreError> {
    let state = req.state();
    db_call(&state.selects, state.db.query(&state.queries.list, &[]))
    .await?
    .into_iter()
    .map(NoteRow::from_db)
    .collect()
}

async fn load_note(req: Req<AppState>) -> Result<NoteRow, TreError> {
    let missing = || TreError::from_code(TreCode::Q0301, "Note not found");
    let id: i64 = req.param("id").map_err(|_| missing())?;
    let state = req.state();
    let row = db_call(&state.selects, state.db.query_opt(&state.queries.detail, &[&id]))
    .await?
    .ok_or_else(missing)?;
    NoteRow::from_db(row)
}

async fn rename_note(req: Req<AppState>, fields: FormFields) -> Result<NoteRow, TreError> {
    let id = form_number(&fields, "id")?;
    let revision = form_number(&fields, "revision")?;
    if id == 0 || (req.route() == Some(DETAIL) && req.param::<i64>("id").ok() != Some(id)) {
        return Err(TreError::from_code(TreCode::Q0302, "Invalid note ID for this form"));
    }
    let title = fields.get("title").map(|title| title.trim()).unwrap_or_default();
    if title.is_empty() || title.chars().count() > 80 || title.contains('\0') {
        return Err(TreError::from_code(TreCode::Q0302, TITLE_ERROR));
    }

    let state = req.state();
    let row = db_call(&state.updates, state.db.query_opt(&state.queries.rename, &[&title, &id, &revision]))
    .await?
    .ok_or_else(|| {
        let mut error = TreError::from_code(TreCode::Q0302, "This note changed. Reload the form to see the latest title.");
        error.status = 409;
        error
    })?;
    NoteRow::from_db(row)
}

fn form_number(fields: &FormFields, name: &str) -> Result<i64, TreError> {
    fields.get(name).and_then(|value| value.parse::<i64>().ok()).filter(|&value| value >= 0)
        .ok_or_else(|| TreError::from_code(TreCode::Q0302, format!("Invalid {name}")))
}

fn write_form(out: &mut HtmlWriter, row: &NoteRow) {
    out.push_raw("<form method=\"post\" tre:enhance>");
    out.push_raw(&format!(
        "<input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"revision\" value=\"{}\">",
        row.id, row.revision,
    ));
    out.push_raw("<label>Title <input name=\"title\" required maxlength=\"80\" value=\"");
    out.push_text(&row.title);
    out.push_raw("\"></label> <button type=\"submit\">Save title</button></form>");
}

fn list_row(out: &mut HtmlWriter, row: &NoteRow) {
    out.push_raw(&format!("<h2><a href=\"/notes/{}\">", row.id));
    out.push_text(&row.title);
    out.push_raw("</a></h2>");
    write_form(out, row);
}

fn detail_heading(out: &mut HtmlWriter, row: &NoteRow) {
    out.push_raw("<h1>");
    out.push_text(&row.title);
    out.push_raw("</h1>");
    write_form(out, row);
}

fn render_notes(rows: Vec<NoteRow>) -> Result<Response, TreError> {
    let mut out = HtmlWriter::new();
    out.doctype_head("Notes", &[], ENHANCE);
    out.push_raw("<main><h1>Notes</h1><section aria-label=\"Notes list\">");
    for row in rows {
        ROW.write(&mut out, &row);
    }
    out.push_raw("</section></main>");
    Ok(page(out))
}

fn render_note(row: NoteRow) -> Result<Response, TreError> {
    let mut out = HtmlWriter::new();
    out.doctype_head("Note details", &[], ENHANCE);
    out.push_raw("<main><nav><a href=\"/notes\">All notes</a></nav>");
    HEADING.write(&mut out, &row);
    out.push_raw("</main>");
    Ok(page(out))
}

fn page(mut out: HtmlWriter) -> Response {
    out.end_document(None);
    Response::new(200)
        .header("content-type", "text/html; charset=utf-8")
        .header("cache-control", "no-store")
        .body(out.into_bytes())
}

async fn browser_asset(req: Req<AppState>) -> Result<Response, giong_web::Error> {
    let bytes = req.state().assets.get(req.path()).ok_or_else(|| {
        giong_web::Error::not_found("asset_not_found", "Browser asset not found")
    })?;
    Ok(Response::new(200)
        .header("content-type", "text/javascript; charset=utf-8")
        .header("cache-control", "no-cache")
        .body(bytes.clone()))
}

async fn benchmark_queries(req: Req<AppState>) -> Result<Response, giong_web::Error> {
    let state = req.state();
    giong_web::json(200, &serde_json::json!({
        "selects": state.selects.get(),
        "updates": state.updates.get(),
    }))
}

async fn direct_patch(req: Req<AppState>, fields: FormFields) -> Result<Response, TreError> {
    let list = req.route() == Some(LIST);
    let row = rename_note(req, fields).await?;
    let mut out = HtmlWriter::with_capacity(512);
    if list {
        out.push_raw("<div data-tre-region=\"note-row\" data-tre-key=\"");
    } else {
        out.push_raw("<div data-tre-region=\"note-detail\" data-tre-key=\"");
    }
    out.push_raw(&row.id.to_string());
    out.push_raw("\" data-tre-revision=\"");
    out.push_raw(&row.revision.to_string());
    out.push_raw("\">");
    if list { list_row(&mut out, &row); } else { detail_heading(&mut out, &row); }
    out.push_raw("</div>");
    Ok(Response::new(200)
        .header("content-type", "application/vnd.tre.region+html; charset=utf-8")
        .header("cache-control", "no-store")
        .body(out.into_bytes()))
}

fn main() -> std::io::Result<()> {
    let url = std::env::var("TRE_DATABASE_URL").map_err(std::io::Error::other)?;
    let config = Config::from_url(&url).map_err(std::io::Error::other)?;
    let arg = std::env::args().nth(1);
    if let Some(sql) = match arg.as_deref() {
        Some("--migrate") => Some(include_str!("../../notes/schema.sql")),
        Some("--seed-benchmark") => Some(include_str!("../../notes/benchmark.sql")),
        _ => None,
    } {
        return giong::block_on(async {
            Pool::new(config, 1).batch_execute(sql).await
        })
        .map_err(std::io::Error::other);
    }
    let mode = match arg.as_deref() {
        None => Mode::Demo,
        Some("--benchmark-tre") => Mode::BenchmarkTre,
        Some("--benchmark-direct") => Mode::BenchmarkDirect,
        Some(_) => return Err(std::io::Error::other("Unknown Notes option")),
    };
    let table = match mode {
        Mode::Demo => "tre_region_notes",
        _ => "tre_region_bench_notes",
    };
    let queries = Arc::new(NotesQueries::new(table));

    let mut assets = tre_bundler::bundle_routes(&[], tre_bundler::BundleOptions::default()).assets;
    let enhancement = tre_bundler::build_enhance_asset();
    if enhancement.is_empty() || assets.get("/_tre/kernel.js").is_none_or(Vec::is_empty) {
        return Err(std::io::Error::other("Could not build Notes browser assets"));
    }
    assets.insert("/_tre/enhance.js".into(), enhancement);
    let assets = Arc::new(assets);
    let address = std::env::var("TRE_NOTES_ADDR").unwrap_or_else(|_| "127.0.0.1:8094".to_owned());
    giong::Builder::new().workers(1).shutdown_on_signals(true).build()?.run(move |_| {
        let state = AppState {
            db: Pool::new(config.clone(), 2),
            assets: assets.clone(),
            queries: queries.clone(),
            selects: Cell::new(0),
            updates: Cell::new(0),
        };
        let addr = address.clone();
        async move {
            let router = Router::new()
                .get("/", |_| async { Ok(Response::new(303).header("location", LIST)) })
                .get("/_tre/enhance.js", browser_asset)
                .get("/_tre/kernel.js", browser_asset);
            let router = route_page(router, LIST, load_notes, render_notes);
            let router = route_page(router, DETAIL, load_note, render_note);
            let router = match mode {
                Mode::BenchmarkDirect => {
                    let router = route_form_action(router, LIST, 4096, direct_patch);
                    route_form_action(router, DETAIL, 4096, direct_patch)
                }
                _ => {
                    let router = route_region_action(router, LIST, 4096, &ROW, rename_note);
                    route_region_action(router, DETAIL, 4096, &HEADING, rename_note)
                }
            };
            let router = match mode {
                Mode::Demo => router,
                _ => router.get("/_bench/queries", benchmark_queries),
            };
            let app = router.layer(RequestId::new()).layer(Timeout::new(Duration::from_secs(5))).build(state);
            let listener = TcpListener::bind(&addr).expect("listen for Notes");
            eprintln!("[tre notes] driver={} listening on http://{addr}", giong::driver_kind());
            Server::new().serve(listener, app).await;
        }
    })
}
