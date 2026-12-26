use std::borrow::Cow;
use std::collections::BTreeMap;
use tre_core::{
    AotComponent, ContainerId, QrlId, QrlRef, Snapshot, SnapshotValue, TemplateAttr, TemplateOp,
    TemplatePart, TreCode, TreError,
};

use crate::html::HtmlWriter;
use crate::stream::{render_streaming_response, SsrPageSpec, SuspenseTask};

/// Context passed into the zero-JS Track A AOT template executor.
#[derive(Clone, Debug, Default)]
pub struct AotRenderContext {
    /// Initial signal values keyed by slot index.
    pub signals: BTreeMap<u32, SnapshotValue>,
    /// Live signal initial display values keyed by topic name.
    pub live_initials: BTreeMap<String, String>,
    /// Dynamic expression values keyed by expression source string (e.g. `props.title`).
    pub dynamics: BTreeMap<String, String>,
    /// List expression items keyed by collection expression (e.g. `props.tasks`),
    /// where each item maps field names (e.g. `id`, `title`) to display strings.
    pub lists: BTreeMap<String, Vec<BTreeMap<String, String>>>,
    /// HTML rendered by the AOT renderer for resolved panels in a full document response.
    pub deferred_html: BTreeMap<u32, String>,
}

/// Render one deferred boundary's children with its own loader props.
pub fn render_deferred_panel(comp: &AotComponent, slot: u32, ctx: &AotRenderContext) -> Result<String, TreError> {
    let Some(children) = comp.ops.iter().find_map(|op| match op {
        TemplateOp::Suspense { slot_id, loader: Some(_), children, .. } if *slot_id == slot => Some(children),
        _ => None,
    }) else {
        return Err(TreError::from_code(TreCode::Q0202, format!("missing deferred panel `{slot}`")));
    };
    let mut writer = HtmlWriter::new();
    render_ops(children, comp, ctx, &[], &mut writer)?;
    Ok(writer.into_string())
}

/// Renders the body of a public region using the same HTML escaping as the page.
pub fn render_live_region(comp: &AotComponent, id: &str, ctx: &AotRenderContext) -> Result<String, TreError> {
    let children = comp.ops.iter().find_map(|op| match op {
        TemplateOp::LiveRegion { id: region, children, .. } if region == id => Some(children),
        _ => None,
    }).ok_or_else(|| TreError::from_code(TreCode::Q0401, "live region not found"))?;
    let mut writer = HtmlWriter::new();
    render_ops(children, comp, ctx, &[], &mut writer)?;
    Ok(writer.into_string())
}

/// Renders an [`AotComponent`] compiled from `.tsx` directly into resumable HTML + binary `TRES`
/// snapshot without starting any JS VM (Track A fast-path).
pub fn render_aot_component(
    comp: &AotComponent,
    container_id: &ContainerId,
    ctx: &AotRenderContext,
    w: &mut HtmlWriter,
) -> Result<(), TreError> {
    w.begin_container(container_id);
    render_ops(&comp.ops, comp, ctx, &[], w)?;

    let mut snap = Snapshot::new();
    for (slot, _) in comp.signal_slots.iter().enumerate() {
        let idx = slot as u32;
        let val = ctx.signals.get(&idx).or_else(|| comp.signal_defaults.get(&idx))
            .cloned().unwrap_or(SnapshotValue::I64(0));
        snap.insert(idx, val);
    }
    if !snap.entries.is_empty() {
        w.snapshot_script(container_id, &snap)?;
    }
    w.end_container();
    Ok(())
}

/// Convenience helper: streams an [`AotComponent`] directly as a full `giong_http::Response`.
pub fn stream_aot_page(
    title: &str,
    preload_links: Vec<String>,
    comp: &AotComponent,
    container_id: &ContainerId,
    ctx: &AotRenderContext,
    suspense_tasks: Vec<SuspenseTask>,
    kernel_src: Option<&str>,
) -> Result<giong_http::Response, TreError> {
    let preload_strs: Vec<&str> = preload_links.iter().map(String::as_str).collect();
    let mut prefix = HtmlWriter::new();
    prefix.doctype_head(title, &preload_strs, "");
    render_aot_component(comp, container_id, ctx, &mut prefix)?;

    let mut suffix = HtmlWriter::new();
    suffix.end_document(kernel_src);

    Ok(render_streaming_response(SsrPageSpec {
        shell_prefix: prefix.into_bytes(),
        shell_suffix: suffix.into_bytes(),
        preload_links,
        suspense_tasks,
        heartbeat: None,
    }))
}

fn render_ops(
    ops: &[TemplateOp],
    comp: &AotComponent,
    ctx: &AotRenderContext,
    scopes: &[(&str, &BTreeMap<String, String>, usize)],
    w: &mut HtmlWriter,
) -> Result<(), TreError> {
    for op in ops {
        match op {
            TemplateOp::OpenTag {
                tag,
                attrs,
                self_closing,
            } => {
                w.push_raw("<");
                w.push_raw(tag);
                let mut bindings = Vec::new();
                for (name, val) in attrs {
                    emit_attr(w, name, val, comp, ctx, scopes, &mut bindings)?;
                }
                w.event_bindings(bindings.iter().map(|(event, qrl)| (*event, qrl)));
                if *self_closing && is_void_tag(tag) {
                    w.push_raw(">");
                } else if *self_closing {
                    w.push_raw("></");
                    w.push_raw(tag);
                    w.push_raw(">");
                } else {
                    w.push_raw(">");
                }
            }
            TemplateOp::CloseTag(tag) => {
                w.push_raw("</");
                w.push_raw(tag);
                w.push_raw(">");
            }
            TemplateOp::Text(txt) => w.push_text(txt),
            TemplateOp::SignalText {
                slot,
                default_text,
                ..
            } => {
                let text = ctx
                    .signals
                    .get(slot)
                    .or_else(|| comp.signal_defaults.get(slot))
                    .map(format_snapshot_text)
                    .unwrap_or_else(|| default_text.clone());
                w.signal_text(*slot, &text);
            }
            TemplateOp::LiveText {
                topic,
                default_text,
            } => {
                let text = ctx
                    .live_initials
                    .get(topic)
                    .cloned()
                    .unwrap_or_else(|| default_text.clone());
                w.live_signal_text(topic, &text);
            }
            TemplateOp::DynamicText(expr) => {
                let value = resolve_dynamic(expr, ctx, scopes)
                    .ok_or_else(|| missing_prop(expr))?;
                w.push_text(&value);
            }
            TemplateOp::Conditional {
                cond_key,
                truthy,
                falsy,
            } => {
                let branch = if eval_cond(cond_key, ctx, scopes) {
                    truthy
                } else {
                    falsy
                };
                render_ops(branch, comp, ctx, scopes, w)?;
            }
            TemplateOp::Each {
                list_key,
                item_var,
                body,
            } => {
                let items = ctx
                    .lists
                    .get(list_key)
                    .ok_or_else(|| missing_prop(list_key))?;
                let mut next_scopes = Vec::with_capacity(scopes.len() + 1);
                next_scopes.extend_from_slice(scopes);
                for (index, item) in items.iter().enumerate() {
                    next_scopes.push((item_var.as_str(), item, index));
                    render_ops(body, comp, ctx, &next_scopes, w)?;
                    next_scopes.pop();
                }
            }
            TemplateOp::LiveRegion { id, topic, children, .. } => {
                w.push_raw("<section");
                push_escaped_attr(w, "id", id);
                push_escaped_attr(w, "data-tre-live-region", topic);
                w.push_raw(">");
                render_ops(children, comp, ctx, scopes, w)?;
                w.push_raw("</section>");
            }
            TemplateOp::Slot => {}
            TemplateOp::Suspense {
                slot_id, loader, fallback, ..
            } => {
                if loader.is_some() {
                    if let Some(html) = ctx.deferred_html.get(slot_id) {
                        w.push_raw(html);
                        continue;
                    }
                }
                let mut fw = HtmlWriter::with_capacity(128);
                render_ops(fallback, comp, ctx, scopes, &mut fw)?;
                if loader.is_some() {
                    w.deferred_placeholder(*slot_id, fw.as_str());
                } else {
                    w.suspense_placeholder(*slot_id, fw.as_str());
                }
            }
        }
    }
    Ok(())
}

fn emit_attr<'a>(
    w: &mut HtmlWriter,
    name: &'a str,
    val: &'a TemplateAttr,
    comp: &AotComponent,
    ctx: &'a AotRenderContext,
    scopes: &[(&str, &'a BTreeMap<String, String>, usize)],
    bindings: &mut Vec<(&'a str, QrlRef)>,
) -> Result<(), TreError> {
    match val {
        TemplateAttr::Literal(s) => {
            w.push_raw(" ");
            w.push_raw(name);
            if !s.is_empty() {
                w.push_raw("=\"");
                w.push_attr_value(s);
                w.push_raw("\"");
            }
        }
        TemplateAttr::EventQrl {
            event,
            qrl_id,
            captures,
        } => {
            let qid = QrlId::parse(qrl_id)?;
            let mut slots = Vec::with_capacity(captures.len());
            for capture in captures {
                let slot = comp
                    .signal_slots
                    .iter()
                    .position(|n| n == capture)
                    .ok_or_else(|| {
                        TreError::from_code(
                            tre_core::TreCode::Q0104,
                            format!("AOT event capture `{capture}` has no signal slot"),
                        )
                    })?;
                slots.push(slot as u32);
            }
            bindings.push((event.as_str(), QrlRef::new(qid, "", event, slots)));
        }
        TemplateAttr::DynamicExpr(expr) => {
            let resolved = resolve_dynamic(expr, ctx, scopes).ok_or_else(|| missing_prop(expr))?;
            push_escaped_attr(w, name, &resolved);
        }
        TemplateAttr::Template(parts) => {
            w.push_raw(" ");
            w.push_raw(name);
            w.push_raw("=\"");
            for part in parts {
                match part {
                    TemplatePart::Literal(lit) => w.push_attr_value(lit),
                    TemplatePart::Expr(expr) => {
                        let resolved = resolve_dynamic(expr, ctx, scopes)
                            .ok_or_else(|| missing_prop(expr))?;
                        w.push_attr_value(&resolved);
                    }
                }
            }
            w.push_raw("\"");
        }
        TemplateAttr::Conditional {
            cond_key,
            truthy,
            falsy,
        } => {
            let chosen = if eval_cond(cond_key, ctx, scopes) {
                truthy.as_deref()
            } else {
                falsy.as_deref()
            };
            if let Some(inner) = chosen {
                emit_attr(w, name, inner, comp, ctx, scopes, bindings)?;
            }
        }
    }
    Ok(())
}

fn push_escaped_attr(w: &mut HtmlWriter, name: &str, value: &str) {
    w.push_raw(" ");
    w.push_raw(name);
    w.push_raw("=\"");
    w.push_attr_value(value);
    w.push_raw("\"");
}

fn resolve_dynamic<'a>(
    expr: &str,
    ctx: &'a AotRenderContext,
    scopes: &[(&str, &'a BTreeMap<String, String>, usize)],
) -> Option<Cow<'a, str>> {
    let row_suffix = |depth| {
        use std::fmt::Write;
        let mut suffix = String::new();
        for (_, _, index) in scopes.iter().take(depth) {
            let _ = write!(suffix, "-{index}");
        }
        suffix
    };
    if let Some(depth) = expr.strip_prefix("@tre-rows:") {
        return Some(Cow::Owned(row_suffix(depth.parse().ok()?)));
    }
    if let Some(key) = expr.strip_prefix("@tre-form-key:") {
        return form_key_suffix(resolve_dynamic(key, ctx, scopes)?.as_ref()).map(Cow::Owned);
    }
    if let Some(binding) = expr.strip_prefix("@tre-keyed-form:") {
        let (id, rest) = binding.split_once(':')?;
        let (key, field) = rest.split_once(':')?;
        let suffix = form_key_suffix(resolve_dynamic(key, ctx, scopes)?.as_ref())?;
        return ctx.dynamics.get(&format!("form.{id}{suffix}.{field}"))
            .map(|value| Cow::Borrowed(value.as_str()));
    }
    if let Some(binding) = expr.strip_prefix("@tre-form:") {
        let (id, rest) = binding.split_once(':')?;
        let (depth, field) = rest.split_once(':')?;
        let key = format!("form.{id}{}.{field}", row_suffix(depth.parse().ok()?));
        return ctx.dynamics.get(&key).map(|value| Cow::Borrowed(value.as_str()));
    }
    for (item_var, fields, _) in scopes.iter().rev() {
        if expr == *item_var {
            if let Some(val) = fields.get("") {
                return Some(Cow::Borrowed(val.as_str()));
            }
        }
        if let Some(rest) = expr.strip_prefix(item_var).and_then(|s| s.strip_prefix('.')) {
            if let Some(val) = fields.get(rest) {
                return Some(Cow::Borrowed(val.as_str()));
            }
        }
    }
    if let Some(val) = ctx.dynamics.get(expr) {
        return Some(Cow::Borrowed(val.as_str()));
    }
    if let Some(list_key) = expr.strip_suffix(".length") {
        if let Some(list) = ctx.lists.get(list_key) {
            return Some(Cow::Owned(list.len().to_string()));
        }
    }
    None
}

fn form_key_suffix(key: &str) -> Option<String> {
    if key.is_empty() {
        return None;
    }
    let hash = QrlId::from_symbol("form-key", key);
    Some(format!("-r{}", &hash.as_str()[2..]))
}

fn eval_cond(
    expr: &str,
    ctx: &AotRenderContext,
    scopes: &[(&str, &BTreeMap<String, String>, usize)],
) -> bool {
    if let Some(inner) = expr.strip_prefix('!') {
        return !eval_cond(inner, ctx, scopes);
    }
    for (op, expected_eq) in [(" === ", true), (" !== ", false)] {
        if let Some((key, raw_lit)) = expr.split_once(op) {
            let val = resolve_dynamic(key, ctx, scopes);
            let matched = match raw_lit {
                "undefined" | "null" => val.as_deref().is_none_or(str::is_empty),
                "true" => val.as_deref().is_some_and(is_truthy),
                "false" => val.as_deref().is_none_or(|v| !is_truthy(v)),
                s if s.starts_with('"') => unquote_string_literal(s)
                    .is_some_and(|lit| val.as_deref() == Some(lit.as_str())),
                num => val.as_deref() == Some(num),
            };
            return if expected_eq { matched } else { !matched };
        }
    }
    resolve_dynamic(expr, ctx, scopes).is_some_and(|v| is_truthy(&v))
}

fn unquote_string_literal(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn is_truthy(val: &str) -> bool {
    !val.is_empty() && val != "false" && val != "0"
}

fn missing_prop(key: &str) -> TreError {
    TreError::from_code(TreCode::Q0104, format!("no AOT render value was supplied for `{key}`"))
}

fn format_snapshot_text(val: &SnapshotValue) -> String {
    match val {
        SnapshotValue::Null => String::new(),
        SnapshotValue::Bool(b) => b.to_string(),
        SnapshotValue::I64(n) => n.to_string(),
        SnapshotValue::F64(f) => f.to_string(),
        SnapshotValue::String(s) => s.clone(),
        SnapshotValue::BigInt(s) => s.clone(),
        other => format!("{other:?}"),
    }
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "source" | "track" | "wbr"
    )
}
