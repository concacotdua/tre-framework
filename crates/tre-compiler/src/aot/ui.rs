use std::collections::BTreeMap;

use oxc_span::Span;
use tre_core::{TemplateAttr, TemplateOp, TemplatePart};

use super::AotBuildContext;

#[derive(Clone)]
pub(crate) struct FormBinding {
    id: String,
    depth: usize,
    row_key: Option<String>,
}

impl FormBinding {
    fn attr(&self, suffix: &str) -> TemplateAttr {
        let expr = match &self.row_key {
            Some(key) => format!("@tre-form-key:{key}"),
            None if self.depth != 0 => format!("@tre-rows:{}", self.depth),
            None => return literal(format!("{}{suffix}", self.id)),
        };
        TemplateAttr::Template(vec![
            TemplatePart::Literal(self.id.clone()),
            TemplatePart::Expr(expr),
            TemplatePart::Literal(suffix.to_owned()),
        ])
    }

    fn state(&self, field: &str) -> String {
        match &self.row_key {
            Some(key) => format!("@tre-keyed-form:{}:{key}:{field}", self.id),
            None => format!("@tre-form:{}:{}:{field}", self.id, self.depth),
        }
    }
}

pub(super) fn prepare(
    view: &str,
    bindings: &mut BTreeMap<String, TemplateAttr>,
    styled: bool,
    ctx: &mut AotBuildContext<'_>,
    span: Span,
    children: &mut Vec<TemplateOp>,
) {
    match view {
        "Card" => {
            if let Some(title) = bindings.remove("title") {
                let id = bindings.get("labelledBy").cloned().unwrap_or_else(|| next_id(ctx).attr(""));
                bindings.insert("labelledBy".into(), id.clone());
                open(children, "h2", vec![("id", id)], false);
                text(children, title);
                close(children, "h2");
            }
            if let Some(label) = bindings.get("labelledBy") {
                ctx.ui_label = Some(label.clone());
            }
        }
        "Form" => {
            if ctx.ui_form.is_some() {
                ctx.unsupported(span, "nested Tre forms");
            }
            let mut form = next_id(ctx);
            if form.depth != 0 {
                match bindings.remove("formKey") {
                    Some(TemplateAttr::DynamicExpr(key)) => form.row_key = Some(key),
                    _ => ctx.unsupported(span, "repeated Form (provide a stable formKey from the row)"),
                }
            }
            bindings.entry("id".into()).or_insert_with(|| form.attr(""));
            let label = bindings.remove("label");
            if !bindings.contains_key("labelledBy") {
                if label.is_none() {
                    if let Some(inherited) = &ctx.ui_label {
                        bindings.insert("labelledBy".into(), inherited.clone());
                    }
                }
                if !bindings.contains_key("labelledBy") {
                    let id = form.attr("-label");
                    bindings.insert("labelledBy".into(), id.clone());
                    open(children, "span", vec![("id", id), ("hidden", literal(""))], false);
                    text(children, label.unwrap_or_else(|| literal("Form")));
                    close(children, "span");
                }
            }
            open(children, "input", vec![
                ("type", literal("hidden")), ("name", literal("__tre_form")), ("value", form.attr("")),
            ], true);
            let mut csrf = Vec::new();
            open(&mut csrf, "input", vec![
                ("type", literal("hidden")), ("name", literal("__tre_csrf")),
                ("value", TemplateAttr::DynamicExpr("@tre-csrf".into())),
            ], true);
            children.push(TemplateOp::Conditional {
                cond_key: "@tre-csrf !== undefined".into(), truthy: csrf, falsy: Vec::new(),
            });
            message(children, &form.state("error"), form.attr("-error"), styled);
            ctx.ui_form = Some(form);
        }
        "Dialog" if !styled => {
            let state = boolean_attr(bindings.get("open"), literal("open"), Some(literal("closed")));
            bindings.insert("state".into(), state.expect("dialog state has a default"));
        }
        "Tab" if !styled => {
            if let Some(current) = boolean_attr(bindings.get("current"), literal("page"), None) {
                bindings.insert("ariaCurrent".into(), current);
            }
        }
        "Toast" if !styled => {
            bindings.entry("closeLabel".into()).or_insert_with(|| literal("Dismiss"));
            if !bindings.contains_key("message") {
                let flash = "@tre-flash";
                bindings.insert("message".into(), when(&format!("{flash} !== undefined"), TemplateAttr::DynamicExpr(flash.into())));
                bindings.insert("hidden".into(), when(&format!("{flash} === undefined"), literal("")));
                bindings.insert("flash".into(), literal(""));
            }
        }
        "Button" => {
            bindings.entry("type".into()).or_insert_with(|| {
                literal(if ctx.ui_form.is_some() { "submit" } else { "button" })
            });
        }
        _ => {}
    }
}

pub(super) fn field(
    mut bindings: BTreeMap<String, TemplateAttr>,
    has_children: bool,
    preserve_draft: bool,
    styled: bool,
    ctx: &mut AotBuildContext<'_>,
    span: Span,
    out: &mut Vec<TemplateOp>,
) {
    let Some(TemplateAttr::Literal(name)) = bindings.remove("name") else {
        ctx.unsupported(span, "Field name (use a non-empty string literal)");
        return;
    };
    if name.is_empty()
        || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        || matches!(name.as_str(), "__tre_form" | "__tre_csrf")
        || has_children
    {
        ctx.unsupported(span, "Field shorthand (use a field name and omit children)");
        return;
    }
    let kind = match bindings.remove("as") {
        None => "input",
        Some(TemplateAttr::Literal(kind)) if kind == "input" => "input",
        Some(TemplateAttr::Literal(kind)) if kind == "textarea" => "textarea",
        _ => {
            ctx.unsupported(span, "Field as (use \"input\" or \"textarea\")");
            return;
        }
    };
    let automatic = next_id(ctx);
    let id = bindings.remove("id").unwrap_or_else(|| automatic.attr(""));
    let error_id = automatic.attr("-error");
    let label = bindings.remove("label").unwrap_or_else(|| literal(&name));
    open(out, "div", style(styled, "tre-ui-field"), false);
    open(out, "label", vec![("for", id.clone())], false);
    text(out, label);
    close(out, "label");

    let mut attrs = style(styled, "tre-ui-control");
    attrs.extend([("id", id), ("name", literal(&name))]);
    for (prop, attr) in [("required", "required"), ("maxLength", "maxlength"), ("placeholder", "placeholder"), ("rows", "rows")] {
        if let Some(value) = bindings.remove(prop) {
            attrs.push((attr, value));
        }
    }
    let error = ctx.ui_form.as_ref().map(|form| form.state(&format!("errors.{name}")));
    if let Some(error) = &error {
        let present = format!("{error} !== undefined");
        attrs.push(("aria-invalid", when(&present, literal("true"))));
        attrs.push(("aria-describedby", when(&present, error_id.clone())));
        attrs.push(("data-state", when(&present, literal("invalid"))));
    }
    let draft = ctx.ui_form.as_ref().filter(|_| preserve_draft)
        .map(|form| form.state(&format!("draft.{name}")));
    let initial = bindings.remove("value");
    if kind == "input" {
        if let Some(key) = draft {
            let cond_key = format!("{key} !== undefined");
            attrs.push(("value", TemplateAttr::Conditional {
                cond_key, truthy: Some(Box::new(TemplateAttr::DynamicExpr(key))), falsy: initial.map(Box::new),
            }));
        } else if let Some(value) = initial {
            attrs.push(("value", value));
        }
        open(out, kind, attrs, true);
    } else {
        open(out, kind, attrs, false);
        if let Some(key) = draft {
            let mut fallback = Vec::new();
            if let Some(value) = initial {
                text(&mut fallback, value);
            }
            out.push(TemplateOp::Conditional {
                cond_key: format!("{key} !== undefined"),
                truthy: vec![TemplateOp::DynamicText(key)],
                falsy: fallback,
            });
        } else if let Some(value) = initial {
            text(out, value);
        }
        close(out, kind);
    }
    if let Some(error) = error {
        message(out, &error, error_id, styled);
    }
    close(out, "div");
}

fn next_id(ctx: &mut AotBuildContext<'_>) -> FormBinding {
    ctx.automatic_id_count += 1;
    FormBinding {
        id: format!("tre-{}-{}", ctx.automatic_id_prefix, ctx.automatic_id_count),
        depth: ctx.loop_vars.len(),
        row_key: None,
    }
}

fn message(out: &mut Vec<TemplateOp>, key: &str, id: TemplateAttr, styled: bool) {
    let mut body = Vec::new();
    let mut attrs = style(styled, "tre-ui-field-error");
    attrs.extend([("id", id), ("role", literal("alert"))]);
    open(&mut body, "p", attrs, false);
    body.push(TemplateOp::DynamicText(key.to_owned()));
    close(&mut body, "p");
    out.push(TemplateOp::Conditional { cond_key: format!("{key} !== undefined"), truthy: body, falsy: Vec::new() });
}

fn boolean_attr(value: Option<&TemplateAttr>, yes: TemplateAttr, no: Option<TemplateAttr>) -> Option<TemplateAttr> {
    match value {
        Some(TemplateAttr::Literal(_)) => Some(yes),
        Some(TemplateAttr::DynamicExpr(key)) => Some(TemplateAttr::Conditional {
            cond_key: key.clone(), truthy: Some(Box::new(yes)), falsy: no.map(Box::new),
        }),
        Some(TemplateAttr::Conditional { cond_key, truthy, falsy }) => Some(TemplateAttr::Conditional {
            cond_key: cond_key.clone(),
            truthy: boolean_attr(truthy.as_deref(), yes.clone(), no.clone()).map(Box::new),
            falsy: boolean_attr(falsy.as_deref(), yes, no).map(Box::new),
        }),
        _ => no,
    }
}

fn style(styled: bool, class: &'static str) -> Vec<(&'static str, TemplateAttr)> {
    styled.then(|| ("class", literal(class))).into_iter().collect()
}

fn literal(value: impl Into<String>) -> TemplateAttr {
    TemplateAttr::Literal(value.into())
}

fn when(key: &str, value: TemplateAttr) -> TemplateAttr {
    TemplateAttr::Conditional { cond_key: key.to_owned(), truthy: Some(Box::new(value)), falsy: None }
}

fn open(out: &mut Vec<TemplateOp>, tag: &str, attrs: Vec<(&str, TemplateAttr)>, self_closing: bool) {
    out.push(TemplateOp::OpenTag {
        tag: tag.into(),
        attrs: attrs.into_iter().map(|(name, value)| (name.into(), value)).collect(),
        self_closing,
    });
}

fn close(out: &mut Vec<TemplateOp>, tag: &str) {
    out.push(TemplateOp::CloseTag(tag.into()));
}

fn text(out: &mut Vec<TemplateOp>, value: TemplateAttr) {
    match value {
        TemplateAttr::Literal(value) => out.push(TemplateOp::Text(value)),
        TemplateAttr::DynamicExpr(key) => out.push(TemplateOp::DynamicText(key)),
        TemplateAttr::Template(parts) => {
            for part in parts {
                match part {
                    TemplatePart::Literal(value) => out.push(TemplateOp::Text(value)),
                    TemplatePart::Expr(key) => out.push(TemplateOp::DynamicText(key)),
                }
            }
        }
        TemplateAttr::Conditional { cond_key, truthy, falsy } => {
            let mut yes = Vec::new();
            let mut no = Vec::new();
            if let Some(op) = truthy { text(&mut yes, *op); }
            if let Some(op) = falsy { text(&mut no, *op); }
            out.push(TemplateOp::Conditional { cond_key, truthy: yes, falsy: no });
        }
        TemplateAttr::EventQrl { .. } => unreachable!("UI labels are text"),
    }
}

pub(super) fn live_region(bindings: &BTreeMap<String, TemplateAttr>) -> Option<(String, String, Option<u16>)> {
    let name = |key: &str, extra: u8| {
        let TemplateAttr::Literal(value) = bindings.get(key)? else { return None };
        (!value.is_empty() && value.len() <= 80
            && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_') || b == extra))
            .then(|| value.clone())
    };
    let refresh = match bindings.get("fallbackRefresh") {
        None => None,
        Some(TemplateAttr::Literal(value)) => Some(value.parse::<u16>().ok().filter(|n| (5..=3600).contains(n))?),
        _ => return None,
    };
    Some((name("id", b'-')?, name("topic", b':')?, refresh))
}
