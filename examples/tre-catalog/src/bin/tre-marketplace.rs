use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;

use giong::net::TcpListener;
use giong_web::middleware::Compression;
use giong_web::{Error, Req, Response, Router, Server};
use tre_bundler::{bundle_routes, BundleOptions, CompiledRouteModule};
use tre_core::{ContainerId, TreError};
use tre_ssr::{render_aot_component, AotRenderContext, HtmlWriter};

const ROUTE: &str = "/marketplace";
const CARDS: [usize; 3] = [12, 48, 192];
const COLLECTION: [(&str, &str); 8] = [
    ("Trail daypack", "Travel"), ("Field bottle", "Outdoors"), ("Weekender pouch", "Travel"),
    ("River tote", "Everyday"), ("Summit blanket", "Outdoors"), ("Studio mug", "Home"),
    ("Roam cap", "Everyday"), ("Terra lantern", "Home"),
];

struct Fixture {
    pages: BTreeMap<usize, Vec<u8>>,
    assets: BTreeMap<String, Vec<u8>>,
}

fn build() -> std::io::Result<Fixture> {
    let output = tre_compiler::compile_module("marketplace/card.tsx", include_str!("../../marketplace/card.tsx"))
        .map_err(|errors| std::io::Error::other(format!("{errors:?}")))?;
    let template = output.aot_components.first().ok_or_else(|| std::io::Error::other("Product card template is missing"))?;
    let pages = CARDS.into_iter().map(|count| {
        let mut html = HtmlWriter::new();
        html.doctype_head("Field Supply Marketplace", &[], "<link rel=\"stylesheet\" href=\"/_tre/marketplace.css\"><script type=\"module\" src=\"/_tre/marketplace.js\"></script>");
        html.push_raw("<main><h1>Field Supply</h1><p>Browse the collection and compare items.</p><div class=\"grid\">");
        for index in 0..count {
            let id = index + 1;
            let (name, category) = COLLECTION[index % COLLECTION.len()];
            let context = AotRenderContext {
                dynamics: BTreeMap::from([
                    ("props.name".into(), format!("{name} {id}")),
                    ("props.category".into(), category.into()),
                    ("props.price".into(), format!("${}.00", 18 + index % 47)),
                    ("props.url".into(), format!("/product/{id}")),
                ]),
                ..Default::default()
            };
            render_aot_component(&template, &ContainerId::new(format!("product-{id}")), &context, &mut html)?;
        }
        html.push_raw("</div></main>");
        html.end_document(None);
        Ok((count, html.into_bytes()))
    }).collect::<Result<BTreeMap<_, _>, TreError>>().map_err(|err| std::io::Error::other(err.what))?;
    let module = CompiledRouteModule { route_pattern: ROUTE.into(), output };
    let mut assets = bundle_routes(&[module], BundleOptions { cluster_small_chunks: false, ..Default::default() }).assets;
    assets.insert("/_tre/marketplace.js".into(), include_bytes!("../../marketplace/probe.js").to_vec());
    assets.insert("/_tre/marketplace.css".into(), include_bytes!("../../marketplace/style.css").to_vec());
    Ok(Fixture { pages, assets })
}

async fn page(req: Req<Arc<Fixture>>) -> Result<Response, Error> {
    let count = req.query_param::<usize>("cards")?.unwrap_or(48);
    let page = req.state().pages.get(&count).ok_or_else(|| Error::not_found("marketplace_size", "Unknown fixture size"))?;
    Ok(Response::new(200).header("content-type", "text/html; charset=utf-8")
        .header("cache-control", "no-store").body(page.clone()))
}

async fn asset(req: Req<Arc<Fixture>>) -> Result<Response, Error> {
    let path = req.path();
    let bytes = req.state().assets.get(path).ok_or_else(|| Error::not_found("marketplace_asset", "Unknown fixture asset"))?;
    let media_type = if path.ends_with(".css") { "text/css" } else { "text/javascript" };
    Ok(Response::new(200).header("content-type", media_type).header("cache-control", "no-store").body(bytes.clone()))
}

async fn product(req: Req<Arc<Fixture>>) -> Result<Response, Error> {
    let id = req.param::<usize>("id")?;
    if !(1..=192).contains(&id) {
        return Err(Error::not_found("marketplace_product", "Unknown product"));
    }
    let (name, category) = COLLECTION[(id - 1) % COLLECTION.len()];
    let mut html = HtmlWriter::new();
    html.doctype_head(name, &[], "<link rel=\"stylesheet\" href=\"/_tre/marketplace.css\">");
    html.push_raw(&format!("<main><h1>{name} {id}</h1><p>{category}</p><a href=\"/marketplace\">Back to marketplace</a></main>"));
    html.end_document(None);
    Ok(Response::new(200).header("content-type", "text/html; charset=utf-8").body(html.into_bytes()))
}

fn main() -> std::io::Result<()> {
    let fixture = Arc::new(build()?);
    let port = std::env::var("TRE_MARKETPLACE_PORT").unwrap_or_else(|_| "8112".into()).parse()
        .map_err(std::io::Error::other)?;
    let address = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    giong::Builder::new().workers(1).shutdown_on_signals(true).build()?.run(move |_| {
        let app = Router::new().get(ROUTE, page).get("/_tre/{file}", asset).get("/product/{id}", product)
            .layer(Compression::new()).build(fixture.clone());
        async move {
            let listener = TcpListener::bind(address).expect("listen for marketplace");
            eprintln!("[tre marketplace] driver={} listening on http://{address}", giong::driver_kind());
            Server::new().serve(listener, app).await;
        }
    })
}
