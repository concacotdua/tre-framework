use std::{
    io,
    time::{Duration, Instant},
};

use anyhow::{bail, ensure, Context, Result};
use futures::{future::try_join_all, stream, StreamExt};
use giong::net::TcpListener;
use giong_grpc::{CallOptions, Channel, Code, Reply, Status};
use giong_http::{client::Client, Handler, Request, Response, Server, Version};
use serde::{Deserialize, Serialize};

mod pb {
    include!(concat!(env!("OUT_DIR"), "/giong_proto.rs"));
}

use pb::bench::v1::{
    inventory::{Inventory, InventoryClient, InventoryServer},
    LookupReply, LookupRequest,
};

const TIMEOUT: Duration = Duration::from_secs(2);
const SERVICES: usize = 4;
const DESCRIPTION: &str =
    "Loopback inventory item with a synthetic product description for the Tre BFF comparison. ";

#[derive(Clone, Copy)]
enum Mode {
    Grpc,
    Json,
}

impl Mode {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "grpc" => Ok(Self::Grpc),
            "json" => Ok(Self::Json),
            _ => bail!("expected grpc or json"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Item<'a> {
    item_id: u32,
    service_id: u32,
    description: &'a str,
    stock: u32,
}

fn item(id: u32, service: u32, description: &str) -> Item<'_> {
    Item {
        item_id: id,
        service_id: service,
        description,
        stock: (id + service) % 100,
    }
}

struct Service {
    id: u32,
    description: String,
}

struct H2Service(giong_grpc::Server);

impl Handler for H2Service {
    fn stream_body(&self, req: &Request) -> Option<u64> {
        self.0.stream_body(req)
    }

    async fn call(&self, req: Request) -> Response {
        assert_eq!(req.version(), Version::Http2);
        self.0.call(req).await
    }
}

impl Inventory for Service {
    async fn lookup(
        &self,
        request: giong_grpc::Request<LookupRequest<'static>>,
    ) -> Result<Reply<LookupReply<'static>>, Status> {
        let id = request.message()?.item_id();
        if id >= 1_000_000 {
            return Err(Status::new(
                Code::InvalidArgument,
                "item ID outside fixture",
            ));
        }
        let row = item(id, self.id, &self.description);
        Reply::new(&LookupReply {
            item_id: row.item_id,
            service_id: row.service_id,
            description: row.description,
            stock: row.stock,
            ..Default::default()
        })
    }
}

fn id_from_path(request: &Request, prefix: &str) -> Option<u32> {
    let id: u32 = request.path().strip_prefix(prefix)?.parse().ok()?;
    (id < 1_000_000).then_some(id)
}

fn ready(listener: &TcpListener) {
    println!(
        "{}",
        serde_json::json!({
            "addr": listener.local_addr().unwrap(),
            "driver": giong::driver_kind().to_string(),
        })
    );
}

async fn serve_service(mode: Mode, service_id: u32) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind service");
    let description = DESCRIPTION.repeat(8);
    ready(&listener);
    let server = Server::new().request_timeout(TIMEOUT);
    match mode {
        Mode::Grpc => {
            let router =
                giong_grpc::Server::new()
                    .max_message_size(4096)
                    .add(InventoryServer::new(Service {
                        id: service_id,
                        description,
                    }));
            server
                .http2_prior_knowledge(true)
                .serve(listener, H2Service(router))
                .await;
        }
        Mode::Json => {
            server
                .serve(listener, move |req: Request| {
                    let reply = match id_from_path(&req, "/items/") {
                        Some(id) if req.version() == Version::Http11 => {
                            let body =
                                serde_json::to_vec(&item(id, service_id, &description)).unwrap();
                            Response::new(200)
                                .header("content-type", "application/json")
                                .body(body)
                        }
                        _ => Response::new(400),
                    };
                    std::future::ready(reply)
                })
                .await;
        }
    }
}

fn http_client() -> Client {
    Client::builder()
        .http2(false)
        .timeout(TIMEOUT)
        .connect_timeout(TIMEOUT)
        .max_connections_per_host(16)
        .max_response_size(4096)
        .build()
}

enum Upstream {
    Grpc(InventoryClient),
    Json { client: Client, base: String },
}

impl Upstream {
    fn new(mode: Mode, endpoint: &str) -> Result<Self> {
        let base = format!("http://{endpoint}");
        Ok(match mode {
            Mode::Grpc => Self::Grpc(InventoryClient::new(Channel::new(&base)?)),
            Mode::Json => Self::Json {
                client: http_client(),
                base,
            },
        })
    }

    async fn lookup(&self, id: u32, expected_service: u32, description: &str) -> Result<u32> {
        match self {
            Self::Grpc(client) => {
                let reply = client
                    .lookup(
                        &LookupRequest {
                            item_id: id,
                            ..Default::default()
                        },
                        CallOptions::new().timeout(TIMEOUT),
                    )
                    .await?;
                let row = reply.message()?;
                validate(
                    Item {
                        item_id: row.item_id(),
                        service_id: row.service_id(),
                        description: row.description(),
                        stock: row.stock(),
                    },
                    id,
                    expected_service,
                    description,
                )
            }
            Self::Json { client, base } => {
                let response = client.get(&format!("{base}/items/{id}")).send().await?;
                ensure!(response.status() == 200 && response.version() == Version::Http11);
                validate(
                    serde_json::from_slice(response.body())?,
                    id,
                    expected_service,
                    description,
                )
            }
        }
    }
}

fn validate(row: Item<'_>, id: u32, service: u32, description: &str) -> Result<u32> {
    let want = item(id, service, description);
    ensure!(
        row.item_id == want.item_id
            && row.service_id == want.service_id
            && row.description == want.description
            && row.stock == want.stock,
        "service returned different data"
    );
    Ok(row.stock)
}

async fn serve_bff(mode: Mode, addrs: Vec<String>) {
    let upstreams = addrs
        .iter()
        .map(|addr| Upstream::new(mode, addr))
        .collect::<Result<Vec<_>>>()
        .expect("create loader clients");
    let upstreams = std::rc::Rc::new(upstreams);
    let description = std::rc::Rc::new(DESCRIPTION.repeat(8));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind BFF");
    ready(&listener);
    Server::new()
        .request_timeout(Duration::from_secs(3))
        .serve(listener, move |req: Request| {
            let upstreams = upstreams.clone();
            let description = description.clone();
            async move {
                let Some(id) = id_from_path(&req, "/load/") else {
                    return Response::new(404);
                };
                let start = Instant::now();
                let values =
                    try_join_all(upstreams.iter().enumerate().map(|(index, upstream)| {
                        upstream.lookup(id, index as u32 + 1, &description)
                    }))
                    .await;
                match values {
                    Ok(values) => Response::text(values.iter().sum::<u32>().to_string())
                        .header("x-loader-us", start.elapsed().as_micros().to_string()),
                    Err(error) => {
                        eprintln!("{error:#}");
                        Response::new(502)
                    }
                }
            }
        })
        .await;
}

#[derive(Serialize)]
struct Sample {
    id: u32,
    total_us: u128,
    loader_us: u64,
}

async fn run_load(addr: &str, count: u32, concurrency: usize) -> Result<()> {
    let client = http_client();
    let url = format!("http://{addr}");
    let start = Instant::now();
    let samples = stream::iter(0..count)
        .map(|id| {
            let client = &client;
            let url = &url;
            async move {
                let timestamp = Instant::now();
                let response = client.get(&format!("{url}/load/{id}")).send().await?;
                let total_us = timestamp.elapsed().as_micros();
                let expected = (1..=SERVICES as u32)
                    .map(|n| (id + n) % 100)
                    .sum::<u32>()
                    .to_string();
                ensure!(
                    response.status() == 200 && response.body() == expected.as_bytes(),
                    "loader {id}"
                );
                let (name, time) = response
                    .headers()
                    .find(|(name, _)| name.eq_ignore_ascii_case("x-loader-us"))
                    .context("missing loader timing")?;
                let _ = name;
                Ok::<_, anyhow::Error>(Sample {
                    id,
                    total_us,
                    loader_us: std::str::from_utf8(time)?.parse()?,
                })
            }
        })
        .buffer_unordered(concurrency)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    let elapsed_us = start.elapsed().as_micros();
    println!(
        "{}",
        serde_json::json!({
            "concurrency": concurrency, "elapsed_us": elapsed_us, "samples": samples,
        })
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = || giong::Builder::new().workers(1).shutdown_on_signals(true);
    match args.as_slice() {
        [command, mode, id] if command == "service" => {
            let (mode, id) = (Mode::parse(mode)?, id.parse()?);
            runtime().build()?.run(move |_| serve_service(mode, id))?;
        }
        [command, mode, hosts @ ..] if command == "bff" && hosts.len() == SERVICES => {
            let (mode, hosts) = (Mode::parse(mode)?, hosts.to_vec());
            runtime().build()?.run(move |_| serve_bff(mode, hosts.clone()))?;
        }
        [command, addr, count, concurrency] if command == "load" => {
            let (count, concurrency) = (count.parse()?, concurrency.parse()?);
            ensure!(count > 0 && count <= 100_000 && matches!(concurrency, 1..=16));
            runtime().block_on(async { run_load(addr, count, concurrency).await.map_err(io::Error::other) })??;
        }
        _ => bail!("service <grpc|json> <id> | bff <grpc|json> <four addresses> | load <address> <count> <concurrency>"),
    }
    Ok(())
}
