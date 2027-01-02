#![cfg(all(feature = "http3", feature = "grpc"))]

use tre_router::transport::{GrpcConfig, Http3Config};

#[test]
fn tre_route_transport_qa_http3_and_grpc_configs() {
    // 1. Verify HTTP/3 Alt-Svc advertisement for a Tre route response
    let h3 = Http3Config {
        listen_addr: "127.0.0.1:8443".parse().unwrap(),
        alt_svc_port: 8443,
        max_age_secs: 86_400,
    };
    let resp = giong_http::Response::new(200)
        .header("alt-svc", &h3.alt_svc_header())
        .header("content-type", "text/html; charset=utf-8")
        .body(giong_http::Body::from("<h1>Tre HTTP/3 Route</h1>"));
    assert_eq!(resp.status(), 200);
    assert_eq!(h3.alt_svc_header(), "h3=\":8443\"; ma=86400");

    // 2. Verify GrpcConfig endpoint validation for ctx.grpc BFF calls
    std::env::set_var("TRE_GRPC_ENDPOINT", "http://127.0.0.1:50051");
    std::env::set_var("TRE_GRPC_TIMEOUT_MS", "2500");
    let grpc = GrpcConfig::from_env().expect("valid grpc env").expect("configured");
    assert_eq!(grpc.endpoint, "http://127.0.0.1:50051");
    assert_eq!(grpc.timeout.as_millis(), 2500);
    std::env::remove_var("TRE_GRPC_ENDPOINT");
    std::env::remove_var("TRE_GRPC_TIMEOUT_MS");
}
