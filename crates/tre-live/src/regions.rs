use std::collections::{BTreeMap, BTreeSet};
use std::future::{poll_fn, Future};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::task::Poll;
use std::time::Duration;

use giong::sync::mpsc::{bounded, Receiver, Sender, TrySendError};
use giong_http::{Body, BodySender, Response};
use tre_core::manifest::LiveRegionMeta;

const KEEPALIVE: Duration = Duration::from_secs(25);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HTML_BYTES: usize = 64 * 1024;

type Frame = Arc<[u8]>;
type ChannelRef = Arc<Mutex<Channel>>;

#[derive(Default)]
struct Channel {
    latest: Option<Frame>,
    subscribers: BTreeMap<u64, Sender<Frame>>,
    retired: bool,
    oversize_drops: u64,
}

#[derive(Default)]
struct Directory {
    generation: u64,
    topics: BTreeMap<String, BTreeMap<String, ChannelRef>>,
}

#[derive(Default)]
struct Counters {
    next_id: AtomicU64,
    active: AtomicUsize,
    pruned_slow_clients: AtomicU64,
    oversize_drops: AtomicU64,
    pg_reconnects: AtomicU64,
    pg_resyncs: AtomicU64,
}

#[derive(Debug, serde::Serialize)]
pub struct RegionMetrics {
    pub active_subscribers: usize,
    pub pruned_slow_clients: u64,
    pub oversize_drops: u64,
    pub pg_reconnects: u64,
    pub pg_resyncs: u64,
}

/// Stores one immutable frame per public region and shares it across workers.
#[derive(Clone)]
pub struct RegionHub {
    directory: Arc<RwLock<Directory>>,
    pending: Arc<Mutex<BTreeSet<String>>>,
    counters: Arc<Counters>,
    wake: Sender<()>,
    limit: usize,
}

impl RegionHub {
    pub fn new(limit: usize, regions: &[LiveRegionMeta]) -> (Self, Receiver<()>) {
        let (wake, queue) = bounded(1);
        let hub = Self {
            directory: Arc::default(),
            pending: Arc::default(),
            counters: Arc::default(),
            wake,
            limit,
        };
        hub.configure(regions);
        (hub, queue)
    }

    pub fn configure(&self, regions: &[LiveRegionMeta]) {
        let mut topics = BTreeMap::<_, BTreeMap<_, _>>::new();
        for region in regions {
            topics
                .entry(region.topic.clone())
                .or_default()
                .insert(region.id.clone(), ChannelRef::default());
        }

        let previous = {
            let mut directory = self.directory.write().unwrap();
            *self.pending.lock().unwrap() = topics.keys().cloned().collect();
            directory.generation += 1;
            std::mem::replace(&mut directory.topics, topics)
        };
        let _ = self.wake.try_send(());

        for channel in previous.into_values().flat_map(BTreeMap::into_values) {
            let subscribers = {
                let mut inner = channel.lock().unwrap();
                inner.retired = true;
                inner.latest = None;
                std::mem::take(&mut inner.subscribers)
            };
            self.counters.active.fetch_sub(subscribers.len(), Relaxed);
        }
    }

    pub fn invalidate(&self, topic: &str) {
        let directory = self.directory.read().unwrap();
        if directory.topics.contains_key(topic) && self.pending.lock().unwrap().insert(topic.into())
        {
            let _ = self.wake.try_send(());
        }
    }

    pub fn invalidate_all(&self) {
        let directory = self.directory.read().unwrap();
        *self.pending.lock().unwrap() = directory.topics.keys().cloned().collect();
        let _ = self.wake.try_send(());
    }

    pub fn take_pending(&self) -> (u64, BTreeSet<String>) {
        let directory = self.directory.read().unwrap();
        (
            directory.generation,
            std::mem::take(&mut self.pending.lock().unwrap()),
        )
    }

    pub fn pg_reconnected(&self) {
        self.counters.pg_reconnects.fetch_add(1, Relaxed);
    }

    pub fn pg_resynced(&self) {
        self.counters.pg_resyncs.fetch_add(1, Relaxed);
    }

    pub fn metrics(&self) -> RegionMetrics {
        RegionMetrics {
            active_subscribers: self.counters.active.load(Relaxed),
            pruned_slow_clients: self.counters.pruned_slow_clients.load(Relaxed),
            oversize_drops: self.counters.oversize_drops.load(Relaxed),
            pg_reconnects: self.counters.pg_reconnects.load(Relaxed),
            pg_resyncs: self.counters.pg_resyncs.load(Relaxed),
        }
    }

    pub fn publish(&self, generation: u64, topic: &str, id: &str, html: &str) -> bool {
        let Some(channel) = ({
            let directory = self.directory.read().unwrap();
            if directory.generation != generation {
                return false;
            }
            directory
                .topics
                .get(topic)
                .and_then(|channels| channels.get(id))
                .cloned()
        }) else {
            return false;
        };
        if html.len() > MAX_HTML_BYTES {
            let drops = {
                let mut channel = channel.lock().unwrap();
                if channel.retired {
                    return false;
                }
                channel.oversize_drops += 1;
                self.counters.oversize_drops.fetch_add(1, Relaxed);
                channel.oversize_drops
            };
            if drops.is_power_of_two() {
                eprintln!(
                    "[tre live] region {id} on {topic} dropped an oversized update ({} bytes, limit {MAX_HTML_BYTES} bytes, {drops} oversize drops for this region)",
                    html.len(),
                );
            }
            return false;
        }
        let payload = serde_json::to_string(html).expect("encode HTML string");
        let frame: Frame = format!("event: tre-region\ndata: {payload}\n\n")
            .into_bytes()
            .into();
        let mut channel = channel.lock().unwrap();
        if channel.retired {
            return false;
        }
        channel.latest = Some(frame.clone());
        let before = channel.subscribers.len();
        let mut slow = 0;
        channel
            .subscribers
            .retain(|_, subscriber| match subscriber.try_send(frame.clone()) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) => {
                    slow += 1;
                    false
                }
                Err(TrySendError::Closed(_)) => false,
            });
        self.counters
            .active
            .fetch_sub(before - channel.subscribers.len(), Relaxed);
        self.counters.pruned_slow_clients.fetch_add(slow, Relaxed);
        true
    }

    pub fn subscribe(&self, topic: &str, id: &str) -> Response {
        let Some(channel) = self
            .directory
            .read()
            .unwrap()
            .topics
            .get(topic)
            .and_then(|channels| channels.get(id))
            .cloned()
        else {
            return Response::new(404).header("cache-control", "no-store");
        };
        let (sender, mut queue) = bounded(2);
        let (sequence, initial) = {
            let mut inner = channel.lock().unwrap();
            if inner.retired {
                return Response::new(404).header("cache-control", "no-store");
            }
            if self
                .counters
                .active
                .try_update(Relaxed, Relaxed, |active| {
                    (active < self.limit).then(|| active + 1)
                })
                .is_err()
            {
                return Response::new(503)
                    .header("cache-control", "no-store")
                    .header("retry-after", "2");
            }
            let sequence = self.counters.next_id.fetch_add(1, Relaxed);
            inner.subscribers.insert(sequence, sender);
            (sequence, inner.latest.clone())
        };

        let (socket, body) = Body::channel();
        let subscription = Subscription {
            channel,
            counters: self.counters.clone(),
            sequence,
        };
        drop(giong::spawn(async move {
            let _subscription = subscription;
            if !send_frame(&socket, retry_frame()).await {
                return;
            }
            if let Some(frame) = initial {
                if !send_frame(&socket, frame).await {
                    return;
                }
            }
            loop {
                let received = {
                    let mut closed = std::pin::pin!(socket.closed());
                    let mut next = std::pin::pin!(giong::time::timeout(KEEPALIVE, queue.recv()));
                    giong::until_shutdown(poll_fn(|cx| {
                        if closed.as_mut().poll(cx).is_ready() {
                            Poll::Ready(None)
                        } else {
                            next.as_mut().poll(cx).map(Some)
                        }
                    }))
                    .await
                    .flatten()
                };
                let Some(received) = received else { break };
                let sent = match received {
                    Ok(Some(frame)) => send_frame(&socket, frame).await,
                    Ok(None) => break,
                    Err(_) => send_frame(&socket, keepalive_frame()).await,
                };
                if !sent {
                    socket.abort();
                    break;
                }
            }
        }));

        Response::new(200)
            .header("content-type", "text/event-stream; charset=utf-8")
            .header("cache-control", "no-store, no-transform")
            .header("x-accel-buffering", "no")
            .body(body)
    }
}

fn retry_frame() -> Frame {
    static FRAME: OnceLock<Frame> = OnceLock::new();
    FRAME.get_or_init(|| Frame::from(&b"retry: 2000\n\n"[..])).clone()
}

fn keepalive_frame() -> Frame {
    static FRAME: OnceLock<Frame> = OnceLock::new();
    FRAME.get_or_init(|| Frame::from(&b": keepalive\n\n"[..])).clone()
}

async fn send_frame(socket: &BodySender, frame: Frame) -> bool {
    matches!(
        giong::time::timeout(WRITE_TIMEOUT, socket.send(frame.to_vec())).await,
        Ok(Ok(()))
    )
}

struct Subscription {
    channel: ChannelRef,
    counters: Arc<Counters>,
    sequence: u64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if self
            .channel
            .lock()
            .unwrap()
            .subscribers
            .remove(&self.sequence)
            .is_some()
        {
            self.counters.active.fetch_sub(1, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(id: &str, topic: &str) -> LiveRegionMeta {
        LiveRegionMeta {
            id: id.into(),
            topic: topic.into(),
            route: "/".into(),
            fallback_refresh: None,
        }
    }

    #[test]
    fn a_locked_channel_does_not_hold_up_other_topics() {
        let (hub, _) = RegionHub::new(2, &[region("a", "first"), region("b", "second")]);
        let (generation, _) = hub.take_pending();
        let channel = hub.directory.read().unwrap().topics["first"]["a"].clone();
        let held = channel.lock().unwrap();
        let other = hub.clone();
        let (done, finished) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            other.invalidate("second");
            let (current, pending) = other.take_pending();
            assert_eq!(current, generation);
            assert_eq!(pending, BTreeSet::from(["second".into()]));
            done.send(other.publish(generation, "second", "b", "<p>second</p>"))
                .unwrap();
        });
        let result = finished.recv_timeout(Duration::from_secs(10));
        drop(held);
        thread.join().unwrap();
        assert!(result.unwrap());
    }

    #[test]
    fn the_subscriber_limit_is_process_wide() {
        let (hub, _) = RegionHub::new(1, &[region("a", "first"), region("b", "second")]);
        giong::block_on(async {
            let first = hub.subscribe("first", "a");
            assert_eq!(first.status(), 200);
            let second = hub.subscribe("second", "b");
            assert_eq!(second.status(), 503);
            assert_eq!(hub.metrics().active_subscribers, 1);

            drop(first);
            let cleared = giong::time::timeout(Duration::from_secs(10), async {
                while hub.metrics().active_subscribers != 0 {
                    giong::yield_now().await;
                }
            })
            .await;
            assert!(cleared.is_ok());
            assert_eq!(hub.subscribe("second", "b").status(), 200);
        });
    }

    #[test]
    fn slow_queues_oversize_and_channel_replacement_account_once() {
        let (hub, _) = RegionHub::new(3, &[region("a", "topic")]);
        let (generation, _) = hub.take_pending();
        let channel = hub.directory.read().unwrap().topics["topic"]["a"].clone();
        let (slow, _slow_receiver) = bounded(1);
        slow.try_send(Frame::from(&b"pending"[..])).unwrap();
        let (closed, closed_receiver) = bounded(1);
        drop(closed_receiver);
        let (ready, mut ready_receiver) = bounded(1);
        let subscriptions = [slow, closed, ready]
            .into_iter()
            .enumerate()
            .map(|(index, sender)| {
                let sequence = index as u64;
                channel.lock().unwrap().subscribers.insert(sequence, sender);
                hub.counters.active.fetch_add(1, Relaxed);
                Subscription {
                    channel: channel.clone(),
                    counters: hub.counters.clone(),
                    sequence,
                }
            })
            .collect::<Vec<_>>();

        assert!(hub.publish(generation, "topic", "a", "<b>valid</b>"));
        assert_eq!(hub.metrics().active_subscribers, 1);
        assert_eq!(hub.metrics().pruned_slow_clients, 1);
        let frame = ready_receiver.try_recv().unwrap();
        assert!(Arc::ptr_eq(
            &frame,
            channel.lock().unwrap().latest.as_ref().unwrap()
        ));
        assert!(!hub.publish(generation, "topic", "a", &"x".repeat(MAX_HTML_BYTES + 1)));
        assert_eq!(hub.metrics().oversize_drops, 1);
        assert!(Arc::ptr_eq(
            &frame,
            channel.lock().unwrap().latest.as_ref().unwrap()
        ));

        hub.configure(&[region("a", "topic")]);
        assert!(!hub.publish(generation, "topic", "a", "stale"));
        assert_eq!(hub.metrics().active_subscribers, 0);
        drop(subscriptions);
        assert_eq!(hub.metrics().active_subscribers, 0);
    }
}
