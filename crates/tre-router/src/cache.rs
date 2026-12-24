//! Opt-in, worker-local caching for public HTML regions.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::num::NonZeroUsize;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use giong::sync::oneshot;
use serde_json::{json, Value};
use tre_core::{TreCode, TreError};
use tre_ssr::HtmlWriter;

/// A resource read by public regions and changed by committed mutations.
pub struct CacheResource<T, K> {
    name: &'static str,
    key: fn(&T) -> K,
}

impl<T, K: Clone + Ord> CacheResource<T, K> {
    pub const fn new(name: &'static str, key: fn(&T) -> K) -> Self {
        Self { name, key }
    }

    /// Invalidates every projection of this key. Call only after the write commits.
    pub fn invalidate_committed(&self, cache: &PublicRegionCache<K>, committed: &T) {
        let key = (self.key)(committed);
        if let Some(invalidations) = &cache.invalidations {
            invalidations.record(self.name, key);
            cache.synchronize();
        } else {
            cache.expire(|entry| entry.0 == self.name && entry.1 == key);
        }
    }

    pub fn invalidation_manifest(&self, route: &str) -> Value {
        json!({"method": "POST", "route": route, "invalidates": [self.name], "policy": "expire"})
    }
}

/// A named projection of public data. Render only content shared by every reader of its key.
///
/// ```compile_fail,E0308
/// use tre_router::{CacheResource, CachedRegion};
/// struct ProductId(u64);
/// struct AccountId(u64);
/// #[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
/// struct ProductKey(u64);
/// #[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
/// struct AccountKey(u64);
/// static PRODUCT: CacheResource<ProductId, ProductKey> = CacheResource::new("product", |p| ProductKey(p.0));
/// static ACCOUNT: CachedRegion<AccountId, AccountKey> = CachedRegion::new("account", &PRODUCT);
/// ```
pub struct CachedRegion<T: 'static, K: 'static> {
    name: &'static str,
    resource: &'static CacheResource<T, K>,
}

impl<T, K: Ord + Clone> CachedRegion<T, K> {
    pub const fn new(name: &'static str, resource: &'static CacheResource<T, K>) -> Self {
        Self { name, resource }
    }

    pub fn manifest(&self, route: &str) -> Value {
        json!({"method": "GET", "route": route, "region": self.name, "reads": [self.resource.name]})
    }

    /// Loads and renders a public region, or shares the bytes of a previous render.
    /// Include locale and any other public variants in the key. Use distinct region names for distinct renderers.
    pub async fn read<F>(
        &self,
        cache: Option<&PublicRegionCache<K>>,
        key: K,
        load: impl Fn() -> F,
        render: impl Fn(&mut HtmlWriter, &T) -> Result<(), TreError>,
    ) -> Result<Rc<str>, TreError>
    where
        F: Future<Output = Result<T, TreError>>,
    {
        let load_html = || async {
            let value = load().await?;
            if (self.resource.key)(&value) != key {
                return Err(TreError::from_code(TreCode::Q0202, "Public region loader returned a different resource key"));
            }
            let mut html = HtmlWriter::new();
            render(&mut html, &value)?;
            Ok(Rc::from(html.as_str()))
        };
        match cache {
            Some(cache) => cache.read((self.resource.name, key.clone(), self.name), load_html).await,
            None => load_html().await,
        }
    }
}

type CacheKey<K> = (&'static str, K, &'static str);
type HtmlResult = Result<Rc<str>, TreError>;
type Flight = Rc<RefCell<Vec<oneshot::Sender<HtmlResult>>>>;

enum Entry {
    Loading(Flight),
    Ready { html: Rc<str>, expires: Instant },
}

enum Lookup {
    Ready(Rc<str>),
    Wait(oneshot::Receiver<HtmlResult>),
    Load(Flight),
    Bypass,
}

/// Share one of these across all workers that read or mutate the same public cache.
/// A worker that falls behind the bounded journal drops its local cache before reading again.
/// For separate processes, applications need a shared invalidation transport or uncached reads.
#[derive(Clone)]
pub struct PublicRegionInvalidations<K> {
    changes: Arc<Mutex<VecDeque<Invalidation<K>>>>,
    capacity: NonZeroUsize,
}

struct Invalidation<K> {
    sequence: u64,
    resource: &'static str,
    key: K,
}

impl<K> PublicRegionInvalidations<K> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self { changes: Arc::default(), capacity }
    }

    fn record(&self, resource: &'static str, key: K) {
        let mut changes = self.changes.lock().expect("public cache invalidations lock");
        let sequence = changes.back().map_or(1, |change| change.sequence + 1);
        if changes.len() == self.capacity.get() {
            changes.pop_front();
        }
        changes.push_back(Invalidation { sequence, resource, key });
    }
}

/// Bounded in-memory HTML on a single worker. Entries expire and reload on the next read.
pub struct PublicRegionCache<K> {
    entries: RefCell<BTreeMap<CacheKey<K>, Entry>>,
    capacity: NonZeroUsize,
    max_fragment_bytes: NonZeroUsize,
    ttl: Duration,
    invalidations: Option<PublicRegionInvalidations<K>>,
    seen: Cell<u64>,
}

impl<K: Ord + Clone> PublicRegionCache<K> {
    pub fn new(capacity: NonZeroUsize, max_fragment_bytes: NonZeroUsize, ttl: Duration) -> Self {
        Self { entries: RefCell::new(BTreeMap::new()), capacity, max_fragment_bytes, ttl,
            invalidations: None, seen: Cell::default() }
    }

    pub fn with_invalidations(mut self, invalidations: PublicRegionInvalidations<K>) -> Self {
        self.expire(|_| true);
        self.seen.set(0);
        self.invalidations = Some(invalidations);
        self
    }

    fn expire(&self, mut matches: impl FnMut(&CacheKey<K>) -> bool) {
        self.entries.borrow_mut().retain(|key, entry| {
            if !matches(key) { return true; }
            if let Entry::Loading(flight) = entry {
                flight.borrow_mut().clear();
            }
            false
        });
    }

    fn synchronize(&self) {
        let Some(invalidations) = &self.invalidations else { return; };
        let seen = self.seen.get();
        let changes = invalidations.changes.lock().expect("public cache invalidations lock");
        let Some(latest) = changes.back().map(|change| change.sequence) else { return; };
        if latest == seen { return; }
        let lost_changes = changes.front().is_some_and(|change| change.sequence - 1 > seen);
        let keys = changes.iter().filter(|change| change.sequence > seen)
            .map(|change| (change.resource, change.key.clone())).collect::<Vec<_>>();
        drop(changes);
        self.expire(|entry| lost_changes || keys.iter().any(|(name, key)| entry.0 == *name && entry.1 == *key));
        self.seen.set(latest);
    }

    fn lookup(&self, key: &CacheKey<K>) -> Lookup {
        self.synchronize();
        let mut entries = self.entries.borrow_mut();
        let now = Instant::now();
        match entries.get(key) {
            Some(Entry::Ready { html, expires }) if *expires > now => return Lookup::Ready(html.clone()),
            Some(Entry::Loading(flight)) => {
                let (sender, receiver) = oneshot::channel();
                flight.borrow_mut().push(sender);
                return Lookup::Wait(receiver);
            }
            _ => {}
        }
        entries.remove(key);
        if entries.len() >= self.capacity.get() {
            // Expired or oldest completed fills are evicted first. Never replace a live flight.
            let victim = entries.iter().filter_map(|(key, entry)| match entry {
                Entry::Ready { expires, .. } => Some((key, expires)),
                Entry::Loading(_) => None,
            }).min_by_key(|(_, expires)| *expires).map(|(key, _)| key.clone());
            let Some(victim) = victim else { return Lookup::Bypass; };
            entries.remove(&victim);
        }
        let flight = Flight::default();
        entries.insert(key.clone(), Entry::Loading(flight.clone()));
        Lookup::Load(flight)
    }

    async fn read<F>(&self, key: CacheKey<K>, load: impl Fn() -> F) -> HtmlResult
    where F: Future<Output = HtmlResult>,
    {
        loop {
            match self.lookup(&key) {
                Lookup::Ready(html) => return Ok(html),
                Lookup::Bypass => return load().await,
                Lookup::Wait(receiver) => {
                    if let Ok(result) = receiver.await {
                        return result;
                    }
                }
                Lookup::Load(flight) => {
                    let guard = Fill { cache: self, key: &key, flight };
                    let result = load().await;
                    self.synchronize();
                    let mut entries = self.entries.borrow_mut();
                    if !guard.is_current(&entries) {
                        // A write committed while this loader was in flight. Read the new version.
                        continue;
                    }
                    entries.remove(&key);
                    if let Ok(html) = &result {
                        if html.len() <= self.max_fragment_bytes.get() {
                            if let Some(expires) = Instant::now().checked_add(self.ttl) {
                                entries.insert(key.clone(), Entry::Ready { html: html.clone(), expires });
                            }
                        }
                    }
                    drop(entries);
                    for waiter in guard.flight.take() {
                        let _ = waiter.send(result.clone());
                    }
                    return result;
                }
            }
        }
    }
}

struct Fill<'a, K: Ord> {
    cache: &'a PublicRegionCache<K>,
    key: &'a CacheKey<K>,
    flight: Flight,
}

impl<K: Ord> Fill<'_, K> {
    fn is_current(&self, entries: &BTreeMap<CacheKey<K>, Entry>) -> bool {
        matches!(entries.get(self.key), Some(Entry::Loading(flight)) if Rc::ptr_eq(flight, &self.flight))
    }
}

impl<K: Ord> Drop for Fill<'_, K> {
    fn drop(&mut self) {
        let mut entries = self.cache.entries.borrow_mut();
        if self.is_current(&entries) {
            entries.remove(self.key);
        }
        drop(entries);
        self.flight.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::future::{pending, ready};
    use std::pin::{pin, Pin};
    use std::task::{Context, Poll, Waker};

    static PRODUCT: CacheResource<(u32, u32), u32> = CacheResource::new("product", |product| product.0);
    static DETAIL: CachedRegion<(u32, u32), u32> = CachedRegion::new("detail", &PRODUCT);

    fn poll<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
        future.poll(&mut Context::from_waker(Waker::noop()))
    }

    fn cache(entries: usize, bytes: usize, ttl: Duration) -> PublicRegionCache<u32> {
        PublicRegionCache::new(NonZeroUsize::new(entries).unwrap(), NonZeroUsize::new(bytes).unwrap(), ttl)
    }

    fn render(html: &mut HtmlWriter, product: &(u32, u32)) -> Result<(), TreError> {
        html.push_raw(&product.1.to_string());
        Ok(())
    }

    #[test]
    fn invalidation_discards_a_pre_commit_fill_and_wakes_its_waiters() {
        let cache = cache(4, 32, Duration::from_secs(60));
        let (release, held) = oneshot::channel();
        let held = RefCell::new(Some(held));
        let first = || {
            let gate = held.borrow_mut().take();
            async move {
                if let Some(gate) = gate { gate.await.unwrap(); }
                Ok((1, 1))
            }
        };
        let mut leader = pin!(DETAIL.read(Some(&cache), 1, first, render));
        assert!(poll(leader.as_mut()).is_pending());

        let reads = Cell::new(0);
        let follower = || { reads.set(reads.get() + 1); ready(Ok((1, 2))) };
        let mut waiting = pin!(DETAIL.read(Some(&cache), 1, follower, render));
        assert!(poll(waiting.as_mut()).is_pending());
        assert_eq!(reads.get(), 0);

        PRODUCT.invalidate_committed(&cache, &(1, 2));
        assert_eq!(poll(waiting.as_mut()), Poll::Ready(Ok(Rc::from("2"))));
        release.send(()).unwrap();
        assert_eq!(poll(leader.as_mut()), Poll::Ready(Ok(Rc::from("2"))));
        assert_eq!(reads.get(), 1);
    }

    #[test]
    fn cancelled_fill_allows_next_reader_to_finish() {
        let cache = cache(1, 8, Duration::from_secs(60));
        let mut waiting = pin!(DETAIL.read(Some(&cache), 1, || ready(Ok((1, 2))), render));
        {
            let mut cancelled = pin!(DETAIL.read(Some(&cache), 1, pending, render));
            assert!(poll(cancelled.as_mut()).is_pending());
            assert!(poll(waiting.as_mut()).is_pending());
        }
        assert_eq!(poll(waiting.as_mut()), Poll::Ready(Ok(Rc::from("2"))));
    }

    #[test]
    fn respects_entry_limit_fragment_limit_and_expiration() {
        let bounded = cache(1, 1, Duration::from_secs(60));
        let expired = cache(1, 32, Duration::ZERO);
        for (cache, sequence) in [(&bounded, [(1, 1), (2, 2), (1, 33), (1, 4)]),
            (&expired, [(1, 1), (1, 2), (1, 3), (1, 4)])] {
            for product in sequence {
                let mut read = pin!(DETAIL.read(Some(cache), product.0, || ready(Ok(product)), render));
                assert_eq!(poll(read.as_mut()), Poll::Ready(Ok(Rc::from(product.1.to_string()))));
            }
        }
    }
}
