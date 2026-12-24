use std::cell::Cell;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use giong::net::TcpListener;
use giong_postgres::{Config, Pool, Row};
use giong_web::middleware::{Compression, RequestId, Timeout};
use giong_web::{Req, Response, Router, Server};
use tre_core::{TreCode, TreError};
use tre_router::{region_action, route_form_action, route_page, FormFields, Region, RegionRemoval};
use tre_ssr::HtmlWriter;

const ROUTE: &str = "/carts/{id}";
const REMOVE: &str = "/carts/{id}/remove";
const ADD: &str = "/carts/{id}/add";
const READ_CART: &str = include_str!("../read-cart.sql");
const CHANGE_QUANTITY: &str = include_str!("../change-quantity.sql");
const REMOVE_LINE: &str = include_str!("../remove-line.sql");
const ADD_LINE: &str = include_str!("../add-line.sql");
const CATALOG_SIZE: i32 = 20;

struct CartLine {
    id: i64,
    name: String,
    price: i32,
    quantity: i32,
    revision: i64,
    removal_cart: Option<i64>,
}

struct CartSummary {
    id: i64,
    total_cents: i64,
    revision: i64,
    empty: bool,
    mutation_forms: bool,
}

struct Cart {
    lines: Vec<CartLine>,
    summary: CartSummary,
}

struct CartUpdate {
    line: CartLine,
    summary: CartSummary,
}

struct CartRemoval {
    line: RegionRemoval<CartLine>,
    summary: CartSummary,
}

struct State {
    db: Pool,
    assets: Arc<BTreeMap<String, Vec<u8>>>,
    selects: Cell<u64>,
    updates: Cell<u64>,
    mutation_forms: bool,
}

static LINE: Region<CartLine> = Region::new("cart-line", |line| line.id, |line| line.revision, render_line);
static SUMMARY: Region<CartSummary> =
    Region::new("cart-summary", |summary| summary.id, |summary| summary.revision, render_summary);

region_action! {
    CART_ACTION, mount_change(State), ROUTE, 4096, change_quantity => CartUpdate {
        LINE => line,
        SUMMARY => summary,
    }
}

region_action! {
    REMOVE_ACTION, mount_remove(State), REMOVE, 4096, remove_line, redirect = cart_location => CartRemoval {
        LINE => remove(line),
        SUMMARY => summary,
    }
}

region_action! {
    ADD_ACTION, mount_add(State), ADD, 4096, add_line, redirect = cart_location => CartUpdate {
        LINE => insert(line),
        SUMMARY => summary,
    }
}

fn read<T: for<'row> giong_postgres::types::FromSql<'row>>(row: &Row, name: &str) -> Result<T, TreError> {
    row.get(name).map_err(|_| TreError::from_code(TreCode::Q0202, "Invalid PostgreSQL cart row"))
}

fn read_line(row: &Row, removal_cart: Option<i64>) -> Result<CartLine, TreError> {
    Ok(CartLine {
        id: read(row, "item_id")?,
        name: read(row, "name")?,
        price: read(row, "price")?,
        quantity: read(row, "quantity")?,
        revision: read(row, "item_revision")?,
        removal_cart,
    })
}

fn read_summary(row: &Row, empty: bool, mutation_forms: bool) -> Result<CartSummary, TreError> {
    Ok(CartSummary {
        id: read(row, "cart_id")?,
        total_cents: read(row, "total_cents")?,
        revision: read(row, "revision")?,
        empty,
        mutation_forms,
    })
}

async fn db_call<T>(
    counter: &Cell<u64>,
    operation: impl Future<Output = Result<T, giong_postgres::Error>>,
) -> Result<T, TreError> {
    counter.set(counter.get() + 1);
    match giong::time::timeout(Duration::from_secs(1), operation).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) if !error.is_transient() => {
            eprintln!("[tre cart] PostgreSQL: {error}");
            Err(TreError::from_code(TreCode::Q0202, "Cart operation failed"))
        }
        _ => Err(TreError::from_code(TreCode::Q0304, "PostgreSQL is temporarily unavailable")),
    }
}

fn cart_id(req: &Req<State>) -> Result<i64, TreError> {
    req.param("id").map_err(|_| TreError::from_code(TreCode::Q0301, "Cart not found"))
}

fn cart_location(req: &Req<State>) -> String {
    match cart_id(req) {
        Ok(id) => format!("/carts/{id}"),
        Err(_) => "/".to_owned(),
    }
}

async fn load_cart(req: Req<State>) -> Result<Cart, TreError> {
    let id = cart_id(&req)?;
    let state = req.state();
    let rows = db_call(&state.selects, state.db.query(READ_CART, &[&id])).await?;
    let first = rows.first().ok_or_else(|| TreError::from_code(TreCode::Q0301, "Cart not found"))?;
    let empty = read::<Option<i64>>(first, "item_id")?.is_none();
    let lines = if empty { Vec::new() } else {
        let removal_cart = state.mutation_forms.then_some(id);
        rows.iter().map(|row| read_line(row, removal_cart)).collect::<Result<_, _>>()?
    };
    Ok(Cart { lines, summary: read_summary(first, empty, state.mutation_forms)? })
}

fn number(fields: &FormFields, name: &str) -> Result<i64, TreError> {
    fields.get(name).and_then(|value| value.parse().ok()).filter(|&value| value >= 0)
        .ok_or_else(|| TreError::from_code(TreCode::Q0302, format!("Invalid {name}")))
}

async fn change_quantity(req: Req<State>, fields: FormFields) -> Result<CartUpdate, TreError> {
    let id = cart_id(&req)?;
    let item = number(&fields, "item")?.to_string();
    let revision = number(&fields, "revision")?;
    let quantity = number(&fields, "quantity")?;
    if !(1..=9).contains(&quantity) {
        return Err(TreError::from_code(TreCode::Q0302, "Enter a quantity from 1 to 9."));
    }
    let quantity = quantity as i32;
    let state = req.state();
    let row = db_call(&state.updates, state.db.query_opt(CHANGE_QUANTITY, &[&id, &item, &quantity, &revision]))
        .await?
        .ok_or_else(stale_item)?;
    Ok(CartUpdate {
        line: read_line(&row, state.mutation_forms.then_some(id))?,
        summary: read_summary(&row, false, state.mutation_forms)?,
    })
}

fn stale_item() -> TreError {
    let mut error = TreError::from_code(TreCode::Q0302, "This item changed. Reload the cart before saving.");
    error.status = 409;
    error
}

async fn remove_line(req: Req<State>, fields: FormFields) -> Result<CartRemoval, TreError> {
    let id = cart_id(&req)?;
    let item = number(&fields, "item")?;
    let key = item.to_string();
    let revision = number(&fields, "revision")?;
    let state = req.state();
    let row = db_call(&state.updates, state.db.query_opt(REMOVE_LINE, &[&id, &key, &revision]))
        .await?
        .ok_or_else(stale_item)?;
    let summary = read_summary(&row, read(&row, "empty")?, state.mutation_forms)?;
    Ok(CartRemoval { line: RegionRemoval::new(item, summary.revision), summary })
}

async fn add_line(req: Req<State>, fields: FormFields) -> Result<CartUpdate, TreError> {
    let id = cart_id(&req)?;
    let item = number(&fields, "item")?;
    if !(1..=i64::from(CATALOG_SIZE)).contains(&item) {
        return Err(TreError::from_code(TreCode::Q0302, "Choose a product from the catalog."));
    }
    let item = item as i32;
    let revision = number(&fields, "revision")?;
    let state = req.state();
    let row = db_call(&state.updates, state.db.query_opt(ADD_LINE, &[&id, &item, &revision]))
        .await?
        .ok_or_else(|| {
            let mut error = TreError::from_code(TreCode::Q0302, "The cart changed or already contains this product. Reload the cart before adding it.");
            error.status = 409;
            error
        })?;
    Ok(CartUpdate {
        line: read_line(&row, state.mutation_forms.then_some(id))?,
        summary: read_summary(&row, false, state.mutation_forms)?,
    })
}

fn money(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

fn render_line(out: &mut HtmlWriter, line: &CartLine) {
    out.push_raw("<h2>");
    out.push_text(&line.name);
    out.push_raw(&format!(
        "</h2><p>Line total <output>{}</output></p>\
         <form method=\"post\" tre:enhance><input type=\"hidden\" name=\"item\" value=\"{}\">\
         <input type=\"hidden\" name=\"revision\" value=\"{}\">\
         <label>Quantity <input type=\"number\" name=\"quantity\" min=\"1\" max=\"9\" required value=\"{}\"></label>\
         <button type=\"submit\">Save quantity</button>",
        money(i64::from(line.price) * i64::from(line.quantity)), line.id, line.revision, line.quantity,
    ));
    if let Some(id) = line.removal_cart {
        out.push_raw(&format!(" <button type=\"submit\" formaction=\"/carts/{id}/remove\" formnovalidate>Remove item</button>"));
    }
    out.push_raw("</form>");
}

fn render_summary(out: &mut HtmlWriter, summary: &CartSummary) {
    out.push_raw("<h2>Cart total</h2><p><output>");
    out.push_raw(&money(summary.total_cents));
    out.push_raw("</output></p>");
    if summary.empty {
        out.push_raw("<p>Your cart is empty.</p>");
    }
    if summary.mutation_forms {
        out.push_raw(&format!(
            "<form method=\"post\" action=\"/carts/{}/add\" tre:enhance>\
             <input type=\"hidden\" name=\"revision\" value=\"{}\">\
             <label>Product ID <input type=\"number\" name=\"item\" min=\"1\" max=\"{CATALOG_SIZE}\" required></label>\
             <button type=\"submit\">Add product</button></form>",
            summary.id, summary.revision,
        ));
    }
}

fn render_cart(cart: Cart) -> Result<Response, TreError> {
    let mut out = HtmlWriter::new();
    out.doctype_head("Cart", &[], "<script type=\"module\">import { bootEnhancement } from '/_tre/enhance.js'; bootEnhancement(document);</script>");
    out.push_raw("<main data-tre-region-scope><h1>Shopping cart</h1><section aria-label=\"Products\">");
    let write_lines = |out: &mut HtmlWriter| {
        for line in &cart.lines {
            LINE.write(out, line);
        }
    };
    if cart.summary.mutation_forms { LINE.write_list(&mut out, write_lines); } else { write_lines(&mut out); }
    out.push_raw("</section>");
    SUMMARY.write(&mut out, &cart.summary);
    out.push_raw("</main>");
    out.end_document(None);
    Ok(Response::new(200).header("content-type", "text/html; charset=utf-8")
        .header("cache-control", "no-store").body(out.into_bytes()))
}

async fn direct_patch(req: Req<State>, fields: FormFields) -> Result<Response, TreError> {
    let changed = change_quantity(req, fields).await?;
    let mut out = HtmlWriter::with_capacity(512);
    out.push_raw(&format!("<div data-tre-region=\"cart-line\" data-tre-key=\"{}\" data-tre-revision=\"{}\">", changed.line.id, changed.line.revision));
    render_line(&mut out, &changed.line);
    out.push_raw(&format!("</div><div data-tre-region=\"cart-summary\" data-tre-key=\"{}\" data-tre-revision=\"{}\">", changed.summary.id, changed.summary.revision));
    render_summary(&mut out, &changed.summary);
    out.push_raw("</div>");
    Ok(Response::new(200).header("content-type", "application/vnd.tre.regions+html; charset=utf-8")
        .header("cache-control", "no-store").body(out.into_bytes()))
}

async fn browser_asset(req: Req<State>) -> Result<Response, giong_web::Error> {
    let bytes = req.state().assets.get(req.path()).ok_or_else(|| {
        giong_web::Error::not_found("asset_not_found", "Browser asset not found")
    })?;
    Ok(Response::new(200).header("content-type", "text/javascript; charset=utf-8")
        .header("cache-control", "no-cache").body(bytes.clone()))
}

fn main() -> std::io::Result<()> {
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("--manifest") {
        let change = CART_ACTION.manifest();
        let mut manifest = change.clone();
        manifest["actions"] = vec![change, REMOVE_ACTION.manifest(), ADD_ACTION.manifest()].into();
        println!("{manifest}");
        return Ok(());
    }
    let config = Config::from_url(&std::env::var("TRE_DATABASE_URL").map_err(std::io::Error::other)?)
        .map_err(std::io::Error::other)?;
    if mode.as_deref() == Some("--migrate") {
        return giong::block_on(async { Pool::new(config, 1).batch_execute(include_str!("../schema.sql")).await })
            .map_err(std::io::Error::other);
    }
    if mode.as_deref() == Some("--seed-removal-fixture") {
        let id = i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(std::io::Error::other)?.as_micros()).map_err(std::io::Error::other)?;
        giong::block_on(async {
            Pool::new(config, 1).execute(include_str!("../seed-removal-fixture.sql"), &[&id]).await
        }).map_err(std::io::Error::other)?;
        println!("{id}");
        return Ok(());
    }
    let benchmark = match mode.as_deref() {
        None => false,
        Some("--benchmark-tre" | "--benchmark-direct" | "--mutation-test") => true,
        Some(_) => return Err(std::io::Error::other("Unknown cart option")),
    };
    let mutation_forms = matches!(mode.as_deref(), None | Some("--mutation-test"));
    let direct = mode.as_deref() == Some("--benchmark-direct");
    let mut assets = tre_bundler::bundle_routes(&[], tre_bundler::BundleOptions::default()).assets;
    assets.insert("/_tre/enhance.js".into(), tre_bundler::build_enhance_asset());
    if ["/_tre/enhance.js", "/_tre/kernel.js"].iter().any(|path| assets.get(*path).is_none_or(Vec::is_empty)) {
        return Err(std::io::Error::other("Could not build cart browser assets"));
    }
    let assets = Arc::new(assets);
    let address = std::env::var("TRE_CART_ADDR").unwrap_or_else(|_| "127.0.0.1:8098".to_owned());
    giong::Builder::new().workers(1).shutdown_on_signals(true).build()?.run(move |_| {
        let state = State { db: Pool::new(config.clone(), 2), assets: assets.clone(), selects: Cell::new(0), updates: Cell::new(0), mutation_forms };
        let addr = address.clone();
        async move {
            let router = Router::new().get("/_tre/kernel.js", browser_asset).get("/_tre/enhance.js", browser_asset);
            let router = route_page(router, ROUTE, load_cart, render_cart);
            let router = if direct { route_form_action(router, ROUTE, 4096, direct_patch) } else { mount_change(router) };
            let router = if mutation_forms { mount_add(mount_remove(router)) } else { router };
            let router = if benchmark {
                router.get("/_bench/queries", |req: Req<State>| async move {
                    let state = req.state();
                    giong_web::json(200, &BTreeMap::from([("selects", state.selects.get()), ("updates", state.updates.get())]))
                })
            } else { router };
            let app = router.layer(RequestId::new()).layer(Compression::new())
                .layer(Timeout::new(Duration::from_secs(5))).build(state);
            let listener = TcpListener::bind(&addr).expect("listen for carts");
            eprintln!("[tre cart] driver={} listening on http://{addr}", giong::driver_kind());
            Server::new().serve(listener, app).await;
        }
    })
}
