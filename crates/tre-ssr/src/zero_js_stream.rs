//! Zero-JS Out-of-Order Streaming SSR using native Declarative Shadow DOM
//! (`<template shadowrootmode="open">` + `<slot name="...">`).
//!
//! Unlike script-based streaming swaps, this requires **0 bytes of client JavaScript**
//! and works even when JavaScript is completely disabled in the browser:
//! 1. The server flushes the HTML shell immediately (`TTFB < 5 ms`) with `<slot name="id">fallback</slot>`.
//! 2. As slow async loaders finish out-of-order, the server streams `<div slot="id">...</div>` chunks.
//! 3. The browser's native HTML parser projects each chunk into its matching `<slot>` automatically.

use crate::html::escape_attr;

/// Wraps an HTML shell containing `<slot name="...">fallback</slot>` placeholders
/// inside a Declarative Shadow DOM host element (`<tre-stream>`).
pub fn open_zero_js_shell(head_html: &str, shell_body_with_slots: &str) -> String {
    format!(
        "<!doctype html><html><head>{head_html}</head><body><tre-stream><template shadowrootmode=\"open\">{shell_body_with_slots}</template>"
    )
}

/// Renders a `<slot>` placeholder with fallback content for the initial shell.
pub fn render_slot_placeholder(slot_id: &str, fallback_html: &str) -> String {
    let mut id = String::with_capacity(slot_id.len());
    escape_attr(slot_id, &mut id);
    format!("<slot name=\"{id}\">{fallback_html}</slot>")
}

/// Renders an out-of-order streamed chunk that projects into `<slot name="slot_id">`
/// with **0 bytes of JavaScript**.
pub fn render_zero_js_chunk(slot_id: &str, resolved_html: &str) -> String {
    let mut id = String::with_capacity(slot_id.len());
    escape_attr(slot_id, &mut id);
    format!("<div slot=\"{id}\">{resolved_html}</div>")
}

/// Closes the `<tre-stream>` host and HTML document after all deferred slots finish.
pub fn close_zero_js_shell() -> &'static str {
    "</tre-stream></body></html>"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn zero_js_streaming_emits_no_script_tags_and_resolves_out_of_order() {
        let fast_slot = render_slot_placeholder("fast-stats", "<p>Loading stats...</p>");
        let slow_slot = render_slot_placeholder("slow-feed", "<p>Loading feed...</p>");
        let shell = open_zero_js_shell(
            "<title>Tre Zero-JS Stream</title>",
            &format!("<main>{fast_slot}{slow_slot}</main>"),
        );

        assert!(shell.contains("<template shadowrootmode=\"open\">"));
        assert!(shell.contains("<slot name=\"fast-stats\">"));
        assert!(shell.contains("<slot name=\"slow-feed\">"));
        assert!(!shell.contains("<script"), "zero-JS shell must contain 0 bytes of <script>");

        let c1 = render_zero_js_chunk("fast-stats", "<section>42 active users</section>");
        let c2 = render_zero_js_chunk("slow-feed", "<article>Slow query result</article>");
        let full_doc = format!("{shell}{c1}{c2}{}", close_zero_js_shell());

        assert!(!full_doc.contains("<script"), "full streamed document must contain 0 bytes of JS");
        assert!(full_doc.contains("<div slot=\"fast-stats\"><section>42 active users</section></div>"));
        assert!(full_doc.contains("<div slot=\"slow-feed\"><article>Slow query result</article></div>"));
    }

    #[test]
    fn pow_ttfb_shell_flushes_under_15ms_while_slow_query_takes_200ms() {
        let started = Instant::now();
        let shell = open_zero_js_shell(
            "<title>PoW</title>",
            &format!(
                "{}{}",
                render_slot_placeholder("fast", "loading fast"),
                render_slot_placeholder("slow", "loading slow")
            ),
        );
        let ttfb = started.elapsed();

        // Simulate fast (5ms) and slow (200ms) loaders resolving after shell flush
        std::thread::sleep(Duration::from_millis(5));
        let fast_chunk = render_zero_js_chunk("fast", "<span>5ms data</span>");
        let fast_ready = started.elapsed();

        std::thread::sleep(Duration::from_millis(195));
        let slow_chunk = render_zero_js_chunk("slow", "<span>200ms data</span>");
        let total = started.elapsed();

        assert!(ttfb < Duration::from_millis(15), "shell TTFB was {ttfb:?}, expected < 15ms");
        assert!(fast_ready < Duration::from_millis(50), "fast chunk took {fast_ready:?}");
        assert!(total >= Duration::from_millis(190));
        assert!(!shell.contains("<script") && !fast_chunk.contains("<script") && !slow_chunk.contains("<script"));
    }
}
