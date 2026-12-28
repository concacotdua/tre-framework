use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result};
use giong::net::TcpListener;
use giong_http::{Request, Response, Server, Version};
use giong_quic::{Endpoint, ServerConfig};
use giong_tls::{Certificates, TlsAcceptor};

fn reply(req: Request, alt_svc: &str) -> Response {
    let transport = match req.version() {
        Version::Http3 => "h3",
        Version::Http11 => "http/1.1",
        _ => "other",
    };
    let response = match req.path() {
        "/health" => Response::text("tre-full-giong"),
        "/payload" => Response::new(200).body(vec![0x5a; 128 * 1024]),
        _ => Response::new(404).body("missing"),
    };
    response
        .header("alt-svc", alt_svc)
        .header("x-bench-transport", transport)
}

fn main() -> Result<()> {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("missing certificate directory")?,
    );
    let issued = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let pem = issued.cert.pem();
    let key = issued.key_pair.serialize_pem();
    std::fs::write(dir.join("cert.pem"), &pem)?;
    std::fs::write(dir.join("cert.der"), issued.cert.der())?;
    let tcp_tls =
        TlsAcceptor::with_certificates(&Certificates::from_pem(pem.as_bytes(), key.as_bytes())?)?;
    let udp_tls = ServerConfig::from_pem(pem.as_bytes(), key.as_bytes())?.alpn(&[b"h3"]);

    giong::Builder::new()
        .workers(1)
        .recv_buffers(128, giong::net::GRO_RECV_BUFFER)
        .shutdown_on_signals(true)
        .build()?
        .run(move |_| {
            let (tcp_tls, udp_tls) = (tcp_tls.clone(), udp_tls.clone());
            async move {
                let tcp = TcpListener::bind("127.0.0.1:0").expect("bind HTTPS");
                let udp =
                    Endpoint::server("127.0.0.1:0".parse().unwrap(), udp_tls).expect("bind QUIC");
                let udp_port = udp.local_addr().unwrap().port();
                let alt_svc = format!("h3=\":{udp_port}\"; ma=60");
                println!(
                    "{}",
                    serde_json::json!({
                        "tcp": tcp.local_addr().unwrap(),
                        "udp": udp.local_addr().unwrap(),
                        "driver": giong::driver_kind().to_string(),
                    })
                );
                let tcp_alt = alt_svc.clone();
                let tcp_task = giong::spawn(async move {
                    Server::new()
                        .request_timeout(Duration::from_secs(4))
                        .serve_tls(tcp, tcp_tls, move |request| {
                            std::future::ready(reply(request, &tcp_alt))
                        })
                        .await;
                });
                Server::new()
                    .request_timeout(Duration::from_secs(4))
                    .serve_h3(udp, move |request| {
                        std::future::ready(reply(request, &alt_svc))
                    })
                    .await;
                let _ = tcp_task.await;
            }
        })?;
    Ok(())
}
