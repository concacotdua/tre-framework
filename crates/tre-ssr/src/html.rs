use std::fmt::Write;
use tre_core::{ContainerId, QrlRef, Snapshot, TreError};

/// Minimal inline out-of-order Suspense slot swapper (< 260 bytes).
/// Moves `<div hidden tre:p="id">` content before `<template tre:s="id">` and cleans fallback.
pub const INLINE_SWAP_SCRIPT: &str = concat!(
    "<script>window.__tre_swap=(id)=>{",
    "const t=document.querySelector(`template[tre\\\\:s=\"${id}\"]`),",
    "f=document.querySelector(`[tre\\\\:sf=\"${id}\"]`),",
    "p=document.querySelector(`[tre\\\\:p=\"${id}\"]`);",
    "if(t&&p){while(p.firstChild)t.parentNode.insertBefore(p.firstChild,t);t.remove();p.remove();if(f)f.remove();}",
    "};</script>"
);

/// Appends HTML-escaped text content (`&`, `<`, `>`, `"`, `'`) to `out`.
pub fn escape_html(input: &str, out: &mut String) {
    let mut start = 0;
    for (index, byte) in input.bytes().enumerate() {
        let entity = match byte {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#39;",
            _ => continue,
        };
        // All five escaped bytes are ASCII, hence UTF-8 character boundaries.
        out.push_str(&input[start..index]);
        out.push_str(entity);
        start = index + 1;
    }
    out.push_str(&input[start..]);
}

/// Appends HTML-escaped attribute value to `out`.
pub fn escape_attr(input: &str, out: &mut String) {
    escape_html(input, out);
}

/// Zero-copy-friendly buffered HTML & Resumability directive writer.
#[derive(Debug, Default, Clone)]
pub struct HtmlWriter {
    buf: String,
}

impl HtmlWriter {
    pub fn new() -> Self {
        Self {
            buf: String::with_capacity(4096),
        }
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: String::with_capacity(cap),
        }
    }

    /// Writes `<!DOCTYPE html>` and `<head>` including `modulepreload` hints for QRL chunks.
    pub fn doctype_head(&mut self, title: &str, preload_chunks: &[&str], head_extra: &str) {
        self.buf.push_str("<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">");
        self.buf
            .push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
        self.buf.push_str("<title>");
        escape_html(title, &mut self.buf);
        self.buf.push_str("</title>");
        for chunk in preload_chunks {
            self.buf.push_str("<link rel=\"modulepreload\" href=\"");
            escape_attr(chunk, &mut self.buf);
            self.buf.push_str("\">");
        }
        self.buf.push_str(head_extra);
        self.buf.push_str("</head><body>");
    }

    pub fn push_raw(&mut self, raw: &str) {
        self.buf.push_str(raw);
    }

    pub fn push_text(&mut self, text: &str) {
        escape_html(text, &mut self.buf);
    }

    pub(crate) fn push_attr_value(&mut self, value: &str) {
        escape_attr(value, &mut self.buf);
    }

    /// Opens a resumable container boundary (`<div tre:container="..." tre:v="1">`).
    pub fn begin_container(&mut self, id: &ContainerId) {
        self.buf.push_str("<div tre:container=\"");
        escape_attr(id.as_str(), &mut self.buf);
        self.buf.push_str("\" tre:v=\"1\">");
    }

    pub fn end_container(&mut self) {
        self.buf.push_str("</div>");
    }

    /// Emits a `tre:on="<event>:<qrl_id>[#slots]"` attribute fragment.
    pub fn event_attr(&mut self, event: &str, qrl: &QrlRef) {
        self.event_bindings([(event, qrl)]);
    }

    pub(crate) fn event_bindings<'a>(
        &mut self,
        bindings: impl IntoIterator<Item = (&'a str, &'a QrlRef)>,
    ) {
        let mut bindings = bindings.into_iter().peekable();
        if bindings.peek().is_none() {
            return;
        }
        self.buf.push_str(" tre:on=\"");
        for (index, (event, qrl)) in bindings.enumerate() {
            if index > 0 {
                self.buf.push(';');
            }
            escape_attr(event, &mut self.buf);
            self.buf.push(':');
            escape_attr(&qrl.to_binding_token(), &mut self.buf);
        }
        self.buf.push('"');
    }

    /// Emits a signal-bound text node (`<span tre:t="<id>">value</span>`).
    pub fn signal_text(&mut self, signal_id: u32, initial: &str) {
        let _ = write!(self.buf, "<span tre:t=\"{signal_id}\">");
        escape_html(initial, &mut self.buf);
        self.buf.push_str("</span>");
    }

    /// Emits a live signal-bound node (`<span tre:live="<topic>">value</span>`).
    pub fn live_signal_text(&mut self, topic: &str, initial: &str) {
        self.buf.push_str("<span tre:live=\"");
        escape_attr(topic, &mut self.buf);
        self.buf.push_str("\">");
        escape_html(initial, &mut self.buf);
        self.buf.push_str("</span>");
    }

    /// Emits a streaming Suspense placeholder + fallback HTML.
    pub fn suspense_placeholder(&mut self, slot_id: u32, fallback_html: &str) {
        let _ = write!(
            self.buf,
            "<template tre:s=\"{slot_id}\"></template><div tre:sf=\"{slot_id}\">{fallback_html}</div>"
        );
    }

    pub(crate) fn deferred_placeholder(&mut self, slot_id: u32, fallback_html: &str) {
        let _ = write!(self.buf, "<template data-tre-defer=\"{slot_id}\"></template><div data-tre-fallback=\"{slot_id}\">{fallback_html}</div>");
    }

    pub(crate) fn deferred_chunk(&mut self, slot_id: u32, html: &str) {
        // The readiness marker follows the closing template even when bytes are split by the network.
        let _ = write!(self.buf, "<template data-tre-panel=\"{slot_id}\">{html}</template><template data-tre-panel-ready=\"{slot_id}\"></template>");
    }

    /// Emits an out-of-order resolved Suspense chunk + optional snapshot delta + swap script call.
    pub fn suspense_chunk(
        &mut self,
        slot_id: u32,
        resolved_html: &str,
        delta: Option<(&ContainerId, &Snapshot)>,
    ) -> Result<(), TreError> {
        let _ = write!(
            self.buf,
            "<div hidden tre:p=\"{slot_id}\">{resolved_html}</div>"
        );
        if let Some((cid, snap)) = delta {
            self.snapshot_script(cid, snap)?;
        }
        let _ = write!(self.buf, "<script>__tre_swap({slot_id});</script>");
        Ok(())
    }

    /// Embeds a compact `TRES` binary snapshot script for a container.
    pub fn snapshot_script(&mut self, id: &ContainerId, snap: &Snapshot) -> Result<(), TreError> {
        let b64 = snap.encode_base64url()?;
        self.buf.push_str("<script type=\"tre/bin\" tre:c=\"");
        escape_attr(id.as_str(), &mut self.buf);
        self.buf.push_str("\">");
        self.buf.push_str(&b64);
        self.buf.push_str("</script>");
        Ok(())
    }

    /// Emits the tiny `@tre/core` ES module bootstrap and closes `</body></html>`.
    pub fn end_document(&mut self, kernel_src: Option<&str>) {
        if let Some(src) = kernel_src {
            self.buf.push_str("<script type=\"module\" src=\"");
            escape_attr(src, &mut self.buf);
            self.buf.push_str("\"></script>");
        }
        self.buf.push_str("</body></html>");
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf.into_bytes()
    }

    pub(crate) fn into_string(self) -> String {
        self.buf
    }

    pub fn as_str(&self) -> &str {
        &self.buf
    }
}
