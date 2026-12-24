use std::collections::BTreeMap;
use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use giong_http::{Body, Response};
use tre_core::{ContainerId, Snapshot};

use crate::html::{HtmlWriter, INLINE_SWAP_SCRIPT};

/// Output produced by an async `<Suspense>` boundary on a Gióng worker.
#[derive(Debug, Clone)]
pub struct SuspenseResult {
    pub slot_id: u32,
    pub html: String,
    pub delta: Option<(ContainerId, Snapshot)>,
}

/// Local (`!Send`) Suspense future executed directly on the request's Gióng worker.
pub type SuspenseTask = Pin<Box<dyn Future<Output = SuspenseResult>>>;

/// Complete page specification passed to [`render_streaming_response`].
pub struct SsrPageSpec {
    /// Immediate App Shell HTML (doctype, `<head>`, layout, Suspense placeholders).
    pub shell_prefix: Vec<u8>,
    /// Closing HTML emitted after all Suspense boundaries finish (kernel `<script>`, `</body></html>`).
    pub shell_suffix: Vec<u8>,
    /// `Link: </_tre/...>; rel=modulepreload` header targets sent immediately with the response head.
    pub preload_links: Vec<String>,
    /// Concurrent async Suspense boundaries streamed out-of-order as each resolves.
    pub suspense_tasks: Vec<SuspenseTask>,
    /// Optional HTML comment keepalive interval while waiting on slow Suspense boundaries.
    /// Also detects closed HTTP/1.1 clients promptly when no chunk has resolved yet.
    pub heartbeat: Option<Duration>,
}

enum PollEvent {
    Resolved(SuspenseResult),
    Heartbeat,
}

/// Immediately returns an HTTP 200 streaming HTML response on [`giong_http::Body::channel`].
///
/// - Sends `Link: <...>; rel=modulepreload` headers and `shell_prefix` at `t=0ms` before slow loaders finish.
/// - Streams resolved `<Suspense>` chunks out-of-order as each future completes.
/// - Cancellation-safe: if the client disconnects, `BodySender::send` fails and all pending
///   `SuspenseTask`s are dropped cleanly on the Gióng worker.
pub fn render_streaming_response(spec: SsrPageSpec) -> Response {
    let mut resp = Response::new(200).header("content-type", "text/html; charset=utf-8");

    if !spec.preload_links.is_empty() {
        let link_val = spec
            .preload_links
            .iter()
            .map(|p| format!("<{}>; rel=modulepreload", p.replace(['\r', '\n'], "")))
            .collect::<Vec<_>>()
            .join(", ");
        resp = resp.header("link", &link_val);
    }
    resp.body(stream_body(spec, false))
}

/// Streams route panels for the external browser patch script, preserving the document headers.
pub fn render_deferred_response(response: Response, spec: SsrPageSpec) -> Response {
    response.body(stream_body(spec, true))
}

/// Resolves the same panels for a buffered document without requiring browser JavaScript.
pub async fn collect_deferred_panels(tasks: Vec<SuspenseTask>) -> BTreeMap<u32, String> {
    let mut slots: Vec<_> = tasks.into_iter().map(Some).collect();
    let mut panels = BTreeMap::new();
    while let Some(panel) = poll_fn(|cx| poll_boundary(&mut slots, cx)).await {
        panels.insert(panel.slot_id, panel.html);
    }
    panels
}

fn poll_boundary(slots: &mut [Option<SuspenseTask>], cx: &mut Context<'_>) -> Poll<Option<SuspenseResult>> {
    let mut pending = false;
    for slot in slots {
        if let Some(future) = slot {
            if let Poll::Ready(panel) = future.as_mut().poll(cx) {
                *slot = None;
                return Poll::Ready(Some(panel));
            }
            pending = true;
        }
    }
    if pending { Poll::Pending } else { Poll::Ready(None) }
}

fn stream_body(spec: SsrPageSpec, external_swap: bool) -> Body {
    let (tx, body) = Body::channel();
    let tasks = spec.suspense_tasks;
    let prefix = spec.shell_prefix;
    let suffix = spec.shell_suffix;
    let heartbeat = spec.heartbeat;

    drop(giong::spawn(async move {
        if tx.send(prefix).await.is_err() {
            return;
        }

        if !external_swap && !tasks.is_empty() {
            if tx.send(INLINE_SWAP_SCRIPT.as_bytes().to_vec()).await.is_err() {
                return;
            }
        }

        // Poll all pending Suspense futures concurrently; flush whichever completes first.
        let mut slots: Vec<Option<SuspenseTask>> = tasks.into_iter().map(Some).collect();
        let mut remaining = slots.len();
        let mut hb_fut: Option<Pin<Box<dyn Future<Output = ()>>>> =
            heartbeat.map(|d| Box::pin(giong::time::sleep(d)) as Pin<Box<dyn Future<Output = ()>>>);

        while remaining > 0 {
            let ev = poll_fn(|cx| {
                if let Poll::Ready(Some(panel)) = poll_boundary(&mut slots, cx) {
                    return Poll::Ready(PollEvent::Resolved(panel));
                }
                if let Some(hb) = hb_fut.as_mut() {
                    if hb.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(PollEvent::Heartbeat);
                    }
                }
                Poll::Pending
            })
            .await;

            match ev {
                PollEvent::Heartbeat => {
                    if tx.send(b"<!-- -->".to_vec()).await.is_err() {
                        return;
                    }
                    hb_fut = heartbeat
                        .map(|d| Box::pin(giong::time::sleep(d)) as Pin<Box<dyn Future<Output = ()>>>);
                }
                PollEvent::Resolved(next_done) => {
                    remaining -= 1;

                    let mut w = HtmlWriter::with_capacity(next_done.html.len() + 128);
                    let delta_ref = next_done
                        .delta
                        .as_ref()
                        .map(|(cid, snap)| (cid, snap));
                    if external_swap {
                        w.deferred_chunk(next_done.slot_id, &next_done.html);
                    } else if w.suspense_chunk(next_done.slot_id, &next_done.html, delta_ref).is_err() {
                        tx.abort();
                        return;
                    }
                    if tx.send(w.into_bytes()).await.is_err() {
                        // Client disconnected: drop remaining futures cleanly.
                        return;
                    }
                }
            }
        }

        let _ = tx.send(suffix).await;
    }));

    body
}
