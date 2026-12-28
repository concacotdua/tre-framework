use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{ensure, Context, Result};
use bytes::{Buf, Bytes};
use futures::{stream, StreamExt};

type Sender = h3::client::SendRequest<h3_quinn::OpenStreams, Bytes>;

async fn fetch(mut sender: Sender, origin: &str, path: &str, alt_svc: &str) -> Result<u128> {
    let start = Instant::now();
    let request = http::Request::builder()
        .uri(format!("{origin}{path}"))
        .body(())?;
    let mut stream = sender.send_request(request).await?;
    stream.finish().await?;
    let response = stream.recv_response().await?;
    ensure!(response.headers()["x-bench-transport"] == "h3");
    ensure!(response.headers()["alt-svc"] == alt_svc);

    let mut body = Vec::new();
    while let Some(mut chunk) = stream.recv_data().await? {
        let len = chunk.remaining();
        ensure!(
            body.len() + len <= 128 * 1024,
            "fixture response exceeded its budget"
        );
        body.extend_from_slice(&chunk.copy_to_bytes(len));
    }
    match path {
        "/payload" => ensure!(
            response.status() == 200 && body.len() == 128 * 1024 && body.iter().all(|&b| b == 0x5a)
        ),
        "/health" => ensure!(response.status() == 200 && body == b"tre-full-giong"),
        _ => ensure!(response.status() == 404 && body == b"missing"),
    }
    Ok(start.elapsed().as_micros())
}

async fn connected_batch(
    endpoint: &quinn::Endpoint,
    addr: SocketAddr,
    origin: &str,
    alt_svc: &str,
) -> Result<(u128, Vec<u128>)> {
    let start = Instant::now();
    let conn = endpoint.connect(addr, "localhost")?.await?;
    let handshake_us = start.elapsed().as_micros();
    let alpn = conn
        .handshake_data()
        .context("missing QUIC handshake data")?
        .downcast::<quinn::crypto::rustls::HandshakeData>()
        .map_err(|_| anyhow::anyhow!("wrong TLS backend"))?;
    ensure!(
        alpn.protocol.as_deref() == Some(b"h3"),
        "ALPN did not negotiate h3"
    );

    let (mut driver, sender) = h3::client::new(h3_quinn::Connection::new(conn.clone())).await?;
    let drive = tokio::spawn(async move { std::future::poll_fn(|cx| driver.poll_close(cx)).await });
    let result = stream::iter(0..24)
        .map(|index| {
            let path = match index % 6 {
                0 => "/payload",
                1 => "/missing",
                _ => "/health",
            };
            fetch(sender.clone(), origin, path, alt_svc)
        })
        .buffer_unordered(8)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>>>();
    conn.close(0u32.into(), b"done");
    drive.abort();
    Ok((handshake_us, result?))
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let cert = PathBuf::from(args.next().context("missing DER certificate")?);
    let addr: SocketAddr = args
        .next()
        .context("missing advertised UDP address")?
        .parse()?;
    ensure!(addr.ip().is_loopback(), "smoke only targets loopback");
    let origin = args.next().context("missing HTTPS origin")?;
    let alt_svc = args.next().context("missing Alt-Svc")?;

    let mut roots = rustls::RootCertStore::empty();
    roots.add(rustls::pki_types::CertificateDer::from(std::fs::read(
        cert,
    )?))?;
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let client_config = quinn::ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(tls)?,
    ));

    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse()?)?;
        endpoint.set_default_client_config(client_config);
        let (mut handshakes, mut requests) = (Vec::new(), Vec::new());
        for _ in 0..8 {
            let (handshake, batch) = tokio::time::timeout(
                Duration::from_secs(8), connected_batch(&endpoint, addr, &origin, &alt_svc),
            ).await??;
            handshakes.push(handshake);
            requests.extend(batch);
        }
        println!("{}", serde_json::json!({
            "client": "h3/quinn", "alpn": "h3", "handshake_us": handshakes, "request_us": requests,
        }));
        Ok(())
    })
}
