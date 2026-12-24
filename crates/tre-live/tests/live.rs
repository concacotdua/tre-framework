use std::time::Duration;

use giong::net::{TcpListener, TcpStream};
use giong_http::{Request, Server};
use tre_core::{Snapshot, SnapshotValue};
use tre_live::{LiveBroker, LiveHub};

async fn read_until(stream: &TcpStream, complete: impl Fn(&str) -> bool) -> String {
    giong::time::timeout(Duration::from_secs(3), async {
        let mut response = String::new();
        while !complete(&response) {
            let bytes = stream.recv().await.expect("read live response");
            assert!(!bytes.is_empty(), "stream ended before expected event");
            response.push_str(&String::from_utf8_lossy(&bytes));
        }
        response
    }).await.expect("timed out reading live stream")
}

async fn connect(port: u16, cursor: Option<&str>) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).await.expect("connect");
    let header = cursor.map_or_else(String::new, |id| format!("Last-Event-ID: {id}\r\n"));
    let request = format!("GET /_tre/live HTTP/1.1\r\nHost: localhost\r\n{header}\r\n");
    let (result, _) = stream.write_all(request.into_bytes()).await;
    result.expect("write request");
    stream
}

#[test]
fn live_broker_streams_initial_and_cross_hub_sse_deltas() {
    giong::block_on(async {
        let hub = LiveHub::new();
        let rx = hub.register_worker(16);
        let broker = LiveBroker::new(hub.clone());
        broker.register_topic("ticker:btc", SnapshotValue::I64(95_000));
        broker.spawn_hub_pump(rx);

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();

        let broker_srv = broker.clone();
        let _srv = giong::spawn(async move {
            let handler = move |_req: Request| {
                let b = broker_srv.clone();
                async move {
                    b.subscribe_sse(&["ticker:btc".to_string()])
                        .expect("subscribe")
                }
            };
            Server::new().serve(listener, handler).await;
        });

        let stream = connect(port, None).await;
        let collected = read_until(&stream, |text| text.contains("data: ready\n\n")).await;
        assert!(collected.contains("text/event-stream"));
        assert!(collected.contains("event: tre-delta"));

        // Broadcast a cross-worker update through LiveHub
        hub.broadcast("ticker:btc", SnapshotValue::I64(96_500));
        let delta_text = read_until(&stream, |text| text.contains("data: ticker:btc|") && text.ends_with("\n\n\r\n")).await;
        let data_line = delta_text
            .lines()
            .find(|l| l.starts_with("data: ticker:btc|"))
            .expect("delta data line");
        let b64 = data_line.strip_prefix("data: ticker:btc|").unwrap();
        let snap = Snapshot::decode_base64url(b64).expect("decode delta");
        assert_eq!(snap.get(0), Some(&SnapshotValue::I64(96_500)));
        assert_eq!(snap.get(1), Some(&SnapshotValue::I64(1)));

        let metrics = hub.metrics();
        assert_eq!(metrics.active_topics, 1);
        assert_eq!(metrics.active_subscribers, 1);
        assert_eq!(metrics.messages_published, 1);
    });
}

#[test]
fn live_broker_replays_a_cursor_and_resets_when_history_has_expired() {
    giong::block_on(async {
        let broker = LiveBroker::new(LiveHub::new());
        broker.register_topic("orders", SnapshotValue::I64(0));
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let serving = broker.clone();
        let _server = giong::spawn(async move {
            let handler = move |req: Request| {
                let broker = serving.clone();
                async move {
                    broker.subscribe_sse_from(&["orders".to_string()], req.header_str("last-event-id"))
                        .expect("subscribe")
                }
            };
            Server::new().serve(listener, handler).await;
        });

        let initial = connect(port, None).await;
        let snapshot = read_until(&initial, |text| text.contains("data: ready\n\n")).await;
        let cursor = snapshot.lines().find_map(|line| line.strip_prefix("id: ")).expect("cursor");
        drop(initial);

        broker.publish("orders", SnapshotValue::I64(1)).await.unwrap();
        broker.publish("other", SnapshotValue::I64(901)).await.unwrap();
        broker.publish("orders", SnapshotValue::I64(2)).await.unwrap();
        let replay = connect(port, Some(cursor)).await;
        let expected = tre_live::encode_sse_delta("orders", 2, &SnapshotValue::I64(2)).unwrap();
        let expected_data = expected.lines().find(|line| line.starts_with("data:")).unwrap();
        let events = read_until(&replay, |text| text.contains(&format!("{expected_data}\n\n"))).await;
        assert_eq!(events.matches("event: tre-delta").count(), 2);
        assert!(!events.contains("tre-reset") && !events.contains("data: other|"));
        drop(replay);

        for value in 3..=70 {
            broker.publish("orders", SnapshotValue::I64(value)).await.unwrap();
        }
        let reset = connect(port, Some(cursor)).await;
        let events = read_until(&reset, |text| text.contains("data: ready\n\n")).await;
        assert!(events.contains("event: tre-reset"));
        assert_eq!(events.matches("event: tre-delta").count(), 1);
        let expected = tre_live::encode_sse_delta("orders", 70, &SnapshotValue::I64(70)).unwrap();
        assert!(events.contains(expected.lines().find(|line| line.starts_with("data:")).unwrap()));
    });
}

#[test]
fn redis_pubsub_bridge_syncs_live_hub_when_configured() {
    let Ok(redis_url) = std::env::var("TRE_TEST_REDIS_URL") else {
        eprintln!("skipping redis_pubsub_bridge_syncs_live_hub_when_configured (set TRE_TEST_REDIS_URL to run)");
        return;
    };

    giong::block_on(async move {
        let hub = LiveHub::new();
        let mut rx = hub.register_worker(16);
        let hub_sub = hub.clone();
        let url_sub = redis_url.clone();

        let _sub_task = giong::spawn(async move {
            let _ = tre_live::run_redis_live_subscriber(&url_sub, "tre:live:", hub_sub).await;
        });

        giong::time::sleep(Duration::from_millis(80)).await;
        let cfg = giong_redis::Config::from_url(&redis_url).expect("redis cfg");
        let client = giong_redis::Client::connect(&cfg).await.expect("redis connect");
        let receivers = tre_live::publish_redis_live(&client, "tre:live:", "orders", "777")
            .await
            .expect("redis publish");
        assert!(receivers >= 1);

        let msg = giong::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("timeout waiting for hub")
            .expect("hub msg");
        assert_eq!(msg.topic, "orders");
        assert_eq!(msg.value, SnapshotValue::I64(777));
    });
}
