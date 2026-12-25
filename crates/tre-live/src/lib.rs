//! # tre-live
//!
//! Real-time `useLiveSignal$` binary delta broker built on [`giong_http::Body::channel`]
//! and [`giong::sync::mpsc::bounded`].
//!
//! - Per-worker `Rc<RefCell<LiveBroker>>` (lock-free on hot path).
//! - Cross-worker [`LiveHub`] for broadcasting signal mutations across all Gióng workers.
//! - Exposes atomic [`LiveMetricsSnapshot`] for `tre-mcp`'s `live_streams` tool.

mod regions;
pub use regions::RegionHub;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use giong::sync::mpsc::{bounded, Receiver as BoundedReceiver, Sender as BoundedSender};
use giong_http::{Body, Response};
use serde::{Deserialize, Serialize};
use tre_core::{Snapshot, SnapshotValue, TreCode, TreError};

const REPLAY_FRAMES: usize = 64;
const REPLAY_BYTES: usize = 512 * 1024;
const MAX_EVENT_BYTES: usize = 32 * 1024;
const MAX_SUBSCRIBERS: usize = 256;
const SUBSCRIBER_QUEUE: usize = 32;
const KEEPALIVE: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
static NEXT_BROKER_ID: AtomicU64 = AtomicU64::new(0);

/// Live stream telemetry readable by `tre-mcp` without disturbing workers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveMetricsSnapshot {
    pub active_topics: usize,
    pub active_subscribers: u64,
    pub messages_published: u64,
    pub dropped_subscribers: u64,
    pub topics: Vec<TopicStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopicStats {
    pub topic: String,
    pub seq: u64,
    pub subscribers: usize,
}

#[derive(Default)]
struct SharedLiveCounters {
    active_subscribers: AtomicU64,
    messages_published: AtomicU64,
    dropped_subscribers: AtomicU64,
    topics: Mutex<BTreeMap<String, (u64, usize)>>,
}

/// Cross-worker handle shared across Gióng workers and `tre-mcp`.
#[derive(Clone, Default)]
pub struct LiveHub {
    counters: Arc<SharedLiveCounters>,
    workers: Arc<Mutex<Vec<BoundedSender<LiveBroadcast>>>>,
}

/// Cross-worker signal update message.
#[derive(Debug, Clone)]
pub struct LiveBroadcast {
    pub topic: String,
    pub value: SnapshotValue,
}

impl LiveHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a worker's [`LiveBroker`] inbox and returns the receiver to poll on that worker.
    pub fn register_worker(&self, capacity: usize) -> BoundedReceiver<LiveBroadcast> {
        let (tx, rx) = bounded(capacity);
        let mut list = self.workers.lock().unwrap_or_else(|e| e.into_inner());
        list.push(tx);
        rx
    }

    /// Broadcasts a signal update to every registered Gióng worker non-blockingly (`try_send`).
    pub fn broadcast(&self, topic: impl Into<String>, value: SnapshotValue) {
        let msg = LiveBroadcast {
            topic: topic.into(),
            value,
        };
        let list = self.workers.lock().unwrap_or_else(|e| e.into_inner());
        for tx in list.iter() {
            let _ = tx.try_send(msg.clone());
        }
    }

    /// Returns a point-in-time snapshot of active topics, subscribers, and publish counts.
    pub fn metrics(&self) -> LiveMetricsSnapshot {
        let topics_guard = self.counters.topics.lock().unwrap_or_else(|e| e.into_inner());
        let topics: Vec<TopicStats> = topics_guard
            .iter()
            .map(|(topic, &(seq, subscribers))| TopicStats {
                topic: topic.clone(),
                seq,
                subscribers,
            })
            .collect();
        LiveMetricsSnapshot {
            active_topics: topics.len(),
            active_subscribers: self.counters.active_subscribers.load(Ordering::Relaxed),
            messages_published: self.counters.messages_published.load(Ordering::Relaxed),
            dropped_subscribers: self.counters.dropped_subscribers.load(Ordering::Relaxed),
            topics,
        }
    }
}

struct Subscriber {
    topics: BTreeSet<String>,
    tx: BoundedSender<Rc<[u8]>>,
}

struct ReplayFrame {
    cursor: u64,
    topic: String,
    bytes: Rc<[u8]>,
}

struct BrokerInner {
    epoch: String,
    cursor: u64,
    history: VecDeque<ReplayFrame>,
    history_bytes: usize,
    values: BTreeMap<String, (u64, SnapshotValue)>,
    subscribers: Vec<Subscriber>,
    hub: LiveHub,
}

/// Per-worker lock-free Live Signal broker (`Rc<RefCell<...>>`).
#[derive(Clone)]
pub struct LiveBroker {
    regions: Option<RegionHub>,
    inner: Rc<RefCell<BrokerInner>>,
}

impl LiveBroker {
    pub fn new(hub: LiveHub) -> Self {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let instance = NEXT_BROKER_ID.fetch_add(1, Ordering::Relaxed);
        Self {
            regions: None,
            inner: Rc::new(RefCell::new(BrokerInner {
                epoch: format!("{:x}-{timestamp:x}-{instance:x}", std::process::id()),
                cursor: 0,
                history: VecDeque::new(),
                history_bytes: 0,
                values: BTreeMap::new(),
                subscribers: Vec::new(),
                hub,
            })),
        }
    }

    pub fn with_regions(mut self, regions: RegionHub) -> Self {
        self.regions = Some(regions);
        self
    }

    pub fn regions(&self) -> Option<&RegionHub> {
        self.regions.as_ref()
    }

    pub fn invalidate_region(&self, topic: &str) {
        if let Some(regions) = &self.regions {
            regions.invalidate(topic);
        }
    }

    /// Spawns a worker-local task draining cross-worker updates from [`LiveHub`].
    pub fn spawn_hub_pump(&self, mut rx: BoundedReceiver<LiveBroadcast>) {
        let broker = self.clone();
        drop(giong::spawn(async move {
            while let Some(Some(msg)) = giong::until_shutdown(rx.recv()).await {
                let _ = broker.publish(&msg.topic, msg.value).await;
            }
        }));
    }

    /// Registers an initial value for `topic` if not already set.
    pub fn register_topic(&self, topic: impl Into<String>, initial: SnapshotValue) {
        let topic = topic.into();
        let mut inner = self.inner.borrow_mut();
        inner.values.entry(topic.clone()).or_insert((0, initial));
        Self::sync_counters(&inner);
    }

    /// Publishes a new value for `topic`, sending SSE binary deltas to all matching subscribers.
    /// Automatically removes subscribers that have disconnected or hit backpressure.
    pub async fn publish(&self, topic: &str, value: SnapshotValue) -> Result<usize, TreError> {
        let mut inner = self.inner.borrow_mut();
        let next_seq = inner.values.get(topic).map(|(s, _)| s + 1).unwrap_or(1);
        let cursor = inner.cursor + 1;
        let id = format!("{}:{cursor}", inner.epoch);
        let bytes: Rc<[u8]> = encode_event(topic, next_seq, &value, Some(&id))?.into_bytes().into();
        inner.cursor = cursor;
        inner.values.insert(topic.to_string(), (next_seq, value));
        inner.history_bytes += bytes.len();
        inner.history.push_back(ReplayFrame { cursor, topic: topic.to_owned(), bytes: bytes.clone() });
        while inner.history.len() > REPLAY_FRAMES || inner.history_bytes > REPLAY_BYTES {
            let evicted = inner.history.pop_front().expect("over-budget history has an event");
            inner.history_bytes -= evicted.bytes.len();
        }
        inner.hub.counters.messages_published.fetch_add(1, Ordering::Relaxed);

        let mut delivered = 0usize;
        let before = inner.subscribers.len();
        inner.subscribers.retain(|subscriber| {
            if subscriber.tx.is_closed() {
                return false;
            }
            if !subscriber.topics.contains(topic) {
                return true;
            }
            if subscriber.tx.try_send(bytes.clone()).is_ok() {
                delivered += 1;
                true
            } else {
                false
            }
        });
        let pruned = before.saturating_sub(inner.subscribers.len()) as u64;
        if pruned > 0 {
            inner
                .hub
                .counters
                .dropped_subscribers
                .fetch_add(pruned, Ordering::Relaxed);
        }
        Self::sync_counters(&inner);
        self.invalidate_region(topic);
        Ok(delivered)
    }

    /// Opens an SSE stream (`text/event-stream`) subscribed to `topics`.
    /// Immediately pushes current cached values, then keeps the stream open.
    pub fn subscribe_sse(&self, topics: &[String]) -> Result<Response, TreError> {
        self.subscribe_sse_from(topics, None)
    }

    /// Replays retained events from the same worker or sends a reset and fresh values.
    pub fn subscribe_sse_from(&self, topics: &[String], last_event_id: Option<&str>) -> Result<Response, TreError> {
        if topics.is_empty() || topics.len() > 32 {
            return Err(TreError::from_code(
                TreCode::Q0401,
                "live subscription requires 1 to 32 topics",
            ));
        }
        for topic in topics {
            validate_topic(topic)?;
        }

        let (body_tx, body) = Body::channel();
        let (tx, mut rx) = bounded(SUBSCRIBER_QUEUE);
        let mut initial: Vec<Rc<[u8]>> = vec![Rc::from(&b"retry: 1000\n\n"[..])];
        let topic_set: BTreeSet<String> = topics.iter().cloned().collect();

        {
            let mut inner = self.inner.borrow_mut();
            inner.subscribers.retain(|subscriber| !subscriber.tx.is_closed());
            if inner.subscribers.len() >= MAX_SUBSCRIBERS {
                return Err(TreError::from_code(TreCode::Q0402, "live worker subscriber limit reached"));
            }
            let resume = last_event_id.and_then(|id| {
                let (epoch, cursor) = id.rsplit_once(':')?;
                let cursor: u64 = cursor.parse().ok()?;
                let earliest = inner.history.front().map_or(inner.cursor, |frame| frame.cursor - 1);
                (epoch == inner.epoch && (earliest..=inner.cursor).contains(&cursor)).then_some(cursor)
            });
            if let Some(cursor) = resume {
                initial.extend(inner.history.iter()
                    .filter(|frame| frame.cursor > cursor && topic_set.contains(&frame.topic))
                    .map(|frame| frame.bytes.clone()));
            } else {
                let id = format!("{}:{}", inner.epoch, inner.cursor);
                if last_event_id.is_some() {
                    initial.push(Rc::from(&b"event: tre-reset\ndata: resync\n\n"[..]));
                }
                for topic in &topic_set {
                    if let Some((seq, value)) = inner.values.get(topic) {
                        initial.push(encode_event(topic, *seq, value, None)?.into_bytes().into());
                    }
                }
                // The browser records this cursor only after receiving the complete snapshot.
                initial.push(format!("id: {id}\nevent: tre-cursor\ndata: ready\n\n").into_bytes().into());
            }
            inner.subscribers.push(Subscriber { topics: topic_set, tx });
            Self::sync_counters(&inner);
        }

        let broker = Rc::downgrade(&self.inner);
        drop(giong::spawn(async move {
            let send_initial = async {
                for bytes in initial {
                    giong::time::timeout(WRITE_TIMEOUT, body_tx.send(bytes.to_vec())).await.ok()?.ok()?;
                }
                Some(())
            };
            if send_initial.await.is_some() {
                while let Some(frame) = giong::until_shutdown(giong::time::timeout(KEEPALIVE, rx.recv())).await {
                    let bytes = match frame {
                        Ok(Some(frame)) => frame.to_vec(),
                        Ok(None) => break,
                        Err(_) => b": keepalive\n\n".to_vec(),
                    };
                    if !matches!(giong::time::timeout(WRITE_TIMEOUT, body_tx.send(bytes)).await, Ok(Ok(()))) {
                        body_tx.abort();
                        break;
                    }
                }
            }
            drop(rx);
            if let Some(broker) = broker.upgrade() {
                let mut inner = broker.borrow_mut();
                inner.subscribers.retain(|subscriber| !subscriber.tx.is_closed());
                Self::sync_counters(&inner);
            }
        }));

        Ok(Response::new(200)
            .header("content-type", "text/event-stream; charset=utf-8")
            .header("cache-control", "no-cache")
            .body(body))
    }

    fn sync_counters(inner: &BrokerInner) {
        inner
            .hub
            .counters
            .active_subscribers
            .store(inner.subscribers.len() as u64, Ordering::Relaxed);
        let mut map = inner
            .hub
            .counters
            .topics
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.clear();
        for (topic, (seq, _)) in &inner.values {
            let subs = inner
                .subscribers
                .iter()
                .filter(|s| s.topics.contains(topic))
                .count();
            map.insert(topic.clone(), (*seq, subs));
        }
    }
}

/// Encodes a live signal delta as an SSE `tre-delta` event carrying `topic|<TRES base64url>`.
pub fn encode_sse_delta(topic: &str, seq: u64, value: &SnapshotValue) -> Result<String, TreError> {
    encode_event(topic, seq, value, Some(&seq.to_string()))
}

fn validate_topic(topic: &str) -> Result<(), TreError> {
    if topic.is_empty() || topic.len() > 128 || topic.chars().any(|c| c.is_control() || matches!(c, '|' | ',')) {
        return Err(TreError::from_code(TreCode::Q0401, "invalid live topic"));
    }
    Ok(())
}

fn encode_event(topic: &str, seq: u64, value: &SnapshotValue, id: Option<&str>) -> Result<String, TreError> {
    validate_topic(topic)?;
    let mut snap = Snapshot::new();
    snap.insert(0, value.clone());
    snap.insert(1, SnapshotValue::I64(seq as i64));
    let b64 = snap.encode_base64url()?;
    let mut event = id.map_or_else(String::new, |id| format!("id: {id}\n"));
    event.push_str(&format!("event: tre-delta\ndata: {topic}|{b64}\n\n"));
    if event.len() > MAX_EVENT_BYTES {
        return Err(TreError::from_code(TreCode::Q0402, "live event exceeds the frame byte budget"));
    }
    Ok(event)
}

/// Multi-node Redis Pub/Sub bridge built on [`giong_redis::PubSub`] + [`giong_redis::Client`].
///
/// Subscribes to `tre:live:*` on a worker task and forwards incoming updates into [`LiveHub`]
/// so multiple Tre server instances stay synchronized in real time.
pub async fn run_redis_live_subscriber(
    redis_url: &str,
    prefix: &str,
    hub: LiveHub,
) -> Result<(), TreError> {
    let cfg = giong_redis::Config::from_url(redis_url).map_err(|e| {
        TreError::from_code(TreCode::Q0401, format!("invalid Redis URL: {e}"))
    })?;
    let mut sub = giong_redis::PubSub::connect(&cfg).await.map_err(|e| {
        TreError::from_code(TreCode::Q0401, format!("Redis PubSub connect failed: {e}"))
    })?;
    let pattern = format!("{prefix}*");
    sub.psubscribe(&pattern).await.map_err(|e| {
        TreError::from_code(TreCode::Q0401, format!("Redis psubscribe failed: {e}"))
    })?;

    loop {
        let msg = sub.next_message().await.map_err(|e| {
            TreError::from_code(TreCode::Q0401, format!("Redis PubSub read error: {e}"))
        })?;
        let chan = std::str::from_utf8(msg.channel()).unwrap_or("");
        let topic = chan.strip_prefix(prefix).unwrap_or(chan);
        let payload = msg.payload_str().unwrap_or("");
        let val = if let Ok(n) = payload.parse::<i64>() {
            SnapshotValue::I64(n)
        } else {
            SnapshotValue::String(payload.to_string())
        };
        hub.broadcast(topic, val);
    }
}

/// Publishes a live signal value across nodes via [`giong_redis::Client`].
pub async fn publish_redis_live(
    client: &giong_redis::Client,
    prefix: &str,
    topic: &str,
    payload: &str,
) -> Result<i64, TreError> {
    let channel = format!("{prefix}{topic}");
    client
        .query::<i64>(&giong_redis::cmd("PUBLISH").arg(channel).arg(payload))
        .await
        .map_err(|e| TreError::from_code(TreCode::Q0401, format!("Redis PUBLISH failed: {e}")))
}
