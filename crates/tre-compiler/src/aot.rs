use std::collections::BTreeMap;
use std::fmt::Write;

use oxc_ast::ast::{
    ArrowFunctionBody, BinaryOperator, BindingPattern, Expression, JSXAttributeItem,
    JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement, JSXElementName, JSXExpression,
    JSXFragment, LogicalOperator, Statement, TemplateLiteral, UnaryOperator,
};
use oxc_span::{GetSpan, Span};
use tre_core::{AotComponent, QrlId, TemplateAttr, TemplateOp, TemplatePart, TreCode, TreError};

use crate::BoundaryKind;

pub(crate) mod ui;
use crate::views::{PropKind, ViewGraph, ViewModule};

/// Body of a local component eligible for zero-JS AOT inlining inside the same module.
pub enum LocalBody<'a> {
    Stmts(&'a [Statement<'a>]),
    Expr(&'a Expression<'a>),
}

/// A local component declaration inside a `.tsx` module (`function Badge(props) { ... }`).
pub struct LocalComponent<'a> {
    pub props_param: Option<String>,
    pub body: LocalBody<'a>,
}

/// Active prop/children bindings while lowering an inlined local component.
pub struct InlinedFrame {
    pub props_param: Option<String>,
    pub bindings: BTreeMap<String, TemplateAttr>,
    pub children: Vec<TemplateOp>,
}

/// Context extracted from a `component$(() => { ... })` body to lower JSX into [`AotComponent`].
pub struct AotBuildContext<'a> {
    pub module_path: &'a str,
    pub source: &'a str,
    pub qrl_by_span_start: &'a BTreeMap<u32, (QrlId, Vec<String>)>,
    pub signal_slots: &'a BTreeMap<String, u32>,
    pub signal_defaults: &'a BTreeMap<u32, tre_core::SnapshotValue>,
    pub live_topics: &'a BTreeMap<String, String>,
    pub live_defaults: &'a BTreeMap<String, String>,
    pub local_components: &'a BTreeMap<String, LocalComponent<'a>>,
    pub(crate) views: &'a ViewGraph<'a>,
    pub(crate) view: Option<&'a ViewModule<'a>>,
    pub next_suspense_id: u32,
    pub diagnostics: Vec<TreError>,
    pub loop_vars: Vec<(String, String)>,
    pub(crate) loop_scope_start: usize,
    pub inlined_frames: Vec<InlinedFrame>,
    pub(crate) automatic_id_prefix: &'a str,
    pub(crate) automatic_id_count: u32,
    pub(crate) ui_form: Option<ui::FormBinding>,
    pub(crate) ui_label: Option<TemplateAttr>,
}

impl AotBuildContext<'_> {
    fn unsupported(&mut self, span: Span, feature: &str) {
        let (line, column) = crate::offset_to_line_col(self.source, span.start);
        let source = slice(self.source, span.start, span.end);
        self.diagnostics.push(
            TreError::from_code(TreCode::Q0104, format!("unsupported AOT {feature}: `{source}`"))
                .with_location(format!("{}:{line}:{column}", self.module_path)),
        );
    }
}

#[derive(Debug, Clone)]
enum ResolvedValue {
    Absent,
    Key(String),
    Literal(String),
    Template(Vec<TemplatePart>),
    Conditional(String, Option<Box<TemplateAttr>>, Option<Box<TemplateAttr>>),
    Children,
}

fn is_active_props_ident(ident: &str, inlined_frames: &[InlinedFrame]) -> bool {
    match inlined_frames.last() {
        Some(frame) => frame.props_param.as_deref() == Some(ident),
        None => ident == "props",
    }
}

fn resolve_expr_value(
    expr: &Expression<'_>,
    ctx: &AotBuildContext<'_>,
) -> Option<ResolvedValue> {
    match expr {
        Expression::ParenthesizedExpression(p) => resolve_expr_value(&p.expression, ctx),
        Expression::StaticMemberExpression(member) => {
            if let Expression::Identifier(obj) = &member.object {
                if is_active_props_ident(obj.name.as_str(), &ctx.inlined_frames) {
                    let field = member.property.name.as_str();
                    if let Some(frame) = ctx.inlined_frames.last() {
                        if field == "children" {
                            return Some(ResolvedValue::Children);
                        }
                        return match frame.bindings.get(field) {
                            Some(TemplateAttr::Literal(s)) => Some(ResolvedValue::Literal(s.clone())),
                            Some(TemplateAttr::DynamicExpr(k)) => Some(ResolvedValue::Key(k.clone())),
                            Some(TemplateAttr::Template(parts)) => {
                                Some(ResolvedValue::Template(parts.clone()))
                            }
                            Some(TemplateAttr::Conditional {
                                cond_key,
                                truthy,
                                falsy,
                            }) => Some(ResolvedValue::Conditional(
                                cond_key.clone(),
                                truthy.clone(),
                                falsy.clone(),
                            )),
                            _ => Some(ResolvedValue::Absent),
                        };
                    }
                    return Some(ResolvedValue::Key(format!("props.{field}")));
                }
            }
            match resolve_expr_value(&member.object, ctx)? {
                ResolvedValue::Key(base) => {
                    Some(ResolvedValue::Key(format!("{base}.{}", member.property.name)))
                }
                _ => None,
            }
        }
        Expression::Identifier(name) => ctx.loop_vars[ctx.loop_scope_start..].iter().rev()
            .find(|(binding, _)| binding == name.name.as_str())
            .map(|(_, key)| ResolvedValue::Key(key.clone())),
        _ => None,
    }
}

fn prop_key(expr: &Expression<'_>, ctx: &AotBuildContext<'_>) -> Option<String> {
    match resolve_expr_value(expr, ctx)? {
        ResolvedValue::Key(k) => Some(k),
        _ => None,
    }
}

fn literal_repr(expr: &Expression<'_>) -> Option<String> {
    match expr {
        Expression::ParenthesizedExpression(p) => literal_repr(&p.expression),
        Expression::StringLiteral(s) => s
            .value
            .as_str()
            .and_then(|v| serde_json::to_string(v).ok()),
        Expression::NumericLiteral(n) => Some(n.value.to_string()),
        Expression::BooleanLiteral(b) => Some(b.value.to_string()),
        Expression::NullLiteral(_) => Some("null".to_string()),
        Expression::Identifier(id) if id.name == "undefined" => Some("undefined".to_string()),
        _ => None,
    }
}

fn cond_expr_key(expr: &Expression<'_>, ctx: &AotBuildContext<'_>) -> Option<String> {
    match expr {
        Expression::ParenthesizedExpression(p) => cond_expr_key(&p.expression, ctx),
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => {
            let inner = cond_expr_key(&u.argument, ctx)?;
            Some(format!("!{inner}"))
        }
        Expression::BinaryExpression(bin) => {
            let op = match bin.operator {
                BinaryOperator::Equality | BinaryOperator::StrictEquality => "===",
                BinaryOperator::Inequality | BinaryOperator::StrictInequality => "!==",
                _ => return None,
            };
            if let (Some(key), Some(lit)) = (prop_key(&bin.left, ctx), literal_repr(&bin.right)) {
                Some(format!("{key} {op} {lit}"))
            } else if let (Some(lit), Some(key)) =
                (literal_repr(&bin.left), prop_key(&bin.right, ctx))
            {
                Some(format!("{key} {op} {lit}"))
            } else {
                None
            }
        }
        _ => prop_key(expr, ctx),
    }
}

fn lower_template_literal(
    tpl: &TemplateLiteral<'_>,
    ctx: &AotBuildContext<'_>,
) -> Option<Vec<TemplatePart>> {
    let mut parts = Vec::new();
    for (i, quasi) in tpl.quasis.iter().enumerate() {
        let lit = quasi
            .value
            .cooked
            .as_ref()
            .and_then(|c| c.as_str())
            .unwrap_or_else(|| quasi.value.raw.as_str());
        if !lit.is_empty() {
            parts.push(TemplatePart::Literal(lit.to_string()));
        }
        if let Some(expr) = tpl.expressions.get(i) {
            match resolve_expr_value(expr, ctx)? {
                ResolvedValue::Key(k) => parts.push(TemplatePart::Expr(k)),
                ResolvedValue::Literal(s) => {
                    if !s.is_empty() {
                        parts.push(TemplatePart::Literal(s));
                    }
                }
                ResolvedValue::Template(inner) => parts.extend(inner),
                ResolvedValue::Absent => {}
                ResolvedValue::Conditional(..) | ResolvedValue::Children => return None,
            }
        }
    }
    Some(parts)
}

fn lower_attr_expression(
    expr: &Expression<'_>,
    ctx: &AotBuildContext<'_>,
) -> Option<Option<TemplateAttr>> {
    match expr {
        Expression::ParenthesizedExpression(p) => lower_attr_expression(&p.expression, ctx),
        Expression::StringLiteral(lit) => {
            Some(lit.value.as_str().map(|v| TemplateAttr::Literal(v.to_string())))
        }
        Expression::NumericLiteral(lit) => {
            Some(Some(TemplateAttr::Literal(lit.value.to_string())))
        }
        Expression::BooleanLiteral(lit) => Some(lit.value.then(|| TemplateAttr::Literal(String::new()))),
        Expression::NullLiteral(_) => Some(None),
        Expression::Identifier(id) if id.name == "undefined" => Some(None),
        Expression::TemplateLiteral(tpl) => {
            let parts = lower_template_literal(tpl, ctx)?;
            Some(Some(TemplateAttr::Template(parts)))
        }
        Expression::ConditionalExpression(cond) => {
            let cond_key = cond_expr_key(&cond.test, ctx)?;
            let truthy = lower_attr_expression(&cond.consequent, ctx)?.map(Box::new);
            let falsy = lower_attr_expression(&cond.alternate, ctx)?.map(Box::new);
            Some(Some(TemplateAttr::Conditional {
                cond_key,
                truthy,
                falsy,
            }))
        }
        Expression::LogicalExpression(logical) if logical.operator == LogicalOperator::And => {
            let cond_key = cond_expr_key(&logical.left, ctx)?;
            let truthy = lower_attr_expression(&logical.right, ctx)?.map(Box::new);
            Some(Some(TemplateAttr::Conditional {
                cond_key,
                truthy,
                falsy: None,
            }))
        }
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => {
            let cond_key = cond_expr_key(expr, ctx)?;
            Some(Some(TemplateAttr::Conditional {
                cond_key,
                truthy: Some(Box::new(TemplateAttr::Literal(String::new()))),
                falsy: None,
            }))
        }
        _ => match resolve_expr_value(expr, ctx)? {
            ResolvedValue::Absent => Some(None),
            ResolvedValue::Key(key) => Some(Some(TemplateAttr::DynamicExpr(key))),
            ResolvedValue::Literal(s) => Some(Some(TemplateAttr::Literal(s))),
            ResolvedValue::Template(parts) => Some(Some(TemplateAttr::Template(parts))),
            ResolvedValue::Conditional(cond_key, truthy, falsy) => {
                Some(Some(TemplateAttr::Conditional {
                    cond_key,
                    truthy,
                    falsy,
                }))
            }
            ResolvedValue::Children => None,
        },
    }
}

pub fn lower_jsx_from_fn_body(
    name: String,
    qrl_id: String,
    body_stmts: &[Statement<'_>],
    ctx: &mut AotBuildContext<'_>,
) -> Option<AotComponent> {
    let mut ops = Vec::new();
    for stmt in body_stmts {
        if let Statement::ReturnStatement(ret) = stmt {
            if let Some(arg) = &ret.argument {
                lower_expression(arg, ctx, &mut ops);
            }
        }
    }
    if ops.is_empty() {
        return None;
    }
    let mut ordered_signals: Vec<(u32, String)> = ctx
        .signal_slots
        .iter()
        .map(|(k, &v)| (v, k.clone()))
        .collect();
    ordered_signals.sort_by_key(|(slot, _)| *slot);

    Some(AotComponent {
        name,
        qrl_id,
        signal_slots: ordered_signals.into_iter().map(|(_, s)| s).collect(),
        signal_defaults: ctx.signal_defaults.clone(),
        ops,
    })
}

pub fn lower_expression(
    expr: &Expression<'_>,
    ctx: &mut AotBuildContext<'_>,
    out: &mut Vec<TemplateOp>,
) {
    match expr {
        Expression::ParenthesizedExpression(p) => lower_expression(&p.expression, ctx, out),
        Expression::JSXElement(el) => lower_jsx_element(el, ctx, out),
        Expression::JSXFragment(frag) => lower_jsx_fragment(frag, ctx, out),
        Expression::StringLiteral(literal) => {
            if let Some(text) = literal.value.as_str() {
                out.push(TemplateOp::Text(text.to_string()));
            }
        }
        Expression::NumericLiteral(literal) => out.push(TemplateOp::Text(literal.value.to_string())),
        Expression::BooleanLiteral(_) | Expression::NullLiteral(_) => {}
        Expression::LogicalExpression(logical) if logical.operator == LogicalOperator::And => {
            let Some(cond_key) = cond_expr_key(&logical.left, ctx) else {
                ctx.unsupported(expr.span(), "JSX expression");
                return;
            };
            let mut truthy = Vec::new();
            lower_expression(&logical.right, ctx, &mut truthy);
            out.push(TemplateOp::Conditional {
                cond_key,
                truthy,
                falsy: Vec::new(),
            });
        }
        Expression::ConditionalExpression(cond) => {
            let Some(cond_key) = cond_expr_key(&cond.test, ctx) else {
                ctx.unsupported(expr.span(), "JSX expression");
                return;
            };
            let mut truthy = Vec::new();
            lower_expression(&cond.consequent, ctx, &mut truthy);
            let mut falsy = Vec::new();
            lower_expression(&cond.alternate, ctx, &mut falsy);
            out.push(TemplateOp::Conditional {
                cond_key,
                truthy,
                falsy,
            });
        }
        Expression::CallExpression(call) => {
            if let Expression::StaticMemberExpression(mem) = &call.callee {
                if mem.property.name == "map" && call.arguments.len() == 1 {
                    if let Some(list_key) = prop_key(&mem.object, ctx) {
                        if let Some(Expression::ArrowFunctionExpression(arrow)) =
                            call.arguments[0].as_expression()
                        {
                            if let Some(param) = arrow.params.items.first() {
                                if let BindingPattern::BindingIdentifier(ident) = &param.pattern {
                                    let binding = ident.name.to_string();
                                    let item_var = if ctx.loop_vars.iter().any(|(_, key)| key == &binding) {
                                        format!("@tre-loop-{}-{binding}", ctx.loop_vars.len())
                                    } else {
                                        binding.clone()
                                    };
                                    ctx.loop_vars.push((binding, item_var.clone()));
                                    let mut body = Vec::new();
                                    match &arrow.body {
                                        ArrowFunctionBody::FunctionBody(fb) => {
                                            for stmt in &fb.statements {
                                                if let Statement::ReturnStatement(ret) = stmt {
                                                    if let Some(arg) = &ret.argument {
                                                        lower_expression(arg, ctx, &mut body);
                                                    }
                                                }
                                            }
                                        }
                                        other => {
                                            if let Some(ret_expr) = other.as_expression() {
                                                lower_expression(ret_expr, ctx, &mut body);
                                            }
                                        }
                                    }
                                    ctx.loop_vars.pop();
                                    out.push(TemplateOp::Each {
                                        list_key,
                                        item_var,
                                        body,
                                    });
                                    return;
                                }
                            }
                        }
                    }
                }
            }
            ctx.unsupported(expr.span(), "JSX expression");
        }
        Expression::TemplateLiteral(tpl) => match lower_template_literal(tpl, ctx) {
            Some(parts) => {
                for part in parts {
                    match part {
                        TemplatePart::Literal(s) => out.push(TemplateOp::Text(s)),
                        TemplatePart::Expr(k) => out.push(TemplateOp::DynamicText(k)),
                    }
                }
            }
            None => ctx.unsupported(tpl.span, "JSX expression"),
        },
        _ => match resolve_expr_value(expr, ctx) {
            Some(ResolvedValue::Absent) => {}
            Some(ResolvedValue::Key(key)) => out.push(TemplateOp::DynamicText(key)),
            Some(ResolvedValue::Literal(s)) => {
                if !s.is_empty() {
                    out.push(TemplateOp::Text(s));
                }
            }
            Some(ResolvedValue::Template(parts)) => {
                for part in parts {
                    match part {
                        TemplatePart::Literal(s) => out.push(TemplateOp::Text(s)),
                        TemplatePart::Expr(k) => out.push(TemplateOp::DynamicText(k)),
                    }
                }
            }
            Some(ResolvedValue::Conditional(cond_key, truthy, falsy)) => {
                let to_ops = |attr: Option<Box<TemplateAttr>>| match attr.map(|b| *b) {
                    Some(TemplateAttr::Literal(s)) if !s.is_empty() => vec![TemplateOp::Text(s)],
                    Some(TemplateAttr::DynamicExpr(k)) => vec![TemplateOp::DynamicText(k)],
                    Some(TemplateAttr::Template(parts)) => parts
                        .into_iter()
                        .map(|p| match p {
                            TemplatePart::Literal(s) => TemplateOp::Text(s),
                            TemplatePart::Expr(k) => TemplateOp::DynamicText(k),
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                out.push(TemplateOp::Conditional {
                    cond_key,
                    truthy: to_ops(truthy),
                    falsy: to_ops(falsy),
                });
            }
            Some(ResolvedValue::Children) => {
                if let Some(frame) = ctx.inlined_frames.last() {
                    out.extend(frame.children.iter().cloned());
                }
            }
            None => ctx.unsupported(expr.span(), "JSX expression"),
        },
    }
}

fn lower_jsx_fragment(
    frag: &JSXFragment<'_>,
    ctx: &mut AotBuildContext<'_>,
    out: &mut Vec<TemplateOp>,
) {
    for child in &frag.children {
        lower_jsx_child(child, ctx, out);
    }
}

fn lower_jsx_element(
    el: &JSXElement<'_>,
    ctx: &mut AotBuildContext<'_>,
    out: &mut Vec<TemplateOp>,
) {
    let tag = jsx_element_name(&el.opening_element.name);

    // Special `<Suspense fallback={...}>` and Gióng-First `<defer fallback={...}>` streaming lowering!
    if tag == "Suspense" || tag == "defer" {
        if ctx.view.is_some() {
            ctx.unsupported(el.opening_element.name.span(), "deferred boundary inside a view");
            return;
        }
        ctx.next_suspense_id += 1;
        let slot_id = ctx.next_suspense_id;
        let mut fallback = Vec::new();
        let mut loader = None;
        for item in &el.opening_element.attributes {
            if let JSXAttributeItem::Attribute(attr) = item {
                if let JSXAttributeName::Identifier(id) = &attr.name {
                    if tag == "defer" && id.name == "name" {
                        if let Some(JSXAttributeValue::StringLiteral(value)) = &attr.value {
                            if let Some(name) = value.value.as_str().filter(|name| !name.is_empty()) {
                                loader = Some(name.to_owned());
                                continue;
                            }
                        }
                        ctx.unsupported(attr.span, "deferred panel name (use a non-empty string literal)");
                    }
                    if id.name == "fallback" {
                        if let Some(JSXAttributeValue::ExpressionContainer(ec)) = &attr.value {
                            if let Some(expr) = ec.expression.as_expression() {
                                lower_expression(expr, ctx, &mut fallback);
                            }
                        } else if let Some(JSXAttributeValue::Element(e)) = &attr.value {
                            lower_jsx_element(e, ctx, &mut fallback);
                        } else if let Some(JSXAttributeValue::StringLiteral(s)) = &attr.value {
                            if let Some(txt) = s.value.as_str() {
                                fallback.push(TemplateOp::Text(txt.to_string()));
                            }
                        }
                    }
                }
            }
        }
        let mut children = Vec::new();
        for child in &el.children {
            lower_jsx_child(child, ctx, &mut children);
        }
        out.push(TemplateOp::Suspense {
            slot_id,
            loader,
            fallback,
            children,
        });
        return;
    }

    if tag == "Slot" {
        if let Some(frame) = ctx.inlined_frames.last() {
            out.extend(frame.children.iter().cloned());
        } else {
            out.push(TemplateOp::Slot);
        }
        return;
    }

    if tag.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        || matches!(&el.opening_element.name, JSXElementName::MemberExpression(_) | JSXElementName::ThisExpression(_))
    {
        if matches!(&el.opening_element.name, JSXElementName::Identifier(_) | JSXElementName::IdentifierReference(_)) {
            let graph = ctx.views;
            let imports = ctx.view.map_or(&graph.imports, |view| &view.imports);
            let imported = imports.get(&tag).map(|reference| {
                let (path, view) = graph.modules.get_key_value(&reference.module).expect("linked view");
                (path.as_str(), view, &view.components[&reference.export])
            });
            let local = imported.map(|(_, _, component)| component).or_else(|| {
                ctx.view.map_or(ctx.local_components, |view| &view.components).get(&tag)
            });
            if let Some(local) = local {
                if ctx.inlined_frames.len() >= 16 {
                    ctx.unsupported(el.opening_element.name.span(), "recursive JSX component");
                    return;
                }
                let bundled_view = imports.get(&tag)
                    .filter(|reference| matches!(reference.module.as_str(), crate::views::BUNDLED_UI_MODULE | crate::TRE_HEADLESS_MODULE));
                let is_live_region = imports.get(&tag).is_some_and(|reference| {
                    reference.module == crate::TRE_LIVE_MODULE && reference.export == "LiveRegion"
                });
                let styled = bundled_view.is_some_and(|reference| reference.module == crate::views::BUNDLED_UI_MODULE);
                let bundled_view = bundled_view.map(|reference| reference.export.as_str());
                let mut bindings = BTreeMap::new();
                let contract = imports.get(&tag).and_then(|reference| {
                    graph.modules[&reference.module].props.get(&reference.export)
                });
                let mut supplied = std::collections::BTreeSet::new();
                for item in &el.opening_element.attributes {
                    let JSXAttributeItem::Attribute(attr) = item else {
                        ctx.unsupported(item.span(), "JSX spread attribute");
                        continue;
                    };
                    let Some(key) = jsx_attr_name(&attr.name) else {
                        ctx.unsupported(attr.name.span(), "JSX attribute name");
                        continue;
                    };
                    if key == "key" && !ctx.loop_vars.is_empty() {
                        continue;
                    }
                    if let Some(contract) = contract {
                        let actual = match &attr.value {
                            None => Some(PropKind::Boolean),
                            Some(JSXAttributeValue::StringLiteral(_)) => Some(PropKind::String),
                            Some(JSXAttributeValue::ExpressionContainer(expr)) => match expr.expression.as_expression() {
                                Some(Expression::StringLiteral(_) | Expression::TemplateLiteral(_)) => Some(PropKind::String),
                                Some(Expression::NumericLiteral(_)) => Some(PropKind::Number),
                                Some(Expression::BooleanLiteral(_)) => Some(PropKind::Boolean),
                                _ => None,
                            },
                            _ => None,
                        };
                        let message = if !supplied.insert(key.clone()) {
                            Some(format!("duplicate prop `{key}` on view `{tag}`"))
                        } else if let Some(prop) = contract.get(&key) {
                            if prop.kind.zip(actual).is_some_and(|(expected, actual)| expected != actual) {
                                Some(format!("incorrect type for prop `{key}` on view `{tag}`"))
                            } else { None }
                        } else if key != "children" {
                            Some(format!("unknown prop `{key}` on view `{tag}`"))
                        } else { None };
                        if let Some(message) = message {
                            ctx.diagnostics.push(crate::views::diagnostic(ctx.module_path, ctx.source, attr.span, message));
                        }
                    }
                    match &attr.value {
                        None => {
                            bindings.insert(key, TemplateAttr::Literal(String::new()));
                        }
                        Some(JSXAttributeValue::StringLiteral(lit)) => {
                            if let Some(v) = lit.value.as_str() {
                                bindings.insert(key, TemplateAttr::Literal(v.to_string()));
                            }
                        }
                        Some(JSXAttributeValue::ExpressionContainer(ec)) => {
                            if let Some(expr) = ec.expression.as_expression() {
                                match lower_attr_expression(expr, ctx) {
                                    Some(Some(val)) => {
                                        bindings.insert(key, val);
                                    }
                                    Some(None) => {}
                                    None => ctx.unsupported(expr.span(), "JSX attribute expression"),
                                }
                            } else {
                                ctx.unsupported(ec.span, "empty JSX attribute expression");
                            }
                        }
                        _ => ctx.unsupported(attr.span, "JSX attribute value"),
                    }
                }
                if let Some(contract) = contract {
                    for (name, prop) in contract {
                        if !prop.optional && !supplied.contains(name) && (name != "children" || el.children.is_empty()) {
                            let message = format!("missing required prop `{name}` on view `{tag}`");
                            ctx.diagnostics.push(crate::views::diagnostic(ctx.module_path, ctx.source, el.opening_element.span, message));
                        }
                    }
                }
                if imports.get(&tag).is_some_and(|reference| {
                    reference.module == crate::TRE_ICONS_MODULE && reference.export == "Icon"
                }) {
                    if !el.children.is_empty() || !crate::icons::lower(&bindings, out) {
                        ctx.unsupported(el.opening_element.span,
                            "Icon (use a built-in literal name, optional literal label and size, and omit children)");
                    }
                    return;
                }
                if is_live_region {
                    let result = ui::live_region(&bindings);
                    if let Some((id, topic, fallback_refresh)) = result {
                        let mut children = Vec::new();
                        for child in &el.children {
                            lower_jsx_child(child, ctx, &mut children);
                        }
                        out.push(TemplateOp::LiveRegion { id, topic, fallback_refresh, children });
                    } else {
                        ctx.unsupported(el.opening_element.span, "LiveRegion (use literal id, topic, and optional refresh of 5 to 3600 seconds)");
                    }
                    return;
                }
                if bundled_view == Some("Field") {
                    if supplied.contains("name") {
                        let preserve = match bindings.get("preserveDraft") {
                            Some(TemplateAttr::Literal(value)) if value.is_empty() => true,
                            None => !supplied.contains("preserveDraft"),
                            _ => {
                                ctx.unsupported(el.opening_element.span, "Field preserveDraft (use a boolean literal)");
                                false
                            }
                        };
                        ui::field(bindings, !el.children.is_empty(), preserve, styled, ctx, el.opening_element.span, out);
                        return;
                    }
                    if !supplied.contains("id") {
                        ctx.unsupported(el.opening_element.span, "Field (provide a name or an id)");
                    }
                }
                let mut children = Vec::new();
                let saved_form = ctx.ui_form.clone();
                let saved_label = ctx.ui_label.clone();
                if let Some(view) = bundled_view {
                    ui::prepare(view, &mut bindings, styled, ctx, el.opening_element.span, &mut children);
                }
                for child in &el.children {
                    lower_jsx_child(child, ctx, &mut children);
                }
                ctx.ui_form = saved_form;
                ctx.ui_label = saved_label;
                ctx.inlined_frames.push(InlinedFrame {
                    props_param: local.props_param.clone(),
                    bindings,
                    children,
                });
                let previous_scope = (ctx.module_path, ctx.source, ctx.view, ctx.loop_scope_start);
                ctx.loop_scope_start = ctx.loop_vars.len();
                if let Some((path, view, _)) = imported {
                    ctx.module_path = path;
                    ctx.source = view.source;
                    ctx.view = Some(view);
                }
                match local.body {
                    LocalBody::Stmts(stmts) => {
                        for stmt in stmts {
                            if let Statement::ReturnStatement(ret) = stmt {
                                if let Some(arg) = &ret.argument {
                                    lower_expression(arg, ctx, out);
                                }
                            }
                        }
                    }
                    LocalBody::Expr(expr) => lower_expression(expr, ctx, out),
                }
                (ctx.module_path, ctx.source, ctx.view, ctx.loop_scope_start) = previous_scope;
                ctx.inlined_frames.pop();
                return;
            }
        }
        ctx.unsupported(el.opening_element.name.span(), "nested JSX component");
        return;
    }

    let mut attrs = Vec::new();
    for item in &el.opening_element.attributes {
        let JSXAttributeItem::Attribute(attr) = item else {
            ctx.unsupported(item.span(), "JSX spread attribute");
            continue;
        };
        let Some(attr_name) = jsx_attr_name(&attr.name) else {
            ctx.unsupported(attr.name.span(), "JSX attribute name");
            continue;
        };
        let attr_name = attr_name.as_str();
        if attr_name == "key" && !ctx.loop_vars.is_empty() {
            continue;
        }

        let event_name = attr_name
            .strip_prefix("on:")
            .map(|s| s.to_ascii_lowercase())
            .or_else(|| {
                (BoundaryKind::from_callee_name(attr_name) == Some(BoundaryKind::ClientQrl)).then(|| {
                    attr_name
                        .strip_prefix("on")
                        .and_then(|s| s.strip_suffix('$'))
                        .unwrap_or(attr_name)
                        .to_ascii_lowercase()
                })
            });

        if let Some(event) = event_name {
            if ctx.view.is_some() {
                ctx.unsupported(attr.span, "event handler inside a view (pass interactive JSX as children)");
                continue;
            }
            if let Some(JSXAttributeValue::ExpressionContainer(ec)) = &attr.value {
                let fn_span_start = match &ec.expression {
                    JSXExpression::ArrowFunctionExpression(f) => Some(f.span.start),
                    JSXExpression::FunctionExpression(f) => Some(f.span.start),
                    _ => None,
                };
                if let Some(start) = fn_span_start {
                    if let Some((qrl_id, captures)) = ctx.qrl_by_span_start.get(&start) {
                        attrs.push((
                            "tre:on".to_string(),
                            TemplateAttr::EventQrl {
                                event,
                                qrl_id: qrl_id.as_str().to_string(),
                                captures: captures.clone(),
                            },
                        ));
                        continue;
                    }
                }
            }
            ctx.unsupported(attr.span, "event handler (expected an inline function)");
            continue;
        }

        if let Some(client_mode) = attr_name.strip_prefix("client:") {
            match tre_core::ClientHydrationMode::from_directive(client_mode) {
                Some(mode) => {
                    attrs.push((
                        "data-tre-mode".to_string(),
                        TemplateAttr::Literal(mode.as_attr().to_string()),
                    ));
                    if let Some(JSXAttributeValue::StringLiteral(s)) = &attr.value {
                        if let Some(module) = s.value.as_str() {
                            if !module.is_empty() {
                                attrs.push((
                                    "data-tre-module".to_string(),
                                    TemplateAttr::Literal(module.to_string()),
                                ));
                            }
                        }
                    }
                    continue;
                }
                None => {
                    ctx.unsupported(
                        attr.span,
                        "unknown client:* directive (expected client:load, client:visible, client:idle, or client:spa)",
                    );
                    continue;
                }
            }
        }

        if let Some(bind_attr) = attr_name.strip_prefix("bind:") {
            if ctx.view.is_some() {
                ctx.unsupported(attr.span, "reactive attribute inside a view");
                continue;
            }
            if let Some(JSXAttributeValue::ExpressionContainer(ec)) = &attr.value {
                if let Some(expr) = ec.expression.as_expression() {
                    if let Expression::Identifier(id) = expr {
                        if let Some(&slot) = ctx.signal_slots.get(id.name.as_str()) {
                            attrs.push(("tre:a".to_string(), TemplateAttr::Literal(format!("{slot}:{bind_attr}"))));
                            match ctx.signal_defaults.get(&slot) {
                                Some(tre_core::SnapshotValue::Bool(true)) => {
                                    attrs.push((bind_attr.to_string(), TemplateAttr::Literal(String::new())));
                                }
                                Some(tre_core::SnapshotValue::String(s)) if !s.is_empty() => {
                                    attrs.push((bind_attr.to_string(), TemplateAttr::Literal(s.clone())));
                                }
                                Some(tre_core::SnapshotValue::I64(n)) => {
                                    attrs.push((bind_attr.to_string(), TemplateAttr::Literal(n.to_string())));
                                }
                                _ => {}
                            }
                            continue;
                        }
                    }
                    match lower_attr_expression(expr, ctx) {
                        Some(Some(val)) => attrs.push((bind_attr.to_string(), val)),
                        Some(None) => {}
                        None => ctx.unsupported(expr.span(), "JSX attribute expression"),
                    }
                    continue;
                }
            }
            ctx.unsupported(attr.span, "JSX attribute expression");
            continue;
        }

        match &attr.value {
            None => attrs.push((attr_name.to_string(), TemplateAttr::Literal("".into()))),
            Some(JSXAttributeValue::StringLiteral(lit)) => {
                if let Some(v) = lit.value.as_str() {
                    attrs.push((attr_name.to_string(), TemplateAttr::Literal(v.to_string())));
                }
            }
            Some(JSXAttributeValue::ExpressionContainer(ec)) => {
                match ec.expression.as_expression() {
                    Some(expr) => match lower_attr_expression(expr, ctx) {
                        Some(Some(val)) => attrs.push((attr_name.to_string(), val)),
                        Some(None) => {}
                        None => ctx.unsupported(expr.span(), "JSX attribute expression"),
                    },
                    None => ctx.unsupported(ec.span, "empty JSX attribute expression"),
                }
            }
            _ => ctx.unsupported(attr.span, "JSX attribute value"),
        }
    }

    let self_closing = el.closing_element.is_none() || is_void_html_tag(&tag);
    out.push(TemplateOp::OpenTag {
        tag: tag.clone(),
        attrs,
        self_closing,
    });

    if !self_closing {
        for child in &el.children {
            lower_jsx_child(child, ctx, out);
        }
        out.push(TemplateOp::CloseTag(tag));
    }
}

fn lower_jsx_child(
    child: &JSXChild<'_>,
    ctx: &mut AotBuildContext<'_>,
    out: &mut Vec<TemplateOp>,
) {
    match child {
        JSXChild::Text(t) => {
            if let Some(text) = normalize_jsx_text(t.value.as_str()) {
                out.push(TemplateOp::Text(text));
            }
        }
        JSXChild::Element(el) => lower_jsx_element(el, ctx, out),
        JSXChild::Fragment(frag) => lower_jsx_fragment(frag, ctx, out),
        JSXChild::ExpressionContainer(ec) => {
            let signal_sym = match ec.expression.as_expression() {
                Some(Expression::StaticMemberExpression(mem)) if mem.property.name == "value" => {
                    if let Expression::Identifier(obj) = &mem.object {
                        Some(obj.name.as_str())
                    } else {
                        None
                    }
                }
                Some(Expression::Identifier(obj)) => Some(obj.name.as_str()),
                _ => None,
            };
            if let Some(sym) = signal_sym.filter(|_| ctx.view.is_none()) {
                if let Some(topic) = ctx.live_topics.get(sym) {
                    let default_text = ctx
                        .live_defaults
                        .get(topic)
                        .cloned()
                        .unwrap_or_default();
                    out.push(TemplateOp::LiveText {
                        topic: topic.clone(),
                        default_text,
                    });
                    return;
                }
                if let Some(&slot) = ctx.signal_slots.get(sym) {
                    out.push(TemplateOp::SignalText {
                        slot,
                        symbol: sym.to_string(),
                        default_text: "0".to_string(),
                    });
                    return;
                }
            }
            if let Some(expr) = ec.expression.as_expression() {
                lower_expression(expr, ctx, out);
            }
        }
        JSXChild::Spread(spread) => ctx.unsupported(spread.span, "JSX spread child"),
    }
}

fn normalize_jsx_text(raw: &str) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    let has_leading_nl = raw
        .chars()
        .take_while(|c| c.is_whitespace())
        .any(|c| matches!(c, '\n' | '\r'));
    let has_trailing_nl = raw
        .chars()
        .rev()
        .take_while(|c| c.is_whitespace())
        .any(|c| matches!(c, '\n' | '\r'));
    let lead_space = !has_leading_nl && raw.starts_with(char::is_whitespace);
    let trail_space = !has_trailing_nl && raw.ends_with(char::is_whitespace);
    let core = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(core.len() + 2);
    if lead_space {
        out.push(' ');
    }
    out.push_str(&core);
    if trail_space {
        out.push(' ');
    }
    Some(out)
}

fn jsx_attr_name(name: &JSXAttributeName<'_>) -> Option<String> {
    match name {
        JSXAttributeName::Identifier(id) => Some(id.name.to_string()),
        JSXAttributeName::NamespacedName(ns) => Some(format!("{}:{}", ns.namespace.name, ns.name.name)),
    }
}

fn jsx_element_name(name: &JSXElementName<'_>) -> String {
    match name {
        JSXElementName::Identifier(id) => id.name.to_string(),
        JSXElementName::IdentifierReference(id) => id.name.to_string(),
        JSXElementName::MemberExpression(m) => format!("{}", m.property.name),
        JSXElementName::NamespacedName(n) => format!("{}:{}", n.namespace.name, n.name.name),
        JSXElementName::ThisExpression(_) => "this".to_string(),
    }
}

fn is_void_html_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "source" | "track" | "wbr"
    )
}

fn slice(source: &str, start: u32, end: u32) -> &str {
    let s = (start as usize).min(source.len());
    let e = (end as usize).min(source.len());
    &source[s..e]
}

/// Generates standalone native Rust `HtmlWriter` SSR code for an [`AotComponent`].
pub fn emit_rust_ssr_fn(comp: &AotComponent) -> String {
    let fn_name = comp
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect::<String>();

    let mut out = String::new();
    let _ = writeln!(
        out,
        "pub fn render_{fn_name}(w: &mut tre_ssr::HtmlWriter, snap: &tre_core::Snapshot) {{"
    );
    emit_ops_rust(&comp.ops, &mut out, 1);
    let _ = writeln!(out, "}}");
    out
}

fn emit_ops_rust(ops: &[TemplateOp], out: &mut String, indent: usize) {
    let pad = "    ".repeat(indent);
    for op in ops {
        match op {
            TemplateOp::OpenTag {
                tag,
                attrs,
                self_closing,
            } => {
                let _ = writeln!(out, "{pad}w.push_raw(\"<{tag}\");");
                for (k, v) in attrs {
                    match v {
                        TemplateAttr::Literal(val) => {
                            let _ = writeln!(out, "{pad}w.push_raw(\" {k}=\\\"{}\\\"\");", val.replace('"', "&quot;"));
                        }
                        TemplateAttr::EventQrl { event, qrl_id, captures } => {
                            let slots = (0..captures.len())
                                .map(|i| i.to_string())
                                .collect::<Vec<_>>()
                                .join(",");
                            let binding = if slots.is_empty() {
                                format!("{event}:{qrl_id}")
                            } else {
                                format!("{event}:{qrl_id}#{slots}")
                            };
                            let _ = writeln!(out, "{pad}w.push_raw(\" tre:on=\\\"{binding}\\\"\");");
                        }
                        TemplateAttr::DynamicExpr(expr) => {
                            let _ = writeln!(out, "{pad}// dynamic attr `{k}` = {expr}");
                        }
                        TemplateAttr::Template(parts) => {
                            let _ = writeln!(out, "{pad}// template attr `{k}` = {} parts", parts.len());
                        }
                        TemplateAttr::Conditional { cond_key, .. } => {
                            let _ = writeln!(out, "{pad}// conditional attr `{k}` when {cond_key}");
                        }
                    }
                }
                if *self_closing && is_void_html_tag(tag) {
                    let _ = writeln!(out, "{pad}w.push_raw(\">\");");
                } else if *self_closing {
                    let _ = writeln!(out, "{pad}w.push_raw(\"></{tag}>\");");
                } else {
                    let _ = writeln!(out, "{pad}w.push_raw(\">\");");
                }
            }
            TemplateOp::CloseTag(tag) => {
                let _ = writeln!(out, "{pad}w.push_raw(\"</{tag}>\");");
            }
            TemplateOp::Text(txt) => {
                let _ = writeln!(out, "{pad}w.push_text({txt:?});");
            }
            TemplateOp::SignalText { slot, default_text, .. } => {
                let _ = writeln!(
                    out,
                    "{pad}let val_{slot} = snap.get({slot}).map(|v| format!(\"{{v:?}}\")).unwrap_or_else(|| {default_text:?}.to_string());\n{pad}w.signal_text({slot}, &val_{slot});"
                );
            }
            TemplateOp::LiveText { topic, default_text } => {
                let _ = writeln!(out, "{pad}w.live_signal_text({topic:?}, {default_text:?});");
            }
            TemplateOp::DynamicText(expr) => {
                let _ = writeln!(out, "{pad}w.push_text({expr:?});");
            }
            TemplateOp::Conditional { cond_key, truthy, falsy } => {
                let _ = writeln!(out, "{pad}// if {cond_key}");
                emit_ops_rust(truthy, out, indent + 1);
                if !falsy.is_empty() {
                    let _ = writeln!(out, "{pad}// else");
                    emit_ops_rust(falsy, out, indent + 1);
                }
            }
            TemplateOp::Each { list_key, item_var, body } => {
                let _ = writeln!(out, "{pad}// for {item_var} in {list_key}");
                emit_ops_rust(body, out, indent + 1);
            }
            TemplateOp::Slot => {
                let _ = writeln!(out, "{pad}// <Slot />");
            }
            TemplateOp::LiveRegion { children, .. } => emit_ops_rust(children, out, indent),
            TemplateOp::Suspense { slot_id, fallback, .. } => {
                let _ = writeln!(out, "{pad}w.suspense_placeholder({slot_id}, \"...\");");
                let _ = fallback;
            }
        }
    }
}
