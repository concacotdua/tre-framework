use std::cell::Cell;
use std::collections::BTreeMap;
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use giong::net::TcpListener;
use giong_postgres::{Config, Pool, Row};
use giong_web::middleware::{RequestId, Timeout};
use giong_web::{Req, Response, Router, Server};
use serde_json::json;
use tre_bundler::{bundle_routes, BundleOptions, CompiledRouteModule};
use tre_core::{AotComponent, ContainerId, TreCode, TreError};
use tre_router::{
    route_page, route_region_action, CacheResource, CachedRegion, FormFields, PublicRegionCache,
    PublicRegionInvalidations, Region,
};
use tre_ssr::{render_aot_component, AotRenderContext, HtmlWriter};

const CATALOG: &str = "/catalog";
const DETAIL: &str = "/products/{id}";
const EDIT: &str = "/admin/products/{id}";
const READ_PRODUCT: &str = "SELECT id, title, revision FROM tre_catalog_products WHERE id = $1";
const EDIT_PRODUCT: &str = "UPDATE tre_catalog_products SET title = $2, revision = revision + 1 \
    WHERE id = $1 AND revision = $3 RETURNING id, title, revision";
const TTL: Duration = Duration::from_secs(30);
const CAPACITY: NonZeroUsize = NonZeroUsize::new(32).unwrap();
const MAX_FRAGMENT_BYTES: NonZeroUsize = NonZeroUsize::new(8 * 1024).unwrap();
const PRODUCT_COUNT: i64 = 24;
const FEATURED: ProductId = ProductId(1);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ProductId(i64);

struct Product {
    id: ProductId,
    title: String,
    revision: i64,
}

static PRODUCT: CacheResource<Product, ProductId> = CacheResource::new("product", |product| product.id);
static CARD: CachedRegion<Product, ProductId> = CachedRegion::new("featured-product", &PRODUCT);
static PRODUCT_DETAIL: CachedRegion<Product, ProductId> = CachedRegion::new("product-detail", &PRODUCT);
static PRODUCT_EDITOR: Region<Product> = Region::new(
    "product-editor",
    |product| product.id.0,
    |product| product.revision,
    render_editor,
);

struct State {
    db: Pool,
    cache: Option<PublicRegionCache<ProductId>>,
    build: Arc<Build>,
    reads: Cell<u64>,
    writes: Cell<u64>,
    renders: Cell<u64>,
}

struct Build {
    template: AotComponent,
    assets: BTreeMap<String, Vec<u8>>,
}

impl Build {
    fn new() -> std::io::Result<Self> {
        let output = tre_compiler::compile_module("product.tsx", include_str!("../product.tsx"))
            .map_err(|errors| std::io::Error::other(format!("{errors:?}")))?;
        let template = output.aot_components.first().cloned()
            .ok_or_else(|| std::io::Error::other("Product template is missing"))?;
        let route = CompiledRouteModule { route_pattern: DETAIL.into(), output };
        let mut assets = bundle_routes(&[route], BundleOptions::default()).assets;
        assets.insert("/_tre/enhance.js".into(), tre_bundler::build_enhance_asset());
        if ["/_tre/kernel.js", "/_tre/enhance.js"].iter().any(|path| assets.get(*path).is_none_or(Vec::is_empty)) {
            return Err(std::io::Error::other("Could not build catalog browser assets"));
        }
        Ok(Self { template, assets })
    }
}

fn missing_product() -> TreError {
    TreError::from_code(TreCode::Q0301, "Product not found")
}

fn product_id(req: &Req<State>) -> Result<ProductId, TreError> {
    let id = req.param::<i64>("id").map_err(|_| missing_product())?;
    if !(1..=PRODUCT_COUNT).contains(&id) {
        return Err(missing_product());
    }
    Ok(ProductId(id))
}

fn decode_product(row: Row) -> Result<Product, TreError> {
    let malformed = |_| TreError::from_code(TreCode::Q0202, "Invalid PostgreSQL product row");
    Ok(Product {
        id: ProductId(row.get("id").map_err(malformed)?),
        title: row.get("title").map_err(malformed)?,
        revision: row.get("revision").map_err(malformed)?,
    })
}

async fn query<T>(operation: impl Future<Output = Result<T, giong_postgres::Error>>) -> Result<T, TreError> {
    match giong::time::timeout(Duration::from_secs(1), operation).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) if !error.is_transient() => {
            eprintln!("[tre catalog] PostgreSQL: {error}");
            Err(TreError::from_code(TreCode::Q0202, "Catalog query failed"))
        }
        _ => Err(TreError::from_code(TreCode::Q0304, "PostgreSQL is temporarily unavailable")),
    }
}

async fn read_product(state: &State, id: ProductId) -> Result<Product, TreError> {
    state.reads.set(state.reads.get() + 1);
    let row = query(state.db.query_opt(READ_PRODUCT, &[&id.0])).await?.ok_or_else(missing_product)?;
    decode_product(row)
}

async fn edit_product(req: Req<State>, fields: FormFields) -> Result<Product, TreError> {
    let id = product_id(&req)?;
    let title = fields.get("title").map(|value| value.trim()).unwrap_or_default();
    if title.is_empty() || title.chars().count() > 80 {
        return Err(TreError::from_code(TreCode::Q0302, "Enter a product name between 1 and 80 characters."));
    }
    let revision = fields.get("revision").and_then(|value| value.parse::<i64>().ok())
        .filter(|revision| *revision > 0)
        .ok_or_else(|| TreError::from_code(TreCode::Q0302, "Invalid product revision"))?;
    let state = req.state();
    state.writes.set(state.writes.get() + 1);
    let updated = query(state.db.query_opt(EDIT_PRODUCT, &[&id.0, &title, &revision])).await?;
    let row = updated.ok_or_else(|| {
        let mut error = TreError::from_code(TreCode::Q0302, "This product changed. Reload before saving.");
        error.status = 409;
        error
    })?;
    let product = decode_product(row)?;
    if let Some(cache) = &state.cache {
        PRODUCT.invalidate_committed(cache, &product);
    }
    Ok(product)
}

fn render_card(out: &mut HtmlWriter, product: &Product) {
    out.push_raw(&format!("<article data-revision=\"{}\"><h2><a href=\"/products/{}\">", product.revision, product.id.0));
    out.push_text(&product.title);
    out.push_raw("</a></h2></article>");
}

fn render_editor(out: &mut HtmlWriter, product: &Product) {
    out.push_raw("<h2>");
    out.push_text(&product.title);
    out.push_raw(&format!("</h2><form method=\"post\" tre:enhance>\
        <input name=\"revision\" type=\"hidden\" value=\"{}\">\
        <label>Product name <input name=\"title\" maxlength=\"80\" required></label>\
        <button type=\"submit\">Save product</button></form>", product.revision));
}

fn document(title: &str, kernel: bool, enhancement: bool) -> HtmlWriter {
    let mut out = HtmlWriter::new();
    let head = if enhancement {
        "<script type=\"module\">import { bootEnhancement } from '/_tre/enhance.js'; bootEnhancement(document);</script>"
    } else if kernel {
        "<script type=\"module\" src=\"/_tre/kernel.js\"></script>"
    } else {
        ""
    };
    out.doctype_head(title, &[], head);
    out.push_raw("<nav><a href=\"/catalog\">Catalog</a></nav><main><h1>");
    out.push_text(title);
    out.push_raw("</h1>");
    out
}

fn html(mut out: HtmlWriter) -> Response {
    out.push_raw("</main>");
    out.end_document(None);
    Response::new(200).header("content-type", "text/html; charset=utf-8")
        .header("cache-control", "no-store").body(out.into_bytes())
}

async fn public_page(req: Req<State>, detail: bool) -> Result<Response, TreError> {
    let state = req.state();
    let id = if detail { product_id(&req)? } else { FEATURED };
    let region = if detail { &PRODUCT_DETAIL } else { &CARD };
    let fragment = region.read(state.cache.as_ref(), id, || read_product(state, id), |out, product| {
        state.renders.set(state.renders.get() + 1);
        if detail {
            let context = AotRenderContext {
                dynamics: BTreeMap::from([
                    ("props.title".into(), product.title.clone()),
                    ("props.revision".into(), product.revision.to_string()),
                ]),
                ..Default::default()
            };
            render_aot_component(&state.build.template, &ContainerId::new(format!("product-{}", id.0)), &context, out)?;
        } else {
            render_card(out, product);
        }
        Ok(())
    }).await?;
    let mut out = document(if detail { "Product details" } else { "Catalog" }, detail, false);
    out.push_raw(&fragment);
    if !detail {
        out.push_raw("<h2>All products</h2><ul>");
        for id in 1..=PRODUCT_COUNT {
            out.push_raw(&format!("<li><a href=\"/products/{id}\">View product {id}</a></li>"));
        }
        out.push_raw("</ul>");
    }
    Ok(html(out))
}

async fn browser_asset(req: Req<State>) -> Result<Response, giong_web::Error> {
    let bytes = req.state().build.assets.get(req.path()).ok_or_else(|| {
        giong_web::Error::not_found("asset_not_found", "Browser asset not found")
    })?;
    Ok(Response::new(200).header("content-type", "text/javascript; charset=utf-8")
        .header("cache-control", "no-cache").body(bytes.clone()))
}

fn main() -> std::io::Result<()> {
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("--manifest") {
        println!("{}", json!({"version": 1, "reads": [CARD.manifest(CATALOG), PRODUCT_DETAIL.manifest(DETAIL)],
            "mutations": [PRODUCT.invalidation_manifest(EDIT)]}));
        return Ok(());
    }
    let config = Config::from_url(&std::env::var("TRE_DATABASE_URL").map_err(std::io::Error::other)?)
        .map_err(std::io::Error::other)?;
    if mode.as_deref() == Some("--migrate") {
        return giong::block_on(async { Pool::new(config, 1).batch_execute(include_str!("../schema.sql")).await })
            .map_err(std::io::Error::other);
    }
    let (cached, benchmark) = match mode.as_deref() {
        None => (true, false),
        Some("--bench-cache") => (true, true),
        Some("--bench-direct") => (false, true),
        Some("--bench-shared") => (true, true),
        Some(_) => return Err(std::io::Error::other("Unknown catalog option")),
    };
    // The editor is for a local fixture and has no account system.
    let port = std::env::var("TRE_CATALOG_PORT").unwrap_or_else(|_| "8104".into())
        .parse::<u16>().map_err(std::io::Error::other)?;
    let workers = if mode.as_deref() == Some("--bench-shared") { 2 } else { 1 };
    port.checked_add((workers - 1) as u16).ok_or_else(|| std::io::Error::other("Catalog ports exceed u16"))?;
    let invalidations = (workers > 1).then(|| PublicRegionInvalidations::new(CAPACITY));
    let build = Arc::new(Build::new()?);
    giong::Builder::new().workers(workers).shutdown_on_signals(true).build()?.run(move |worker| {
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port + worker as u16);
        let state = State {
            db: Pool::new(config.clone(), 2),
            cache: cached.then(|| {
                let cache = PublicRegionCache::new(CAPACITY, MAX_FRAGMENT_BYTES, TTL);
                match &invalidations {
                    Some(invalidations) => cache.with_invalidations(invalidations.clone()),
                    None => cache,
                }
            }),
            build: build.clone(),
            reads: Cell::default(),
            writes: Cell::default(),
            renders: Cell::default(),
        };
        async move {
            let mut router = Router::new().get(CATALOG, |req| async move {
                Ok(public_page(req, false).await.unwrap_or_else(|err| tre_router::tre_error_response(&err)))
            }).get(DETAIL, |req| async move {
                Ok(public_page(req, true).await.unwrap_or_else(|err| tre_router::tre_error_response(&err)))
            }).get("/_tre/{file}", browser_asset);
            router = route_page(router, EDIT, |req| async move {
                read_product(req.state(), product_id(&req)?).await
            }, |product| {
                let mut out = document("Edit product", false, true);
                PRODUCT_EDITOR.write(&mut out, &product);
                Ok(html(out))
            });
            router = route_region_action(router, EDIT, 4096, &PRODUCT_EDITOR, edit_product);
            if benchmark {
                router = router.get("/_bench/catalog", |req: Req<State>| async move {
                    let state = req.state();
                    giong_web::json(200, &BTreeMap::from([
                        ("reads", state.reads.get()), ("writes", state.writes.get()), ("renders", state.renders.get()),
                    ]))
                });
            }
            let app = router.layer(RequestId::new()).layer(Timeout::new(Duration::from_secs(5))).build(state);
            let listener = TcpListener::bind(std::net::SocketAddr::V4(address)).expect("listen for catalog");
            eprintln!("[tre catalog] driver={} listening on http://{address}", giong::driver_kind());
            Server::new().serve(listener, app).await;
        }
    })
}
