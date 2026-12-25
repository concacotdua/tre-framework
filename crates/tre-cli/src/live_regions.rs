use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use giong::sync::mpsc::Receiver;
use tre_core::manifest::LiveRegionMeta;
use tre_core::{AotComponent, TemplateAttr, TemplateOp, TreCode, TreError};
use tre_live::{LiveBroker, RegionHub};
use tre_router::postgres::{Config, ErrorKind, Pool};

use crate::{ProjectGeneration, ReleaseApp};

const COALESCE_WINDOW: Duration = Duration::from_millis(40);

pub(crate) fn metadata<'a>(
    pages: impl Iterator<Item = (&'a str, &'a AotComponent)>,
) -> Result<Vec<LiveRegionMeta>, TreError> {
    let mut output = Vec::new();
    let mut keys = BTreeSet::new();
    for (route, page) in pages {
        let mut ids = BTreeSet::new();
        for op in &page.ops {
            let TemplateOp::LiveRegion { id, topic, fallback_refresh, children } = op else {
                if contains_region(std::slice::from_ref(op)) {
                    return Err(invalid(route, "live regions must occur outside conditions, loops and deferred panels"));
                }
                continue;
            };
            if route.contains('{') || !ids.insert(id) || !keys.insert((topic, id)) || output.len() == 128 {
                return Err(invalid(route, "live regions require a static route, a unique id per page and a unique topic/id pair (128 maximum)"));
            }
            if ids.len() > 4 || !safe_fragment(children) {
                return Err(invalid(route, "use at most four read-only live regions per page; keep forms and resumable controls outside"));
            }
            output.push(LiveRegionMeta {
                id: id.clone(), topic: topic.clone(), route: route.to_owned(), fallback_refresh: *fallback_refresh,
            });
        }
    }
    output.sort_by(|a, b| (&a.route, &a.id).cmp(&(&b.route, &b.id)));
    Ok(output)
}

fn contains_region(ops: &[TemplateOp]) -> bool {
    ops.iter().any(|op| match op {
        TemplateOp::LiveRegion { .. } => true,
        TemplateOp::Each { body, .. } => contains_region(body),
        TemplateOp::Conditional { truthy, falsy, .. } => contains_region(truthy) || contains_region(falsy),
        TemplateOp::Suspense { children, fallback, .. } => contains_region(children) || contains_region(fallback),
        _ => false,
    })
}

fn safe_fragment(ops: &[TemplateOp]) -> bool {
    ops.iter().all(|op| match op {
        TemplateOp::OpenTag { tag, attrs, .. } => {
            !matches!(tag.as_str(), "form" | "input" | "button" | "textarea" | "select" | "iframe" | "script")
                && !attrs.iter().any(|(_, attr)| matches!(attr, TemplateAttr::EventQrl { .. }))
        }
        TemplateOp::Each { body, .. } => safe_fragment(body),
        TemplateOp::Conditional { truthy, falsy, .. } => safe_fragment(truthy) && safe_fragment(falsy),
        TemplateOp::Suspense { .. } | TemplateOp::SignalText { .. } | TemplateOp::LiveText { .. }
        | TemplateOp::Slot | TemplateOp::LiveRegion { .. } => false,
        _ => true,
    })
}

fn invalid(route: &str, message: &str) -> TreError {
    TreError::from_code(TreCode::Q0401, format!("{route}: {message}"))
}

pub(crate) fn configuration() -> std::io::Result<(usize, Option<(Config, String)>)> {
    let bad = |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, message.to_owned());
    let limit = match std::env::var("TRE_LIVE_REGION_LIMIT") {
        Ok(value) => value.parse::<usize>().ok().filter(|n| (1..=100_000).contains(n))
            .ok_or_else(|| bad("TRE_LIVE_REGION_LIMIT must be between 1 and 100000"))?,
        Err(_) => 1024,
    };
    let bridge = match std::env::var("TRE_LIVE_PG_CHANNEL") {
        Ok(channel) => {
            if channel.is_empty() || channel.len() > 63
                || !channel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(bad("invalid TRE_LIVE_PG_CHANNEL"));
            }
            let url = std::env::var("TRE_DATABASE_URL").map_err(|_| bad("set TRE_DATABASE_URL for live PostgreSQL notifications"))?;
            let config = Config::from_url(&url).map_err(|_| bad("invalid TRE_DATABASE_URL"))?;
            Some((config, channel))
        }
        Err(_) => None,
    };
    Ok((limit, bridge))
}

pub(crate) fn listen(hub: RegionHub, config: Option<(Config, String)>) {
    let Some((config, channel)) = config else { return };
    let config = config.max_result_size(128 * 1024);
    drop(giong::spawn(giong::until_shutdown(async move {
        let pool = Pool::new(config, 1);
        let mut attempts = 0u32;
        let mut connected_before = false;
        loop {
            if let Ok(mut listener) = pool.listen(&channel).await {
                if connected_before {
                    hub.pg_reconnected();
                }
                connected_before = true;
                listener.set_auto_reconnect(false);
                attempts = 0;
                hub.invalidate_all();
                loop {
                    match listener.recv().await {
                        Ok(message) => {
                            let topic = message.payload();
                            if topic.len() <= 80 {
                                hub.invalidate(topic);
                            }
                        }
                        Err(error) if error.kind() == ErrorKind::NotificationsMissed => {
                            // The listener overflowed. Refresh from the database.
                            hub.pg_resynced();
                            hub.invalidate_all();
                        }
                        Err(_) => break,
                    }
                }
            }
            giong::time::sleep(retry_delay(attempts, jitter())).await;
            attempts = attempts.saturating_add(1);
        }
    })));
}

fn retry_delay(attempts: u32, sample: u64) -> Duration {
    let base_ms = (1000u64 << attempts.min(4)).min(15_000);
    let spread = base_ms / 4;
    Duration::from_millis(base_ms - spread + sample % (spread + 1))
}

fn jitter() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(std::time::SystemTime::now())
}

pub(crate) fn render_pump<A: ReleaseApp + 'static>(
    mut source: impl FnMut() -> Result<(Arc<ProjectGeneration>, Rc<A>), TreError> + 'static,
    live: LiveBroker,
    hub: RegionHub,
    mut wake: Receiver<()>,
) {
    drop(giong::spawn(giong::until_shutdown(async move {
        let mut next_refresh = Instant::now();
        while wake.recv().await.is_some() {
            let wait = next_refresh.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                giong::time::sleep(wait).await;
            }
            // Drain a wake left by notifications that arrived during this window.
            // Read pending after draining so a concurrent invalidation is never lost.
            let _ = wake.try_recv();
            let (generation, pending) = hub.take_pending();
            if pending.is_empty() {
                continue;
            }
            let (release, app) = match source() {
                Ok(source) => source,
                Err(error) => {
                    eprintln!("[tre live] could not prepare public region loaders: {}", error.code);
                    next_refresh = Instant::now() + COALESCE_WINDOW;
                    continue;
                }
            };
            let mut pages = BTreeMap::new();
            for region in &release.bundle.manifest.live_regions {
                if !pending.contains(&region.topic) {
                    continue;
                }
                if !pages.contains_key(&region.route) {
                    pages.insert(&region.route, app.load_public_region(&region.route, &live).await);
                }
                let render = match &pages[&region.route] {
                    Ok(ctx) => {
                        let page = release.pages[&region.route].as_ref().expect("validated live region");
                        tre_ssr::render_live_region(page, &region.id, ctx)
                    }
                    Err(error) => Err(error.clone()),
                };
                match render {
                    Ok(html) => { hub.publish(generation, &region.topic, &region.id, &html); }
                    Err(error) => eprintln!("[tre live] could not render {}: {}", region.id, error.code),
                }
            }
            // Let the first update after idle through immediately. Fold changes
            // that arrive while loading or just after publishing into one refresh.
            next_refresh = Instant::now() + COALESCE_WINDOW;
        }
    })));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postgres_retry_grows_with_jitter_and_respects_the_cap() {
        let to_ms = Duration::from_millis;
        for (attempt, max_ms) in [1000, 2000, 4000, 8000, 15_000, 15_000].into_iter().enumerate() {
            let attempt = attempt as u32;
            let spread = max_ms / 4;
            assert_eq!(retry_delay(attempt, 0), to_ms(max_ms - spread));
            assert_eq!(retry_delay(attempt, spread), to_ms(max_ms));
        }
        assert!(retry_delay(u32::MAX, u64::MAX) <= to_ms(15_000));
    }
}
