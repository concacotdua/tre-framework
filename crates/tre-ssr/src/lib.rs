//! # tre-ssr
//!
//! Zero-hydration Resumable & Out-of-Order Streaming SSR engine built on
//! [`giong`] and [`giong_http::Body::channel`].

pub mod aot;
pub mod html;
pub mod isolate;
pub mod stream;
pub mod zero_js_stream;

pub use aot::{render_aot_component, render_deferred_panel, render_live_region, stream_aot_page, AotRenderContext};
pub use html::{escape_attr, escape_html, HtmlWriter, INLINE_SWAP_SCRIPT};
pub use isolate::WorkerJsIsolate;
pub use stream::{collect_deferred_panels, render_deferred_response, render_streaming_response, SsrPageSpec, SuspenseResult, SuspenseTask};
